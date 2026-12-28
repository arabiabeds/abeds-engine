/* Agencies: the caller's agency (depth 0) and every agency below it, as an
   indented tree. Sub-agencies are created, edited, suspended and reactivated
   here. The caller's own agency is set by ITS parent where it matters
   (commission, currency, country, status), so those fields are not offered
   for it -- the server refuses them with 403 anyway. */

import { t } from './i18n.js';
import { forgetAgencies } from './agency-cache.js';
import { countryOptions, countryName } from './search-ui.js';
import {
  api, agencyLogoURL, readFileBase64, esc, icon, fmtPercent, fmtNumber, fmtMoney, statusPill, languageName, treeOrder, agencyOptions,
  openDialog, showFormError, clearFormError, checkPassword, busy, toast, errorHTML, localError, ApiError,
} from './core.js';

let list = [];
let canFinance = false;

// At most this many credit positions are fetched for the tree at once.
const CREDIT_FETCH_MAX = 60;

export async function render(ctx) {
  const data = await api.agencies();
  if (!ctx.alive()) return;
  list = treeOrder(data.agencies || []);
  canFinance = ctx.can('view_finance');
  forgetAgencies();
  paint(ctx);
  fillCredits(ctx);
  // /agencies/new and /agencies/{id} open the matching form directly, so a
  // link to "edit this agency" can be shared.
  const m = /^\/agencies\/(new|\d+)$/.exec(location.pathname);
  if (m) {
    const back = () => history.replaceState(null, '', '/agencies');
    if (m[1] === 'new') openCreate(ctx, null, back);
    else {
      const a = list.find((x) => String(x.id) === m[1]);
      if (a) openEdit(ctx, a, back); else back();
    }
  }
}

function paint(ctx) {
  const rows = list.map((a) => rowHTML(a)).join('');
  ctx.main.innerHTML = `<section class="r-page">
    <header class="r-page-head">
      <div>
        <h1>${esc(t('agencies.title'))}</h1>
        <p class="r-muted">${esc(t('agencies.intro'))}</p>
      </div>
      <button type="button" class="r-btn r-btn--accent" data-new>${icon('plus')}<span>${esc(t('agencies.new'))}</span></button>
    </header>
    <div data-flash></div>
    <ul class="r-tree" role="list">${rows || `<li class="r-empty">${esc(t('agencies.empty'))}</li>`}</ul>
  </section>`;

  ctx.main.querySelector('[data-new]').addEventListener('click', () => openCreate(ctx, null));
  ctx.main.querySelector('.r-tree').addEventListener('click', (e) => onRowClick(ctx, e));
}

/** The card commission mode select's options, `mode` selected. */
function cardModeOptions(mode) {
  return ['deduct_at_payment', 'invoice_refund'].map((m) => `<option value="${m}"${m === (mode || 'deduct_at_payment') ? ' selected' : ''}>${
    esc(t(m === 'invoice_refund' ? 'agencies.cardModeInvoice' : 'agencies.cardModeDeduct'))}</option>`).join('');
}

function rowHTML(a) {
  const own = a.depth === 0;
  const commission = a.commission_percent == null ? t('agencies.commissionDefault') : fmtPercent(a.commission_percent);
  return `<li class="r-tree-row${a.status !== 'active' ? ' is-muted' : ''}" data-id="${a.id}"
      style="--depth:${Math.min(a.depth || 0, 6)}">
    <div class="r-tree-main">
      <div class="r-tree-name">
        ${a.depth ? '<span class="r-indent-mark" aria-hidden="true">└</span>' : icon('home')}
        <strong>${esc(a.name)}</strong>
        ${own ? `<span class="r-pill r-pill--info">${esc(t('agencies.yours'))}</span>` : ''}
        ${statusPill(a.status)}
      </div>
      <dl class="r-meta">
        ${own ? '' : `<div><dt>${esc(t('agencies.commission'))}</dt><dd>${esc(commission)}</dd></div>`}
        <div><dt>${esc(t('agencies.cardMode'))}</dt><dd>${esc(t(a.card_commission_mode === 'invoice_refund' ? 'agencies.cardModeInvoice' : 'agencies.cardModeDeduct'))}</dd></div>
        <div><dt>${esc(t('agencies.users'))}</dt><dd>${esc(fmtNumber(a.user_count, 0))}</dd></div>
        <div><dt>${esc(t('agencies.language'))}</dt><dd>${esc(languageName(a.default_language))}</dd></div>
        <div><dt>${esc(t('agencies.currency'))}</dt><dd class="r-num">${esc(a.default_currency)}</dd></div>
        <div><dt>${esc(t('agencies.country'))}</dt><dd data-country>${esc(countryText(a))}</dd></div>
        ${own ? '' : `<div><dt>${esc(t('agencies.credit'))}</dt><dd class="r-num" data-credit-for="${a.id}">${
          esc(t('agencies.creditLimitOnly', { limit: fmtMoney(a.credit_limit, a.credit_currency) }))}</dd></div>`}
      </dl>
    </div>
    <div class="r-tree-actions" data-actions>${actionsHTML(a)}</div>
  </li>`;
}

/** Replaces each sub-agency's "limit" with "available / limit" once its
    credit position answers. A failure leaves the limit, which is still true. */
async function fillCredits(ctx) {
  const subs = list.filter((a) => a.depth > 0).slice(0, CREDIT_FETCH_MAX);
  await Promise.all(subs.map(async (a) => {
    try {
      const c = await api.credit(a.id);
      const el = ctx.alive() && ctx.main.querySelector(`[data-credit-for="${a.id}"]`);
      if (!el) return;
      el.textContent = t('agencies.creditLine', {
        available: fmtMoney(c.available, c.credit_currency), limit: fmtMoney(c.credit_limit, c.credit_currency) });
      el.classList.toggle('is-low', Number(c.available) <= 0 && Number(c.credit_limit) > 0);
    } catch { /* keep the limit */ }
  }));
}

function actionsHTML(a) {
  const toggle = a.depth === 0 ? '' : a.status === 'active'
    ? `<button type="button" class="r-btn r-btn--ghost r-btn--sm" data-act="suspend">${esc(t('agencies.suspend'))}</button>`
    : `<button type="button" class="r-btn r-btn--ghost r-btn--sm" data-act="reactivate">${icon('play')}<span>${esc(t('agencies.reactivate'))}</span></button>`;
  const ledger = canFinance && a.depth !== 0
    ? `<a class="r-btn r-btn--ghost r-btn--sm" href="/finance?agency=${a.id}" data-link>${icon('receipt')}<span>${esc(t('agencies.ledger'))}</span></a>` : '';
  return `<a class="r-btn r-btn--ghost r-btn--sm" href="/users?agency=${a.id}" data-link>${icon('users')}<span>${esc(t('agencies.viewUsers'))}</span></a>
    ${ledger}
    ${a.status === 'active' ? `<button type="button" class="r-btn r-btn--ghost r-btn--sm" data-act="sub">${icon('plus')}<span>${esc(t('agencies.addSub'))}</span></button>` : ''}
    <button type="button" class="r-btn r-btn--outline r-btn--sm" data-act="edit">${icon('edit-2')}<span>${esc(t('common.edit'))}</span></button>
    ${toggle}`;
}

async function onRowClick(ctx, e) {
  const btn = e.target.closest('button[data-act]');
  if (!btn) return;
  const row = btn.closest('[data-id]');
  const a = list.find((x) => String(x.id) === row.dataset.id);
  const actions = row.querySelector('[data-actions]');
  switch (btn.dataset.act) {
    case 'edit': openEdit(ctx, a); break;
    case 'sub': openCreate(ctx, a.id); break;
    // Suspension locks every user of the agency (and below) out, so it takes a
    // second, explicit click -- inline, not a browser confirm().
    case 'suspend':
    case 'reactivate': {
      const suspend = btn.dataset.act === 'suspend';
      actions.innerHTML = `<div class="r-confirm" role="group">
        <span>${esc(t(suspend ? 'agencies.suspendConfirm' : 'agencies.reactivateConfirm', { name: a.name }))}</span>
        <button type="button" class="r-btn ${suspend ? 'r-btn--danger' : 'r-btn--primary'} r-btn--sm" data-act="${suspend ? 'do-suspend' : 'do-reactivate'}">
          ${esc(t(suspend ? 'agencies.suspendYes' : 'agencies.reactivateYes'))}</button>
        <button type="button" class="r-btn r-btn--ghost r-btn--sm" data-act="cancel">${esc(t('common.cancel'))}</button></div>`;
      actions.querySelector('button').focus();
      break;
    }
    case 'cancel': actions.innerHTML = actionsHTML(a); break;
    case 'do-suspend':
    case 'do-reactivate': {
      const status = btn.dataset.act === 'do-suspend' ? 'suspended' : 'active';
      try {
        await busy(btn, () => api.updateAgency(a.id, { status }));
        toast(t(status === 'active' ? 'agencies.reactivated' : 'agencies.suspended', { name: a.name }));
        await render(ctx);
      } catch (err) {
        if (!ctx.alive()) return;
        actions.innerHTML = actionsHTML(a);
        ctx.main.querySelector('[data-flash]').innerHTML = errorHTML(err);
      }
      break;
    }
  }
}

/** An agency's own point-of-sale country as the tree shows it: a sub-agency
    without one inherits its parent's. */
function countryText(a) {
  if (a.country_code) return countryName(a.country_code);
  return t(a.depth ? 'agencies.inheritParent' : 'agencies.countryNotSet');
}

/** The country select of a sub-agency: '' (the first choice) inherits. */
function countryField(selected) {
  return field('country_code', t('agencies.country'),
    `<select class="r-input" id="f-country_code" name="country_code">
      <option value=""${selected ? '' : ' selected'}>${esc(t('agencies.inheritParent'))}</option>
      ${countryOptions(selected || '')}
    </select>`,
    t('agencies.countryHint'));
}

function langOptions(selected, inheritLabel) {
  const opts = inheritLabel ? [['', inheritLabel]] : [];
  opts.push(['en', t('lang.en')], ['tr', t('lang.tr')]);
  return opts.map(([v, l]) => `<option value="${v}"${v === (selected || '') ? ' selected' : ''}>${esc(l)}</option>`).join('');
}

function field(name, label, input, hint = '') {
  return `<div class="r-field"><label for="f-${name}">${esc(label)}</label>${input}${hint ? `<p class="r-hint">${esc(hint)}</p>` : ''}</div>`;
}

/** Credit limit + credit currency: sub-agencies only (the caller's own limit
    is its parent's to set). The server caps a child's limit at its parent's. */
function creditFields(limit, currency, placeholder) {
  return `<div class="r-grid-2">
    ${field('credit_limit', t('agencies.creditLimit'),
      `<input class="r-input r-input--short" id="f-credit_limit" name="credit_limit" type="number" min="0" step="1" inputmode="decimal" value="${esc(limit ?? 0)}">`,
      t('agencies.creditLimitHint'))}
    ${field('credit_currency', t('agencies.creditCurrency'),
      `<input class="r-input r-input--short" id="f-credit_currency" name="credit_currency" maxlength="3" autocapitalize="characters" value="${esc(currency || '')}" placeholder="${esc(placeholder)}">`,
      t('agencies.creditCurrencyHint'))}
  </div>`;
}

function readCredit(form) {
  const raw = form.credit_limit.value.trim();
  const limit = raw === '' ? 0 : Number(raw);
  if (!(limit >= 0)) return { error: localError('agencies.creditLimitRange', 'credit_limit') };
  const cur = form.credit_currency.value.trim().toUpperCase();
  if (cur && !/^[A-Z]{3}$/.test(cur)) return { error: localError('agencies.creditCurrencyInvalid', 'credit_currency') };
  const body = { credit_limit: limit };
  if (cur) body.credit_currency = cur;
  return { body };
}

function openCreate(ctx, parentId, onClose) {
  const own = list.find((x) => x.depth === 0);
  const parent = list.find((x) => x.id === parentId) || own;
  const dlg = openDialog(t('agencies.new'), `<form class="r-form" novalidate>
    <div data-error></div>
    ${field('parent_id', t('agencies.parent'),
      `<select class="r-input" id="f-parent_id" name="parent_id">${agencyOptions(list.filter((x) => x.status === 'active'), parent?.id)}</select>`,
      t('agencies.parentHint'))}
    ${field('name', t('agencies.name'), '<input class="r-input" id="f-name" name="name" required maxlength="200" autocomplete="organization">')}
    ${field('commission_percent', t('agencies.commission'),
      '<input class="r-input r-input--short" id="f-commission_percent" name="commission_percent" type="number" min="0" max="100" step="0.01" inputmode="decimal" required value="0">',
      t('agencies.commissionHint'))}
    ${field('card_commission_mode', t('agencies.cardMode'), `<select class="r-input" id="f-card_commission_mode" name="card_commission_mode">${cardModeOptions('deduct_at_payment')}</select>`,
      t('agencies.cardModeHint'))}
    <div class="r-grid-2">
      ${field('contact_email', t('agencies.contactEmail'), '<input class="r-input" id="f-contact_email" name="contact_email" type="email" autocomplete="email">')}
      ${field('contact_phone', t('agencies.contactPhone'), '<input class="r-input" id="f-contact_phone" name="contact_phone" type="tel" autocomplete="tel">')}
    </div>
    ${creditFields(0, '', parent?.credit_currency || parent?.default_currency || '')}
    ${countryField('')}
    <div class="r-grid-2">
      ${field('default_language', t('agencies.language'),
        `<select class="r-input" id="f-default_language" name="default_language">${langOptions('', t('agencies.inheritParent'))}</select>`)}
      ${field('default_currency', t('agencies.currency'),
        `<input class="r-input r-input--short" id="f-default_currency" name="default_currency" maxlength="3" autocapitalize="characters" placeholder="${esc(parent?.default_currency || '')}">`,
        t('agencies.currencyHint'))}
    </div>
    <fieldset class="r-fieldset">
      <label class="r-check"><input type="checkbox" name="with_admin" checked> <span>${esc(t('agencies.withAdmin'))}</span></label>
      <p class="r-hint">${esc(t('agencies.withAdminHint'))}</p>
      <div data-admin class="r-stack">
        ${field('admin.full_name', t('users.fullName'), '<input class="r-input" id="f-admin.full_name" name="admin.full_name" autocomplete="off">')}
        ${field('admin.email', t('users.email'), '<input class="r-input" id="f-admin.email" name="admin.email" type="email" autocomplete="off">')}
        ${field('admin.password', t('users.password'), '<input class="r-input" id="f-admin.password" name="admin.password" type="password" autocomplete="new-password">', t('password.rule'))}
      </div>
    </fieldset>
    <div class="r-form-actions">
      <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
      <button type="submit" class="r-btn r-btn--accent">${icon('check')}<span>${esc(t('agencies.create'))}</span></button>
    </div></form>`, { onClose });

  const form = dlg.querySelector('form');
  const adminBox = form.querySelector('[data-admin]');
  form.with_admin.addEventListener('change', () => { adminBox.hidden = !form.with_admin.checked; });
  // The currency placeholder follows the chosen parent: an empty field
  // inherits exactly what it shows.
  form.parent_id.addEventListener('change', () => {
    const p = list.find((x) => String(x.id) === form.parent_id.value);
    form.default_currency.placeholder = p ? p.default_currency : '';
    form.credit_currency.placeholder = p ? (p.credit_currency || p.default_currency) : '';
  });
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const v = (n) => form.elements[n].value.trim();
    const pct = form.commission_percent.value === '' ? NaN : Number(form.commission_percent.value);
    if (!v('name')) return showFormError(form, localError('agencies.nameRequired', 'name'));
    if (!(pct >= 0 && pct <= 100)) return showFormError(form, localError('agencies.commissionRange', 'commission_percent'));
    const credit = readCredit(form);
    if (credit.error) return showFormError(form, credit.error);
    const body = {
      ...credit.body,
      parent_id: Number(form.parent_id.value), name: v('name'), commission_percent: pct,
      card_commission_mode: form.card_commission_mode.value,
      contact_email: v('contact_email'), contact_phone: v('contact_phone'),
      default_language: form.default_language.value, default_currency: v('default_currency').toUpperCase(),
    };
    // Inheriting is the absent field, so a create without a choice is the same body as before.
    if (form.country_code.value) body.country_code = form.country_code.value;
    if (form.with_admin.checked) {
      const perr = checkPassword(form.elements['admin.password'].value, undefined, 'admin.password');
      if (perr) return showFormError(form, perr);
      body.admin = {
        email: v('admin.email'), full_name: v('admin.full_name'),
        password: form.elements['admin.password'].value, role: 'admin',
      };
    }
    try {
      await busy(form.querySelector('[type=submit]'), () => api.createAgency(body));
      dlg.close();
      toast(t('agencies.created', { name: body.name }));
      if (ctx.alive()) await render(ctx);
    } catch (err) { showFormError(form, err); }
  });
  form.elements.name.focus();
}

function openEdit(ctx, a, onClose) {
  const own = a.depth === 0;
  const dlg = openDialog(t('agencies.editTitle', { name: a.name }), `<form class="r-form" novalidate>
    <div data-error></div>
    ${own ? `<p class="r-alert r-alert--info">${icon('info')}<span>${esc(t('agencies.ownHint'))}</span></p>` : ''}
    ${field('name', t('agencies.name'), `<input class="r-input" id="f-name" name="name" required maxlength="200" value="${esc(a.name)}">`)}
    <div class="r-grid-2">
      ${field('contact_email', t('agencies.contactEmail'), `<input class="r-input" id="f-contact_email" name="contact_email" type="email" value="${esc(a.contact_email)}">`)}
      ${field('contact_phone', t('agencies.contactPhone'), `<input class="r-input" id="f-contact_phone" name="contact_phone" type="tel" value="${esc(a.contact_phone)}">`)}
    </div>
    ${field('default_language', t('agencies.language'), `<select class="r-input" id="f-default_language" name="default_language">${langOptions(a.default_language)}</select>`)}
    ${own ? '' : `<div class="r-grid-2">
      ${field('commission_percent', t('agencies.commission'),
        `<input class="r-input r-input--short" id="f-commission_percent" name="commission_percent" type="number" min="0" max="100" step="0.01" inputmode="decimal" value="${esc(a.commission_percent ?? 0)}">`)}
      ${field('card_commission_mode', t('agencies.cardMode'),
        `<select class="r-input" id="f-card_commission_mode" name="card_commission_mode">${cardModeOptions(a.card_commission_mode)}</select>`, t('agencies.cardModeHint'))}
      ${field('default_currency', t('agencies.currency'),
        `<input class="r-input r-input--short" id="f-default_currency" name="default_currency" maxlength="3" autocapitalize="characters" value="${esc(a.default_currency)}">`)}
    </div>
    ${creditFields(a.credit_limit, a.credit_currency, '')}
    ${countryField(a.country_code)}`}
    <fieldset class="r-field r-stack" data-logo>
      <legend>${esc(t('agencies.logo'))}</legend>
      <p class="r-hint">${esc(t('agencies.logoHint'))}</p>
      <img class="r-logo-preview" data-logo-img alt="${esc(t('agencies.logoAlt'))}" hidden>
      <p class="r-muted" data-logo-none>${esc(t('agencies.logoNone'))}</p>
      <div data-logo-error></div>
      <input class="r-input" type="file" name="logo_file" accept="image/png,image/jpeg" aria-label="${esc(t('agencies.logoFile'))}">
      <div class="r-form-actions r-form-actions--start">
        <button type="button" class="r-btn r-btn--outline" data-logo-upload>${icon('upload')}<span>${esc(t('agencies.logoUpload'))}</span></button>
        <button type="button" class="r-btn r-btn--ghost" data-logo-remove hidden>${icon('trash')}<span>${esc(t('agencies.logoRemove'))}</span></button>
      </div>
    </fieldset>
    <div class="r-form-actions">
      <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
      <button type="submit" class="r-btn r-btn--accent">${icon('save')}<span>${esc(t('common.save'))}</span></button>
    </div></form>`, { onClose });

  const form = dlg.querySelector('form');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const v = (n) => form.elements[n].value.trim();
    if (!v('name')) return showFormError(form, localError('agencies.nameRequired', 'name'));
    const body = {
      name: v('name'), contact_email: v('contact_email'), contact_phone: v('contact_phone'),
      default_language: form.default_language.value,
    };
    if (!own) {
      const pct = form.commission_percent.value === '' ? NaN : Number(form.commission_percent.value);
      if (!(pct >= 0 && pct <= 100)) return showFormError(form, localError('agencies.commissionRange', 'commission_percent'));
      body.commission_percent = pct;
      body.card_commission_mode = form.card_commission_mode.value;
      body.default_currency = v('default_currency').toUpperCase();
      const credit = readCredit(form);
      if (credit.error) return showFormError(form, credit.error);
      Object.assign(body, credit.body);
      // Sent only when changed; '' clears it back to the parent's.
      const country = form.country_code.value;
      if (country !== (a.country_code || '')) body.country_code = country;
    }
    try {
      await busy(form.querySelector('[type=submit]'), () => api.updateAgency(a.id, body));
      dlg.close();
      toast(t('common.saved'));
      // Renaming one's own agency changes the header too.
      if (own) ctx.setMe(await api.me()); else if (ctx.alive()) await render(ctx);
    } catch (err) { showFormError(form, agencyEditError(err, a)); }
  });
  wireLogo(form, a);
  form.elements.name.focus();
}

/** A refusal the agency form words itself (by details.reason), on the field
    it concerns; anything else exactly as the server said it. */
function agencyEditError(err, a) {
  const reason = err instanceof ApiError && err.details && err.details.reason;
  if (reason === 'ledger_in_other_currency') {
    return new ApiError(err.status, err.code, t('agencies.creditCurrencyLedger', { currency: a.credit_currency || '' }), 'credit_currency', err.details);
  }
  return err;
}

const LOGO_MAX_BYTES = 512 * 1024;

/** The voucher logo of agency a: shows the current one, uploads a PNG/JPEG
    (the server validates it again) and removes it. */
function wireLogo(form, a) {
  const box = form.querySelector('[data-logo]');
  const img = box.querySelector('[data-logo-img]');
  const none = box.querySelector('[data-logo-none]');
  const remove = box.querySelector('[data-logo-remove]');
  const file = box.querySelector('[name=logo_file]');
  const errBox = box.querySelector('[data-logo-error]');
  const show = (has, v) => {
    img.hidden = !has;
    none.hidden = has;
    remove.hidden = !has;
    if (has) img.src = agencyLogoURL(a.id, v);
  };
  img.addEventListener('error', () => show(false));
  show(true, 'init'); // a 404 flips it back through the error handler
  box.querySelector('[data-logo-upload]').addEventListener('click', async (e) => {
    errBox.innerHTML = '';
    const f = file.files[0];
    if (!f) { errBox.innerHTML = errorHTML(localError('agencies.logoPick', 'logo_file')); return; }
    if (f.size > LOGO_MAX_BYTES) { errBox.innerHTML = errorHTML(localError('agencies.logoTooLarge', 'logo_file')); return; }
    try {
      await busy(e.currentTarget, async () => api.putAgencyLogo(a.id, await readFileBase64(f)));
      file.value = '';
      show(true, String(Date.now()));
      toast(t('agencies.logoSaved'));
    } catch (err) { errBox.innerHTML = errorHTML(err); }
  });
  remove.addEventListener('click', async (e) => {
    errBox.innerHTML = '';
    try {
      await busy(e.currentTarget, () => api.deleteAgencyLogo(a.id));
      show(false);
      toast(t('agencies.logoRemoved'));
    } catch (err) { errBox.innerHTML = errorHTML(err); }
  });
}
