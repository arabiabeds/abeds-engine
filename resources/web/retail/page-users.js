/* Users of one agency at a time: the caller's own by default, any agency below
   it via the selector (?agency=<id>). Nobody may change their own role or
   status -- the server refuses with 403 -- so those controls are disabled on
   the signed-in user's own row. */

import { t } from './i18n.js';
import {
  api, esc, icon, fmtDateTime, statusPill, roleName, languageName, agencyOptions,
  openDialog, showFormError, clearFormError, checkPassword, localError, busy, toast,
} from './core.js';

export async function render(ctx) {
  const { me, can } = ctx;
  const wanted = new URLSearchParams(location.search).get('agency');
  let agencies = [{ id: me.agency.id, name: me.agency.name, depth: 0, parent_id: null, status: 'active' }];
  if (can('manage_subagencies')) {
    const data = await api.agencies();
    if (!ctx.alive()) return;
    agencies = data.agencies || agencies;
  }
  const agency = agencies.find((a) => String(a.id) === wanted) || agencies.find((a) => a.depth === 0) || agencies[0];
  const data = await api.users(agency.id);
  if (!ctx.alive()) return;
  const users = (data.users || []).slice().sort((a, b) => a.full_name.localeCompare(b.full_name));

  const picker = agencies.length > 1
    ? `<div class="r-field r-field--inline"><label for="agency-pick">${esc(t('users.agency'))}</label>
        <select class="r-input" id="agency-pick">${agencyOptions(agencies, agency.id)}</select></div>`
    : `<p class="r-muted">${esc(t('users.agency'))}: <strong>${esc(agency.name)}</strong></p>`;

  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <header class="r-page-head">
      <div>
        <h1>${esc(t('users.title'))}</h1>
        <p class="r-muted">${esc(t('users.intro'))}</p>
      </div>
      <button type="button" class="r-btn r-btn--accent" data-new ${agency.status === 'active' ? '' : 'disabled'}>
        ${icon('user-plus')}<span>${esc(t('users.new'))}</span></button>
    </header>
    <div class="r-toolbar">${picker}</div>
    ${users.length ? `<div class="r-card r-card--flush"><table class="r-table">
      <thead><tr>
        <th scope="col">${esc(t('users.fullName'))}</th><th scope="col">${esc(t('users.email'))}</th>
        <th scope="col">${esc(t('users.role'))}</th><th scope="col">${esc(t('users.language'))}</th>
        <th scope="col">${esc(t('users.status'))}</th><th scope="col">${esc(t('users.lastLogin'))}</th>
        <th scope="col"><span class="r-sr">${esc(t('common.actions'))}</span></th>
      </tr></thead>
      <tbody>${users.map((u) => rowHTML(u, me)).join('')}</tbody></table></div>`
    : `<div class="r-card r-empty">${icon('users', 'r-i--xl')}<p>${esc(t('users.empty'))}</p></div>`}
  </section>`;

  ctx.main.querySelector('#agency-pick')?.addEventListener('change', (e) => {
    ctx.navigate(`/users?agency=${encodeURIComponent(e.target.value)}`, { replace: true });
  });
  ctx.main.querySelector('[data-new]').addEventListener('click', () => openCreate(ctx, agency));
  ctx.main.querySelector('tbody')?.addEventListener('click', (e) => {
    const btn = e.target.closest('button[data-act]');
    if (!btn) return;
    const u = users.find((x) => String(x.id) === btn.closest('tr').dataset.id);
    if (btn.dataset.act === 'edit') openEdit(ctx, u);
    else openReset(u);
  });
}

function rowHTML(u, me) {
  const self = u.id === me.user.id;
  return `<tr data-id="${u.id}"${u.status !== 'active' ? ' class="is-muted"' : ''}>
    <td data-label="${esc(t('users.fullName'))}"><span class="r-cell-pills"><strong>${esc(u.full_name)}</strong>${self ? ` <span class="r-pill r-pill--info">${esc(t('users.you'))}</span>` : ''}</span></td>
    <td data-label="${esc(t('users.email'))}" class="r-break">${esc(u.email)}</td>
    <td data-label="${esc(t('users.role'))}">${esc(roleName(u.role))}</td>
    <td data-label="${esc(t('users.language'))}">${esc(languageName(u.language))}</td>
    <td data-label="${esc(t('users.status'))}">${statusPill(u.status)}</td>
    <td data-label="${esc(t('users.lastLogin'))}" class="r-num">${u.last_login_at ? esc(fmtDateTime(u.last_login_at)) : esc(t('users.never'))}</td>
    <td class="r-table-actions">
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-act="edit">${icon('edit-2')}<span>${esc(t('common.edit'))}</span></button>
      <button type="button" class="r-btn r-btn--ghost r-btn--sm" data-act="reset">${icon('key')}<span>${esc(t('users.resetPassword'))}</span></button>
    </td></tr>`;
}

/** Roles as radio cards with a one-line description each: the people choosing
    them are agency owners, not administrators, and a bare "operations" in a
    select explains nothing. */
function roleChoices(me, selected, disabled) {
  return `<fieldset class="r-fieldset" ${disabled ? 'disabled' : ''}><legend>${esc(t('users.role'))}</legend>
    ${disabled ? `<p class="r-hint">${esc(t('users.ownRoleLocked'))}</p>` : ''}
    <div class="r-roles">${(me.roles || []).map(({ role }) => `
      <label class="r-role">
        <input type="radio" name="role" value="${esc(role)}"${role === selected ? ' checked' : ''}>
        <span><strong>${esc(roleName(role))}</strong><span class="r-hint">${esc(t('roledesc.' + role))}</span></span>
      </label>`).join('')}</div></fieldset>`;
}

function langSelect(selected) {
  return [['', t('lang.agencyDefault')], ['en', t('lang.en')], ['tr', t('lang.tr')]]
    .map(([v, l]) => `<option value="${v}"${v === (selected || '') ? ' selected' : ''}>${esc(l)}</option>`).join('');
}

const field = (name, label, input, hint = '') =>
  `<div class="r-field"><label for="u-${name}">${esc(label)}</label>${input}${hint ? `<p class="r-hint">${esc(hint)}</p>` : ''}</div>`;

function openCreate(ctx, agency) {
  const dlg = openDialog(t('users.newTitle', { agency: agency.name }), `<form class="r-form" novalidate>
    <div data-error></div>
    ${field('full_name', t('users.fullName'), '<input class="r-input" id="u-full_name" name="full_name" required maxlength="200" autocomplete="off">')}
    ${field('email', t('users.email'), '<input class="r-input" id="u-email" name="email" type="email" required autocomplete="off">')}
    ${roleChoices(ctx.me, 'sales_agent', false)}
    ${field('language', t('users.language'), `<select class="r-input" id="u-language" name="language">${langSelect('')}</select>`)}
    ${field('password', t('users.password'), '<input class="r-input" id="u-password" name="password" type="password" required autocomplete="new-password">', t('password.rule'))}
    <div class="r-form-actions">
      <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
      <button type="submit" class="r-btn r-btn--accent">${icon('user-plus')}<span>${esc(t('users.create'))}</span></button>
    </div></form>`);
  const form = dlg.querySelector('form');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const body = {
      full_name: form.full_name.value.trim(), email: form.email.value.trim(),
      role: form.role.value, password: form.password.value,
    };
    if (form.language.value) body.language = form.language.value;
    if (!body.full_name) return showFormError(form, localError('users.nameRequired', 'full_name'));
    const perr = checkPassword(body.password);
    if (perr) return showFormError(form, perr);
    try {
      await busy(form.querySelector('[type=submit]'), () => api.createUser(agency.id, body));
      dlg.close();
      toast(t('users.created', { name: body.full_name }));
      if (ctx.alive()) await render(ctx);
    } catch (err) { showFormError(form, err); }
  });
  form.full_name.focus();
}

function openEdit(ctx, u) {
  const self = u.id === ctx.me.user.id;
  const dlg = openDialog(t('users.editTitle', { name: u.full_name }), `<form class="r-form" novalidate>
    <div data-error></div>
    ${field('full_name', t('users.fullName'), `<input class="r-input" id="u-full_name" name="full_name" required maxlength="200" value="${esc(u.full_name)}">`)}
    ${field('email', t('users.email'), `<input class="r-input" id="u-email" value="${esc(u.email)}" readonly>`, t('users.emailFixed'))}
    ${roleChoices(ctx.me, u.role, self)}
    <div class="r-grid-2">
      ${field('language', t('users.language'), `<select class="r-input" id="u-language" name="language">${langSelect(u.language)}</select>`)}
      ${field('status', t('users.status'), `<select class="r-input" id="u-status" name="status" ${self ? 'disabled' : ''}>
        <option value="active"${u.status === 'active' ? ' selected' : ''}>${esc(t('status.active'))}</option>
        <option value="disabled"${u.status === 'disabled' ? ' selected' : ''}>${esc(t('status.disabled'))}</option></select>`,
        t(self ? 'users.ownStatusLocked' : 'users.statusHint'))}
    </div>
    <div class="r-form-actions">
      <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
      <button type="submit" class="r-btn r-btn--accent">${icon('save')}<span>${esc(t('common.save'))}</span></button>
    </div></form>`);
  const form = dlg.querySelector('form');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const body = { full_name: form.full_name.value.trim(), language: form.language.value };
    if (!body.full_name) return showFormError(form, localError('users.nameRequired', 'full_name'));
    // Only what changed, and never one's own role or status: sending them at
    // all (even unchanged) is a 403 for the signed-in user.
    if (!self) {
      if (form.role.value !== u.role) body.role = form.role.value;
      if (form.status.value !== u.status) body.status = form.status.value;
    }
    try {
      await busy(form.querySelector('[type=submit]'), () => api.updateUser(u.id, body));
      dlg.close();
      toast(t('common.saved'));
      // Editing oneself here can change the language of the whole app.
      if (self) ctx.setMe(await api.me()); else if (ctx.alive()) await render(ctx);
    } catch (err) { showFormError(form, err); }
  });
  form.full_name.focus();
}

function openReset(u) {
  const dlg = openDialog(t('users.resetTitle', { name: u.full_name }), `<form class="r-form" novalidate>
    <div data-error></div>
    <p class="r-muted">${esc(t('users.resetIntro'))}</p>
    ${field('password', t('password.new'), '<input class="r-input" id="u-password" name="password" type="password" required autocomplete="new-password">', t('password.rule'))}
    ${field('confirm', t('password.confirm'), '<input class="r-input" id="u-confirm" name="confirm" type="password" required autocomplete="new-password">')}
    <div class="r-form-actions">
      <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
      <button type="submit" class="r-btn r-btn--accent">${icon('key')}<span>${esc(t('users.setPassword'))}</span></button>
    </div></form>`);
  const form = dlg.querySelector('form');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const perr = checkPassword(form.password.value, form.confirm.value);
    if (perr) return showFormError(form, perr);
    try {
      await busy(form.querySelector('[type=submit]'), () => api.resetUserPassword(u.id, form.password.value));
      dlg.close();
      toast(t('users.passwordSet', { name: u.full_name }));
    } catch (err) { showFormError(form, err); }
  });
  form.password.focus();
}
