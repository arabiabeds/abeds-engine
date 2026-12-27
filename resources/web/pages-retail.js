/* ============================================================================
   pages-retail.js — the retail product's operator screen (contract §4.13)
   ----------------------------------------------------------------------------
   /admin/retail?tab=agencies   Root retail agencies: onboard one with its first
                                admin, edit and suspend it, read its subtree,
                                recover any agency user, read any agency's
                                ledger and record a root agency's payment.
   /admin/retail?tab=invoices   The invoice work list (bookings checked out at
                                least four days ago without an invoice) and the
                                upload, replacement and removal of the PDF
                                finance issued for a booking.
   /admin/retail?tab=disputes   Agency disputes (read-only): status, Salesforce
                                sync state and a link to the Case, where
                                operations works them.
   /admin/retail?tab=settings   The platform-wide retail settings.

   Operator only (auth.ScreenAdminRetail follows CanViewSuppliers): it is money
   and credit. Everything below a root agency belongs to that agency on the
   retail host, so here a sub-agency is read-only except for its users — the
   recovery path when an agency has locked out its own admins.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtNumber, fmtMoney, fmtDateTime, humanize, sectionHead, skeletonLines,
  pageHead, emptyState, errorState, alertStrip, openOverlay, openConfirm, toast, repaintNav, CURRENCIES,
} from './core.js';
import { replaceQuery } from './router.js';
import { openSupplierAccess } from './supplier-access.js';
import { linkedClientHTML, linkReasonText } from './client-retail-link.js';
import { countryOptions, countryName } from './searchform.js';

/** Wrap an action so a failure is a toast, not an unhandled rejection. */
async function run(fn, okMessage) {
  try {
    const result = await fn();
    if (okMessage) toast(okMessage);
    return result;
  } catch (err) {
    toast((err && err.message) || 'The request failed.', 'danger');
    return null;
  }
}

// The vocabularies internal/retail validates against (roles.go, service.go).
const ROLES = ['admin', 'operations', 'accounting', 'viewer', 'sales_agent'];
const LANGUAGES = [['en', 'English'], ['tr', 'Turkish']];
const MIN_PASSWORD = 10; // retail.MinPasswordLength
const LEDGER_PAGE = 20;

const TABS = [
  ['agencies', 'sitemap', 'Agencies'],
  ['invoices', 'file-text', 'Invoices'],
  ['disputes', 'flag', 'Disputes'],
  ['settings', 'sliders', 'Settings'],
];

const statusBadge = (status) =>
  `<span class="ab-status ab-status--${status === 'active' ? 'success' : 'warning'}">${esc(humanize(status))}</span>`;

const pct = (v) => `${Number(v).toLocaleString('en-US', { maximumFractionDigits: 4 })} %`;

/** A root's NULL commission means the global default; a sub-agency's means none. */
function commissionCell(a) {
  if (a.commission_percent !== null && a.commission_percent !== undefined) return esc(pct(a.commission_percent));
  return `<span class="ab-muted">${a.parent_id ? 'None' : 'Global default'}</span>`;
}

/** A CURRENCIES <select>, keeping a stored code the list does not carry. */
function currencyOptions(selected) {
  const list = CURRENCIES.includes(selected) || !selected ? CURRENCIES : [selected, ...CURRENCIES];
  return list.map((c) => `<option value="${esc(c)}"${c === selected ? ' selected' : ''}>${esc(c)}</option>`).join('');
}

const optionList = (pairs, selected) =>
  pairs.map(([v, label]) => `<option value="${esc(v)}"${v === selected ? ' selected' : ''}>${esc(label)}</option>`).join('');

/* ==========================================================================
   /admin/retail
   ========================================================================== */

export async function pageAdminRetail(ctx) {
  let tab = ['settings', 'invoices', 'disputes'].includes(ctx.query.tab) ? ctx.query.tab : 'agencies';

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${pageHead('Retail agencies', {
        lead: 'Root agencies of this Organization, their credit and payments, recovery access to every agency user, and the platform-wide retail settings.',
      })}
      <div class="ab-seg" role="tablist" aria-label="Retail sections" id="retail-tabs">
        ${TABS.map(([key, ico, label]) => `<button type="button" role="tab" data-tab="${key}" class="${key === tab ? 'is-active' : ''}" aria-selected="${key === tab}">
            ${icon(ico, 'ab-i--sm')}<span>${esc(label)}</span>
          </button>`).join('')}
      </div>
      <div id="retail-tab"></div>
    </div>`;

  const mount = $('#retail-tab', ctx.view);

  function show(next) {
    tab = next;
    $$('#retail-tabs button', ctx.view).forEach((b) => {
      const on = b.dataset.tab === tab;
      b.classList.toggle('is-active', on);
      b.setAttribute('aria-selected', String(on));
    });
    if (tab === 'invoices') return renderInvoices(mount, ctx);
    if (tab === 'disputes') return renderDisputes(mount, ctx);
    return tab === 'settings' ? renderSettings(mount, ctx) : renderAgencies(mount, ctx);
  }

  $$('#retail-tabs button[data-tab]', ctx.view).forEach((btn) => {
    btn.addEventListener('click', () => {
      if (btn.dataset.tab === tab) return;
      replaceQuery(`?tab=${encodeURIComponent(btn.dataset.tab)}`);
      repaintNav();
      show(btn.dataset.tab);
    });
  });

  await show(tab);
}

/* ==========================================================================
   Agencies tab
   ========================================================================== */

async function renderAgencies(mount, ctx) {
  mount.innerHTML = `
    <div class="ab-stack-4">
      <div class="ab-card ab-card--pad">
        <div class="ab-btnrow">
          <button type="button" class="ab-btn ab-btn--brand" id="retail-new">${icon('plus')}<span>New root agency</span></button>
        </div>
      </div>
      <div id="retail-list">${skeletonLines(3)}</div>
    </div>`;

  const listEl = $('#retail-list', mount);
  let agencies = [];

  async function load() {
    listEl.innerHTML = skeletonLines(3);
    try {
      const res = await api.admin.retail.agencies();
      if (ctx.isStale()) return;
      agencies = res.agencies || [];
      render();
    } catch (err) {
      if (ctx.isStale()) return;
      listEl.innerHTML = errorState(err, { retryLabel: 'Load agencies again' });
      const retry = $('[data-retry]', listEl);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render() {
    if (!agencies.length) {
      listEl.innerHTML = emptyState({
        icon: 'business',
        title: 'No retail agencies yet',
        body: 'Onboard a root agency above, with its first admin user. Sub-agencies are opened by their parent on the retail host.',
      });
      return;
    }
    listEl.innerHTML = `
      ${sectionHead('Root agencies', `${fmtNumber(agencies.length)} total`)}
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr>
            <th>Agency</th><th>Status</th><th class="ab-num">Commission</th><th class="ab-num">Credit limit</th><th class="ab-num">Users</th><th>Created</th><th></th>
          </tr></thead>
          <tbody>
            ${agencies.map((a) => `<tr data-agency="${esc(a.id)}">
                <td class="ab-td-strong" data-label="Agency">${esc(a.name)}${a.contact_email ? `<div class="ab-caption ab-muted">${esc(a.contact_email)}</div>` : ''}${linkedClientHTML(a, { block: true })}</td>
                <td data-label="Status">${statusBadge(a.status)}</td>
                <td class="ab-num" data-label="Commission">${commissionCell(a)}</td>
                <td class="ab-num" data-label="Credit limit">${esc(fmtMoney(a.credit_limit, a.credit_currency))}</td>
                <td class="ab-num" data-label="Users">${fmtNumber(a.user_count)}</td>
                <td class="ab-caption ab-muted" data-label="Created">${esc(fmtDateTime(a.created_at))}</td>
                <td>
                  <div class="ab-btnrow" style="justify-content:flex-end">
                    <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-open>${icon('chevron-right')}<span>Open</span></button>
                  </div>
                </td>
              </tr>`).join('')}
          </tbody>
        </table>
      </div>`;
  }

  listEl.addEventListener('click', (e) => {
    const row = e.target.closest('[data-agency]');
    if (!row || e.target.closest('a[href]')) return; // the linked-client link navigates instead
    const root = agencies.find((a) => String(a.id) === row.dataset.agency);
    if (root) openAgencyDialog(root, load);
  });

  $('#retail-new', mount).addEventListener('click', () => openCreateAgency(load));

  await load();
}

/* --- root agency form ---------------------------------------------------- */

function agencyFields(a) {
  const v = (k, d = '') => (a && a[k] !== null && a[k] !== undefined ? a[k] : d);
  const country = v('country_code');
  return `
    <div class="ab-stack-3">
      <div class="ab-field">
        <label for="ra-name">Name</label>
        <input class="ab-input" id="ra-name" required maxlength="200" autocomplete="off" value="${esc(v('name'))}">
      </div>
      <div class="ab-field">
        <label for="ra-email">Contact e-mail</label>
        <input class="ab-input" id="ra-email" type="email" maxlength="254" autocomplete="off" value="${esc(v('contact_email'))}">
      </div>
      <div class="ab-field">
        <label for="ra-phone">Contact phone</label>
        <input class="ab-input" id="ra-phone" maxlength="64" autocomplete="off" value="${esc(v('contact_phone'))}">
      </div>
      <div class="ab-field">
        <label for="ra-country">Country</label>
        <select class="ab-input" id="ra-country"${a ? '' : ' required'}>
          ${country ? '' : `<option value="" selected>${a ? 'Not set' : 'Select a country'}</option>`}
          ${countryOptions(country)}
        </select>
        <p class="ab-caption ab-muted">The point of sale sent to Expedia on the searches of this agency and of every sub-agency without its own country; it can change prices.${country ? ' It can be changed, not cleared.' : ''}</p>
      </div>
      <div class="ab-field">
        <label for="ra-lang">Default language</label>
        <select class="ab-input" id="ra-lang">${optionList(LANGUAGES, v('default_language', 'en'))}</select>
      </div>
      <div class="ab-field">
        <label for="ra-cur">Default currency</label>
        <select class="ab-input" id="ra-cur">${currencyOptions(v('default_currency', 'USD'))}</select>
        <p class="ab-caption ab-muted">The currency the agency's searches are priced in unless a user picks another.</p>
      </div>
      <div class="ab-field">
        <label for="ra-commission">Commission (%)</label>
        <input class="ab-input" id="ra-commission" type="number" step="0.01" min="0" max="100" value="${esc(v('commission_percent'))}" placeholder="Blank = global default">
        <p class="ab-caption ab-muted">ArabiaBeds' retail markup on this agency, 0 to 100. Leave blank to follow the global default in Settings.</p>
      </div>
      <div class="ab-field">
        <label for="ra-limit">Credit limit</label>
        <input class="ab-input" id="ra-limit" type="number" step="0.01" min="0" value="${esc(v('credit_limit', 0))}">
      </div>
      <div class="ab-field">
        <label for="ra-credit-cur">Credit currency</label>
        <select class="ab-input" id="ra-credit-cur">${currencyOptions(v('credit_currency', 'USD'))}</select>
        ${a && a.linked_client ? `<p class="ab-caption ab-muted">Linked to API client ${esc(a.linked_client.name)}: the credit currency stays USD while the link exists. Unlink it on the Clients screen first to change it.</p>` : ''}
      </div>
    </div>`;
}

/** Flag the country select (a refusal on `country_code`), or clear it. */
function markCountry(surface, invalid) {
  const sel = $('#ra-country', surface);
  if (!sel) return;
  sel.classList.toggle('is-invalid', invalid);
  if (invalid) {
    sel.setAttribute('aria-invalid', 'true');
    sel.focus();
  } else sel.removeAttribute('aria-invalid');
}

/** Read the agency form; null (after a toast) when it does not validate.
    `requireCountry`: a new root must name its country (contract §4.10). */
function readAgencyForm(surface, { requireCountry = false } = {}) {
  const name = $('#ra-name', surface).value.trim();
  const commissionRaw = $('#ra-commission', surface).value.trim();
  const limitRaw = $('#ra-limit', surface).value.trim();
  const country = $('#ra-country', surface).value;
  markCountry(surface, false);
  if (!name) {
    toast('Name is required.', 'danger');
    return null;
  }
  if (requireCountry && !country) {
    markCountry(surface, true);
    toast('Country is required.', 'danger');
    return null;
  }
  const commission = commissionRaw === '' ? null : Number(commissionRaw);
  if (commission !== null && !(commission >= 0 && commission <= 100)) {
    toast('Commission must be between 0 and 100, or blank for the global default.', 'danger');
    return null;
  }
  const limit = limitRaw === '' ? 0 : Number(limitRaw);
  if (!(limit >= 0)) {
    toast('Credit limit cannot be negative.', 'danger');
    return null;
  }
  const payload = {
    name,
    contact_email: $('#ra-email', surface).value.trim(),
    contact_phone: $('#ra-phone', surface).value.trim(),
    default_language: $('#ra-lang', surface).value,
    default_currency: $('#ra-cur', surface).value,
    commission_percent: commission,
    credit_limit: limit,
    credit_currency: $('#ra-credit-cur', surface).value,
  };
  // Sent only when chosen: "" is refused on a root, and an absent field
  // leaves a stored country unchanged.
  if (country) payload.country_code = country;
  return payload;
}

function openCreateAgency(onSaved) {
  const overlay = openOverlay({
    title: 'New root agency',
    wide: true,
    body: `<div class="ab-stack-4">
      ${agencyFields(null)}
      ${sectionHead('First admin user')}
      <div class="ab-stack-3">
        <div class="ab-field">
          <label for="ra-admin-email">E-mail</label>
          <input class="ab-input" id="ra-admin-email" type="email" required maxlength="254" autocomplete="off">
          <p class="ab-caption ab-muted">The admin signs in to the retail host with this address and opens the agency's other users.</p>
        </div>
        <div class="ab-field">
          <label for="ra-admin-name">Full name</label>
          <input class="ab-input" id="ra-admin-name" required maxlength="200" autocomplete="off">
        </div>
        <div class="ab-field">
          <label for="ra-admin-password">Password</label>
          <input class="ab-input" id="ra-admin-password" type="password" required minlength="${MIN_PASSWORD}" maxlength="128" autocomplete="new-password">
          <p class="ab-caption ab-muted">${MIN_PASSWORD} to 128 characters.</p>
        </div>
      </div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="ra-save">${icon('plus')}<span>Create agency</span></button>`,
  });
  const s = overlay.surface;
  $('#ra-save', s).addEventListener('click', async () => {
    const payload = readAgencyForm(s, { requireCountry: true });
    if (!payload) return;
    const admin = {
      email: $('#ra-admin-email', s).value.trim(),
      full_name: $('#ra-admin-name', s).value.trim(),
      password: $('#ra-admin-password', s).value,
    };
    if (!admin.email || !admin.full_name) {
      toast('The first admin needs an e-mail and a full name.', 'danger');
      return;
    }
    if (admin.password.length < MIN_PASSWORD) {
      toast(`The password must be at least ${MIN_PASSWORD} characters.`, 'danger');
      return;
    }
    payload.admin = admin;
    let created = null;
    try {
      created = await api.admin.retail.createAgency(payload);
      toast(`Agency “${payload.name}” created.`);
    } catch (err) {
      if (err && err.field === 'country_code') markCountry(s, true);
      toast((err && err.message) || 'The request failed.', 'danger');
    }
    if (created) {
      overlay.close();
      onSaved();
    }
  });
}

function openEditAgency(root, onSaved) {
  const overlay = openOverlay({
    title: `Edit ${root.name}`,
    wide: true,
    body: agencyFields(root),
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="ra-save">${icon('check')}<span>Save</span></button>`,
  });
  $('#ra-save', overlay.surface).addEventListener('click', async () => {
    const payload = readAgencyForm(overlay.surface);
    if (!payload) return;
    let saved = null;
    try {
      saved = await api.admin.retail.updateAgency(root.id, payload);
      toast('Agency updated.');
    } catch (err) {
      // A credit currency change can be refused: a linked root is held at USD
      // (409 agency_linked_to_client), and a ledger is never converted
      // (409 ledger_in_other_currency).
      const reason = err && err.details && err.details.reason;
      if (err && err.field === 'country_code') markCountry(overlay.surface, true);
      toast(linkReasonText(reason, { currency: root.credit_currency }) || (err && err.message) || 'The request failed.', 'danger');
    }
    if (saved) {
      overlay.close();
      onSaved(saved);
    }
  });
}

/* --- the agency dialog: subtree, users, ledger -------------------------- */

/** The agency dialog's frame: head, tree, users and ledger slots. */
function agencyDialogShellHTML() {
  // Each part of the dialog is its own bordered section with a titled band,
  // so details, tree, users and ledger read as four separate blocks.
  return `
      <section class="ab-rd-section">
        ${sectionHead('Agency details', '', 'ab-sec--band')}
        <div class="ab-rd-body" id="rd-head"></div>
      </section>
      <section class="ab-rd-section">
        ${sectionHead('Agency tree', 'Read-only. Sub-agencies are managed by their parent on the retail host.', 'ab-sec--band')}
        <div class="ab-rd-body" id="rd-tree">${skeletonLines(3)}</div>
      </section>
      <section class="ab-rd-section">
        <div id="rd-users-head"></div>
        <div class="ab-rd-body" id="rd-users">${skeletonLines(2)}</div>
      </section>
      <section class="ab-rd-section">
        <div id="rd-ledger-head"></div>
        <div class="ab-rd-body" id="rd-ledger">${skeletonLines(3)}</div>
      </section>`;
}

/** The agency dialog's head: status, commission, credit, defaults, contact, and the edit/suspend actions. */
function agencyHeadHTML(root, suspended) {
  return `
      <div class="ab-stack-3">
        <div class="ab-kv">
          <div class="ab-kv-row"><span class="ab-kv-k">Status</span><span class="ab-kv-v">${statusBadge(root.status)}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Commission</span><span class="ab-kv-v">${commissionCell(root)}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Credit limit</span><span class="ab-kv-v">${esc(fmtMoney(root.credit_limit, root.credit_currency))}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Country</span><span class="ab-kv-v">${root.country_code ? esc(`${countryName(root.country_code)} (${root.country_code})`) : '<span class="ab-muted">Not set</span>'}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Default language / currency</span><span class="ab-kv-v">${esc(String(root.default_language || '').toUpperCase())} · ${esc(root.default_currency)}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Contact</span><span class="ab-kv-v">${esc([root.contact_email, root.contact_phone].filter(Boolean).join(' · ') || '—')}</span></div>
          ${root.linked_client ? `<div class="ab-kv-row"><span class="ab-kv-k">API client</span><span class="ab-kv-v">${linkedClientHTML(root)}</span></div>` : ''}
        </div>
        <div class="ab-btnrow">
          <button type="button" class="ab-btn ab-btn--outline" data-edit-root>${icon('pencil')}<span>Edit agency</span></button>
          ${suspended
            ? `<button type="button" class="ab-btn ab-btn--outline" data-status="active">${icon('play')}<span>Reactivate</span></button>`
            : `<button type="button" class="ab-btn ab-btn--danger" data-status="suspended">${icon('lock')}<span>Suspend</span></button>`}
        </div>
      </div>`;
}

/** The agency tree table; the selected agency's button is pressed. */
function agencyTreeHTML(tree, selectedId) {
  return `
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr><th>Agency</th><th>Status</th><th class="ab-num">Commission</th><th class="ab-num">Credit limit</th><th class="ab-num">Users</th><th></th></tr></thead>
          <tbody>
            ${tree.map((a) => {
              const on = a.id === selectedId;
              return `<tr data-node="${esc(a.id)}">
                <td class="ab-td-strong" data-label="Agency"><span style="display:inline-block;padding-left:calc(${Number(a.depth) || 0} * var(--space-5))">${a.depth ? icon('chevron-right', 'ab-i--sm') : ''}${esc(a.name)}</span></td>
                <td data-label="Status">${statusBadge(a.status)}</td>
                <td class="ab-num" data-label="Commission">${commissionCell(a)}</td>
                <td class="ab-num" data-label="Credit limit">${esc(fmtMoney(a.credit_limit, a.credit_currency))}</td>
                <td class="ab-num" data-label="Users">${fmtNumber(a.user_count)}</td>
                <td><div class="ab-btnrow" style="justify-content:flex-end">
                  <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-suppliers>${icon('shield')}<span>Supplier access</span></button>
                  <button type="button" class="ab-btn ab-btn--sm ${on ? 'ab-btn--brand' : 'ab-btn--outline'}" data-select aria-pressed="${on}">${icon(on ? 'check' : 'eye')}<span>${on ? 'Selected' : 'Users & ledger'}</span></button>
                </div></td>
              </tr>`;
            }).join('')}
          </tbody>
        </table>
      </div>`;
}

/** The selected agency's users table. */
function agencyUsersHTML(users) {
  return `
        <div class="ab-tablewrap">
          <table class="ab-table">
            <thead><tr><th>User</th><th>Role</th><th>Language</th><th>Status</th><th>Last sign-in</th><th></th></tr></thead>
            <tbody>
              ${users.map((u) => `<tr data-user="${esc(u.id)}">
                  <td class="ab-td-strong" data-label="User">${esc(u.full_name)}<div class="ab-caption ab-muted">${esc(u.email)}</div></td>
                  <td data-label="Role">${esc(humanize(u.role))}</td>
                  <td data-label="Language">${u.language ? esc(String(u.language).toUpperCase()) : '<span class="ab-muted">Agency default</span>'}</td>
                  <td data-label="Status"><span class="ab-status ab-status--${u.status === 'active' ? 'success' : 'neutral'}">${esc(humanize(u.status))}</span></td>
                  <td class="ab-caption ab-muted" data-label="Last sign-in">${esc(u.last_login_at ? fmtDateTime(u.last_login_at) : 'Never')}</td>
                  <td><div class="ab-btnrow" style="justify-content:flex-end">
                    <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-edit-user>${icon('pencil')}<span>Edit</span></button>
                    <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-reset-user>${icon('key')}<span>Reset password</span></button>
                  </div></td>
                </tr>`).join('')}
            </tbody>
          </table>
        </div>`;
}

/** The selected agency's ledger page and its pager. */
function agencyLedgerHTML(entries, ledgerOffset, total) {
  return `<div class="ab-tablewrap">
            <table class="ab-table">
              <thead><tr><th>Date</th><th>Kind</th><th class="ab-num">Amount</th><th>Booking</th><th>Note</th><th>By</th></tr></thead>
              <tbody>
                ${entries.map((e) => `<tr>
                    <td class="ab-caption" data-label="Date">${esc(fmtDateTime(e.created_at))}</td>
                    <td data-label="Kind">${esc(humanize(e.kind))}</td>
                    <td class="ab-num" data-label="Amount">${esc(fmtMoney(e.amount, e.currency))}</td>
                    <td class="ab-mono" data-label="Booking">${e.booking_id ? esc(e.booking_id) : '<span class="ab-muted">—</span>'}</td>
                    <td data-label="Note">${e.note ? esc(e.note) : '<span class="ab-muted">—</span>'}</td>
                    <td class="ab-caption ab-muted" data-label="By">${esc(e.created_by || '—')}</td>
                  </tr>`).join('')}
              </tbody>
            </table>
          </div>
          <div class="ab-pager">
            <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-page="-1"${ledgerOffset <= 0 ? ' disabled' : ''}>${icon('chevron-left')}<span>Newer</span></button>
            <span class="ab-pager-info">${fmtNumber(ledgerOffset + 1)}–${fmtNumber(ledgerOffset + entries.length)} of ${fmtNumber(total)}</span>
            <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-page="1"${ledgerOffset + entries.length >= total ? ' disabled' : ''}><span>Older</span>${icon('chevron-right')}</button>
          </div>`;
}

/**
 * One root agency, opened from the list. The subtree is read-only; selecting
 * an agency in it shows that agency's users and ledger, because the operator
 * may recover a user anywhere below the root. Only the root itself can be
 * edited, suspended or have a payment recorded here.
 */
function openAgencyDialog(initialRoot, onListChanged) {
  let root = initialRoot;
  let tree = [];
  let selectedId = root.id;
  let ledgerOffset = 0;
  let usersCache = [];

  const container = document.createElement('div');
  container.className = 'ab-stack-6';
  const overlay = openOverlay({ title: root.name, body: container, wide: true });

  const selected = () => tree.find((a) => a.id === selectedId) || root;

  function shell() {
    container.innerHTML = agencyDialogShellHTML();
  }

  function renderHead() {
    const suspended = root.status !== 'active';
    $('#rd-head', container).innerHTML = agencyHeadHTML(root, suspended);
  }

  function renderTree() {
    const el = $('#rd-tree', container);
    if (!tree.length) {
      el.innerHTML = '<p class="ab-caption ab-muted">No agencies in this tree.</p>';
      return;
    }
    el.innerHTML = agencyTreeHTML(tree, selectedId);
  }

  async function loadTree() {
    try {
      const res = await api.admin.retail.tree(root.id);
      tree = res.agencies || [];
      const fresh = tree.find((a) => a.id === root.id);
      if (fresh) root = fresh;
      if (!tree.some((a) => a.id === selectedId)) selectedId = root.id;
      renderHead();
      renderTree();
    } catch (err) {
      $('#rd-tree', container).innerHTML = errorState(err, { retryLabel: 'Load the tree again' });
      const retry = $('[data-retry]', $('#rd-tree', container));
      if (retry) retry.addEventListener('click', loadTree);
    }
  }

  /* --- users of the selected agency --- */

  async function loadUsers() {
    const agency = selected();
    $('#rd-users-head', container).innerHTML = sectionHead(`Users — ${agency.name}`,
      `<button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-add-user>${icon('user-plus')}<span>Add user</span></button>`, 'ab-sec--band');
    const el = $('#rd-users', container);
    el.innerHTML = skeletonLines(2);
    try {
      const res = await api.admin.retail.users(agency.id);
      if (agency.id !== selectedId) return; // the operator selected another agency meanwhile
      const users = res.users || [];
      if (!users.length) {
        el.innerHTML = '<p class="ab-caption ab-muted">This agency has no users.</p>';
        return;
      }
      el.innerHTML = agencyUsersHTML(users);
      usersCache = users;
    } catch (err) {
      el.innerHTML = errorState(err, { retryLabel: 'Load users again' });
      const retry = $('[data-retry]', el);
      if (retry) retry.addEventListener('click', loadUsers);
    }
  }

  /* --- ledger of the selected agency --- */

  async function loadLedger() {
    const agency = selected();
    const isRoot = !agency.parent_id;
    $('#rd-ledger-head', container).innerHTML = sectionHead(`Ledger — ${agency.name}`, isRoot
      ? `<button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pay>${icon('banknote')}<span>Record payment</span></button>`
      : '<span class="ab-caption ab-muted">Its parent agency records this agency’s payments.</span>', 'ab-sec--band');
    const el = $('#rd-ledger', container);
    el.innerHTML = skeletonLines(3);
    try {
      const res = await api.admin.retail.ledger(agency.id, { limit: LEDGER_PAGE, offset: ledgerOffset });
      if (agency.id !== selectedId) return;
      const c = res.credit || {};
      const entries = res.entries || [];
      const total = Number(res.total) || 0;
      const cur = c.credit_currency || agency.credit_currency;
      const credit = `<div class="ab-kv">
          <div class="ab-kv-row"><span class="ab-kv-k">Credit limit</span><span class="ab-kv-v">${c.unlimited ? 'Unlimited' : esc(fmtMoney(c.credit_limit, cur))}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Outstanding</span><span class="ab-kv-v">${esc(fmtMoney(c.outstanding, cur))}</span></div>
          <div class="ab-kv-row ab-kv-row--total"><span class="ab-kv-k">Available</span><span class="ab-kv-v">${c.unlimited ? 'Unlimited' : esc(fmtMoney(c.available, cur))}</span></div>
        </div>`;
      const table = entries.length
        ? agencyLedgerHTML(entries, ledgerOffset, total)
        : '<p class="ab-caption ab-muted">No ledger entries yet.</p>';
      el.innerHTML = `<div class="ab-stack-4">${credit}${table}</div>`;
    } catch (err) {
      el.innerHTML = errorState(err, { retryLabel: 'Load the ledger again' });
      const retry = $('[data-retry]', el);
      if (retry) retry.addEventListener('click', loadLedger);
    }
  }

  /* --- events --- */

  async function refreshAll() {
    await loadTree();
    loadUsers();
    loadLedger();
    onListChanged();
  }

  container.addEventListener('click', (e) => {
    if (e.target.closest('[data-edit-root]')) {
      openEditAgency(root, (saved) => {
        root = { ...root, ...saved };
        overlay.surface.querySelector('h2').textContent = root.name;
        refreshAll();
      });
      return;
    }
    const statusBtn = e.target.closest('[data-status]');
    if (statusBtn) {
      const next = statusBtn.dataset.status;
      const suspend = next === 'suspended';
      openConfirm({
        title: suspend ? `Suspend ${root.name}?` : `Reactivate ${root.name}?`,
        body: suspend
          ? `Every user of ${root.name} and of every agency below it is refused at sign-in until the agency is reactivated. Existing bookings are not touched.${root.linked_client
            ? ` This closes the retail website only: the linked API client ${root.linked_client.name} and its API key keep working.`
            : ''}`
          : `${root.name} and its agencies can sign in and book again.`,
        confirmLabel: suspend ? 'Suspend' : 'Reactivate',
        confirmIcon: suspend ? 'lock' : 'play',
        onConfirm: async () => {
          const saved = await run(() => api.admin.retail.updateAgency(root.id, { status: next }),
            suspend ? 'Agency suspended.' : 'Agency reactivated.');
          if (saved) {
            root = { ...root, ...saved };
            refreshAll();
          }
        },
      });
      return;
    }
    const node = e.target.closest('[data-node]');
    if (node && e.target.closest('[data-suppliers]')) {
      const id = Number(node.dataset.node);
      const agency = tree.find((a) => a.id === id) || root;
      openSupplierAccess({ kind: 'agency', id, name: agency.name });
      return;
    }
    if (node && e.target.closest('[data-select]')) {
      const id = Number(node.dataset.node);
      if (id === selectedId) return;
      selectedId = id;
      ledgerOffset = 0;
      renderTree();
      loadUsers();
      loadLedger();
      return;
    }
    if (e.target.closest('[data-add-user]')) {
      openUserCreate(selected(), () => { loadUsers(); loadTree(); onListChanged(); });
      return;
    }
    const userRow = e.target.closest('[data-user]');
    if (userRow) {
      const user = usersCache.find((u) => String(u.id) === userRow.dataset.user);
      if (!user) return;
      if (e.target.closest('[data-edit-user]')) openUserEdit(user, loadUsers);
      else if (e.target.closest('[data-reset-user]')) openUserPassword(user);
      return;
    }
    if (e.target.closest('[data-pay]')) {
      openPayment(selected(), () => { ledgerOffset = 0; loadLedger(); });
      return;
    }
    const page = e.target.closest('[data-page]');
    if (page && !page.disabled) {
      ledgerOffset = Math.max(0, ledgerOffset + Number(page.dataset.page) * LEDGER_PAGE);
      loadLedger();
    }
  });

  shell();
  renderHead();
  loadTree().then(() => {
    loadUsers();
    loadLedger();
  });
}

/* --- users --------------------------------------------------------------- */

function roleOptions(selected) {
  return optionList(ROLES.map((r) => [r, humanize(r)]), selected);
}

function openUserCreate(agency, onSaved) {
  const overlay = openOverlay({
    title: `Add user — ${agency.name}`,
    body: `<div class="ab-stack-3">
      <div class="ab-field">
        <label for="ru-email">E-mail</label>
        <input class="ab-input" id="ru-email" type="email" required maxlength="254" autocomplete="off" data-autofocus>
      </div>
      <div class="ab-field">
        <label for="ru-name">Full name</label>
        <input class="ab-input" id="ru-name" required maxlength="200" autocomplete="off">
      </div>
      <div class="ab-field">
        <label for="ru-role">Role</label>
        <select class="ab-input" id="ru-role">${roleOptions('operations')}</select>
      </div>
      <div class="ab-field">
        <label for="ru-lang">Language</label>
        <select class="ab-input" id="ru-lang"><option value="">Agency default</option>${optionList(LANGUAGES, '')}</select>
      </div>
      <div class="ab-field">
        <label for="ru-password">Password</label>
        <input class="ab-input" id="ru-password" type="password" required minlength="${MIN_PASSWORD}" maxlength="128" autocomplete="new-password">
        <p class="ab-caption ab-muted">${MIN_PASSWORD} to 128 characters. Share it with the user out of band.</p>
      </div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="ru-save">${icon('user-plus')}<span>Add user</span></button>`,
  });
  const s = overlay.surface;
  $('#ru-save', s).addEventListener('click', async () => {
    const payload = {
      email: $('#ru-email', s).value.trim(),
      full_name: $('#ru-name', s).value.trim(),
      role: $('#ru-role', s).value,
      password: $('#ru-password', s).value,
    };
    const lang = $('#ru-lang', s).value;
    if (lang) payload.language = lang;
    if (!payload.email || !payload.full_name) {
      toast('E-mail and full name are required.', 'danger');
      return;
    }
    if (payload.password.length < MIN_PASSWORD) {
      toast(`The password must be at least ${MIN_PASSWORD} characters.`, 'danger');
      return;
    }
    const created = await run(() => api.admin.retail.createUser(agency.id, payload), `User “${payload.email}” added.`);
    if (created) {
      overlay.close();
      onSaved();
    }
  });
}

function openUserEdit(user, onSaved) {
  const overlay = openOverlay({
    title: `Edit ${user.email}`,
    body: `<div class="ab-stack-3">
      <div class="ab-field">
        <label for="ru-name">Full name</label>
        <input class="ab-input" id="ru-name" required maxlength="200" autocomplete="off" value="${esc(user.full_name)}">
      </div>
      <div class="ab-field">
        <label for="ru-role">Role</label>
        <select class="ab-input" id="ru-role">${roleOptions(user.role)}</select>
        <p class="ab-caption ab-muted">An agency must keep at least one active admin.</p>
      </div>
      <div class="ab-field">
        <label for="ru-lang">Language</label>
        <select class="ab-input" id="ru-lang"><option value="">Agency default</option>${optionList(LANGUAGES, user.language || '')}</select>
      </div>
      <div class="ab-field">
        <label for="ru-status">Status</label>
        <select class="ab-input" id="ru-status">${optionList([['active', 'Active'], ['disabled', 'Disabled']], user.status)}</select>
      </div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="ru-save">${icon('check')}<span>Save</span></button>`,
  });
  const s = overlay.surface;
  $('#ru-save', s).addEventListener('click', async () => {
    const payload = {
      full_name: $('#ru-name', s).value.trim(),
      role: $('#ru-role', s).value,
      language: $('#ru-lang', s).value,
      status: $('#ru-status', s).value,
    };
    if (!payload.full_name) {
      toast('Full name is required.', 'danger');
      return;
    }
    const saved = await run(() => api.admin.retail.updateUser(user.id, payload), 'User updated.');
    if (saved) {
      overlay.close();
      onSaved();
    }
  });
}

function openUserPassword(user) {
  const overlay = openOverlay({
    title: `Reset password — ${user.email}`,
    body: `<div class="ab-stack-3">
      <p class="ab-body-sm">The recovery path when an agency has locked itself out. The user's old password stops working immediately.</p>
      <div class="ab-field">
        <label for="ru-new-password">New password</label>
        <input class="ab-input" id="ru-new-password" type="password" required minlength="${MIN_PASSWORD}" maxlength="128" autocomplete="new-password" data-autofocus>
        <p class="ab-caption ab-muted">${MIN_PASSWORD} to 128 characters.</p>
      </div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="ru-pw-save">${icon('key')}<span>Reset password</span></button>`,
  });
  $('#ru-pw-save', overlay.surface).addEventListener('click', async () => {
    const password = $('#ru-new-password', overlay.surface).value;
    if (password.length < MIN_PASSWORD) {
      toast(`The password must be at least ${MIN_PASSWORD} characters.`, 'danger');
      return;
    }
    const saved = await run(() => api.admin.retail.updateUser(user.id, { password }), `Password reset for ${user.email}.`);
    if (saved) overlay.close();
  });
}

/* --- payments ------------------------------------------------------------ */

function openPayment(agency, onSaved) {
  const overlay = openOverlay({
    title: `Record payment — ${agency.name}`,
    body: `<div class="ab-stack-3">
      <div class="ab-field">
        <label for="rp-amount">Amount (${esc(agency.credit_currency)})</label>
        <input class="ab-input" id="rp-amount" type="number" step="0.01" min="0.01" data-autofocus>
        <p class="ab-caption ab-muted">Recorded in the agency's credit currency; it reduces what the agency owes.</p>
      </div>
      <div class="ab-field">
        <label for="rp-note">Note</label>
        <textarea class="ab-input" id="rp-note" rows="2" maxlength="500"></textarea>
      </div>
      <div data-rp-error></div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="rp-save">${icon('plus')}<span>Record payment</span></button>`,
  });
  $('#rp-save', overlay.surface).addEventListener('click', async () => {
    const amount = Number($('#rp-amount', overlay.surface).value.trim());
    if (!(amount > 0)) {
      toast('The amount must be greater than zero.', 'danger');
      return;
    }
    const payload = { amount, note: $('#rp-note', overlay.surface).value.trim() };
    const errBox = $('[data-rp-error]', overlay.surface);
    errBox.innerHTML = '';
    let saved = null;
    try {
      saved = await api.admin.retail.recordPayment(agency.id, payload);
      toast('Payment recorded.');
    } catch (err) {
      // A root in client mode is paid on its linked API client (409 payments_recorded_on_client).
      const reason = err && err.details && err.details.reason;
      if (reason === 'payments_recorded_on_client') {
        errBox.innerHTML = `${alertStrip(linkReasonText(reason), 'warning', 'Record this payment on the client')}
          <p class="ab-caption" style="margin-top:var(--space-2)"><a href="/admin/clients" data-rp-clients>Open Clients</a></p>`;
      } else {
        toast((err && err.message) || 'The request failed.', 'danger');
      }
    }
    if (saved) {
      overlay.close();
      onSaved();
    }
  });
}

/* ==========================================================================
   Settings tab
   ========================================================================== */

const SETTING_LABELS = {
  default_markup_percent: 'Default markup',
  cancel_buffer_hours: 'Cancellation buffer',
  search_stage_timeouts_ms: 'Search budget tiers',
  proforma_vat_percent: 'Proforma VAT',
};

/** Mirrors internal/retail/settings.go so a bad value is caught before the round trip. */
function validateSettings(markupRaw, bufferRaw, stagesRaw, vatRaw = '0') {
  const markup = Number(markupRaw);
  if (markupRaw === '' || !(markup >= 0 && markup <= 100)) {
    return { error: 'The default markup must be a number between 0 and 100.' };
  }
  const buffer = Number(bufferRaw);
  if (bufferRaw === '' || !Number.isInteger(buffer) || buffer < 0 || buffer > 336) {
    return { error: 'The cancellation buffer must be a whole number of hours between 0 and 336.' };
  }
  const parts = stagesRaw.split(',').map((p) => p.trim()).filter((p) => p !== '');
  if (parts.length < 1 || parts.length > 5) {
    return { error: 'Give 1 to 5 stage timeouts, separated by commas.' };
  }
  const stages = parts.map(Number);
  if (stages.some((ms) => !Number.isInteger(ms) || ms < 1000 || ms > 30000)) {
    return { error: 'Each stage timeout must be a whole number from 1000 to 30000 ms.' };
  }
  if (stages.some((ms, i) => i > 0 && ms <= stages[i - 1])) {
    return { error: 'Stage timeouts must be strictly ascending.' };
  }
  const vat = Number(vatRaw);
  if (vatRaw === '' || !(vat >= 0 && vat <= 100)) {
    return { error: 'The proforma VAT must be a number between 0 and 100.' };
  }
  return { payload: { default_markup_percent: markup, cancel_buffer_hours: buffer, search_stage_timeouts_ms: stages, proforma_vat_percent: vat } };
}

/* ==========================================================================
   Disputes tab (read-only): the work happens in the Salesforce Case.
   ========================================================================== */

const DISPUTE_PAGE = 50;
const DISPUTE_CATEGORIES = {
  not_as_booked: 'Room / hotel not as booked', overbooking_walk: 'Overbooking / walk',
  wrong_price: 'Wrong price / charge', cancellation_noshow_charge: 'Cancellation / no-show charge', other: 'Other',
};
const DISPUTE_TONES = { open: 'info', in_review: 'info', awaiting_agency: 'warning', resolved: 'success', rejected: 'neutral' };

async function renderDisputes(mount, ctx, offset = 0, status = '') {
  mount.innerHTML = skeletonLines(5);
  let res;
  try {
    res = await api.admin.retail.disputes({ limit: DISPUTE_PAGE, offset, status });
  } catch (err) {
    if (ctx.isStale()) return;
    mount.innerHTML = errorState(err, { retryLabel: 'Load disputes again' });
    const retry = $('[data-retry]', mount);
    if (retry) retry.addEventListener('click', () => renderDisputes(mount, ctx, offset, status));
    return;
  }
  if (ctx.isStale()) return;
  const rows = res.disputes || [];
  const total = res.total || 0;
  const syncCell = (d) => {
    if (d.sf_sync_status === 'synced') {
      const label = d.sf_case_number ? `Case ${d.sf_case_number}` : 'Case';
      return d.case_url
        ? `<a class="ab-link" href="${esc(d.case_url)}" target="_blank" rel="noopener noreferrer">${esc(label)}</a>`
        : esc(label);
    }
    const err = d.sf_last_error ? ` title="${esc(d.sf_last_error)}"` : '';
    return `<span class="ab-status ab-status--warning"${err}>Pending${d.sf_attempts ? ` (${esc(d.sf_attempts)} failed)` : ''}</span>`;
  };
  mount.innerHTML = `
    <div class="ab-stack-4">
      <div class="ab-field ab-field--inline">
        <label for="rd-status">Status</label>
        <select class="ab-input" id="rd-status">
          ${optionList([['', 'All'], ['open', 'Open'], ['in_review', 'In review'], ['awaiting_agency', 'Awaiting agency'], ['resolved', 'Resolved'], ['rejected', 'Rejected']], status)}
        </select>
      </div>
      ${rows.length ? `<div class="ab-tablewrap"><table class="ab-table">
        <thead><tr><th scope="col">Ref</th><th scope="col">Agency</th><th scope="col">Booking</th><th scope="col">Category</th>
          <th scope="col">Source</th><th scope="col">Status</th><th scope="col">Salesforce</th><th scope="col">Reported</th></tr></thead>
        <tbody>${rows.map((d) => `<tr>
          <td data-label="Ref"><span class="ab-mono">${esc(d.reference)}</span></td>
          <td data-label="Agency">${esc(d.agency_name)}<br><span class="ab-caption ab-muted">${esc(d.user_name)}</span></td>
          <td data-label="Booking">${esc(d.hotel_name)}<br><span class="ab-caption ab-muted ab-mono">${esc(d.itinerary_id || '')}</span></td>
          <td data-label="Category">${esc(DISPUTE_CATEGORIES[d.category] || humanize(d.category))}</td>
          <td data-label="Source">${esc(humanize(d.complaint_source))}</td>
          <td data-label="Status"><span class="ab-status ab-status--${DISPUTE_TONES[d.status] || 'neutral'}">${esc(humanize(d.status))}</span>${d.sf_status ? `<br><span class="ab-caption ab-muted">${esc(d.sf_status)}</span>` : ''}</td>
          <td data-label="Salesforce">${syncCell(d)}</td>
          <td data-label="Reported">${esc(fmtDateTime(d.created_at))}</td></tr>`).join('')}</tbody></table></div>
        <p class="ab-caption ab-muted">${esc(fmtNumber(offset + 1))}–${esc(fmtNumber(offset + rows.length))} of ${esc(fmtNumber(total))}
          ${offset > 0 ? '<button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-prev>Previous</button>' : ''}
          ${offset + rows.length < total ? '<button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-next>Next</button>' : ''}</p>`
    : emptyState('No disputes', status ? 'No dispute has this status.' : 'Agencies have not reported any problem yet.', 'flag')}
    </div>`;
  $('#rd-status', mount).addEventListener('change', (e) => renderDisputes(mount, ctx, 0, e.target.value));
  $('[data-prev]', mount)?.addEventListener('click', () => renderDisputes(mount, ctx, Math.max(0, offset - DISPUTE_PAGE), status));
  $('[data-next]', mount)?.addEventListener('click', () => renderDisputes(mount, ctx, offset + DISPUTE_PAGE, status));
}

async function renderSettings(mount, ctx) {
  mount.innerHTML = skeletonLines(4);
  let settings;
  try {
    settings = await api.admin.retail.settings();
  } catch (err) {
    if (ctx.isStale()) return;
    mount.innerHTML = errorState(err, { retryLabel: 'Load settings again' });
    const retry = $('[data-retry]', mount);
    if (retry) retry.addEventListener('click', () => renderSettings(mount, ctx));
    return;
  }
  if (ctx.isStale()) return;
  paint(settings);

  function paint(s) {
    const invalid = (s.invalid || []).map((k) => SETTING_LABELS[k] || humanize(k));
    mount.innerHTML = `
      <div class="ab-card ab-card--pad">
        <form class="ab-stack-4" id="rs-form" novalidate>
          <p class="ab-body-sm ab-muted">Platform-wide: one retail markup default, one cancellation buffer and one search plan for every Organization.</p>
          ${invalid.length ? alertStrip(`A stored value did not validate and its default is in effect: ${invalid.join(', ')}. Save a valid value to replace it.`, 'warning', 'Invalid stored setting') : ''}
          <div class="ab-field">
            <label for="rs-markup">Default markup (%)</label>
            <input class="ab-input" id="rs-markup" type="number" step="0.01" min="0" max="100" value="${esc(s.default_markup_percent)}">
            <p class="ab-caption ab-muted">0 to 100. Applied to a root agency whose own commission is blank.</p>
          </div>
          <div class="ab-field">
            <label for="rs-buffer">Cancellation buffer (hours)</label>
            <input class="ab-input" id="rs-buffer" type="number" step="1" min="0" max="336" value="${esc(s.cancel_buffer_hours)}">
            <p class="ab-caption ab-muted">0 to 336 (14 days). The agency's free-cancellation deadline is this much earlier than the supplier's.</p>
          </div>
          <div class="ab-field">
            <label for="rs-stages">Search budget tiers (ms)</label>
            <input class="ab-input ab-mono" id="rs-stages" autocomplete="off" value="${esc((s.search_stage_timeouts_ms || []).join(', '))}">
            <p class="ab-caption ab-muted">The budget tiers; the longest is the search budget. One search per agent search: suppliers that honour an engine timeout are asked once per tier so their early results show sooner. 1 to 5 values, comma-separated, each 1000 to 30000 ms, strictly ascending — e.g. 2000, 4000, 8000.</p>
          </div>
          <div class="ab-field">
            <label for="rs-vat">Proforma VAT (%)</label>
            <input class="ab-input" id="rs-vat" type="number" step="0.01" min="0" max="100" value="${esc(s.proforma_vat_percent ?? 0)}">
            <p class="ab-caption ab-muted">0 to 100. 0 shows no VAT on a proforma; above 0 the proforma splits net, VAT and gross. Whether retail sales carry VAT is a finance decision.</p>
          </div>
          <div id="rs-error"></div>
          <div class="ab-btnrow">
            <button type="submit" class="ab-btn ab-btn--brand" id="rs-save">${icon('save')}<span>Save settings</span></button>
          </div>
        </form>
      </div>`;

    $('#rs-form', mount).addEventListener('submit', async (e) => {
      e.preventDefault();
      const errEl = $('#rs-error', mount);
      const checked = validateSettings(
        $('#rs-markup', mount).value.trim(),
        $('#rs-buffer', mount).value.trim(),
        $('#rs-stages', mount).value,
        $('#rs-vat', mount).value.trim(),
      );
      if (checked.error) {
        errEl.innerHTML = alertStrip(checked.error, 'danger');
        return;
      }
      errEl.innerHTML = '';
      const btn = $('#rs-save', mount);
      btn.disabled = true;
      const saved = await run(() => api.admin.retail.updateSettings(checked.payload), 'Retail settings saved.');
      btn.disabled = false;
      if (saved && !ctx.isStale()) paint(saved);
    });
  }
}

/* ==========================================================================
   Invoices tab
   ----------------------------------------------------------------------------
   The proforma is generated by the platform; the legal invoice is issued by
   finance outside it. Here an operator uploads that invoice's PDF onto the
   booking (the agency downloads it and is e-mailed), replaces or removes it.
   "Due" is the current practice: invoice on the 4th day after check-out.
   ========================================================================== */

const INVOICES_PAGE = 25;

async function renderInvoices(mount, ctx) {
  let filter = 'due';
  let q = '';
  let offset = 0;
  mount.innerHTML = `
    <div class="ab-stack-4">
      <div class="ab-card ab-card--pad">
        <form class="ab-btnrow" id="inv-filter" novalidate>
          <select class="ab-input" id="inv-scope" aria-label="Bookings to show" style="max-width:260px">
            <option value="due">Invoice due (checked out 4+ days ago)</option>
            <option value="all">All accepted bookings</option>
          </select>
          <input class="ab-input" id="inv-q" type="search" placeholder="Reference, hotel, guest or agency" autocomplete="off" style="max-width:320px">
          <button type="submit" class="ab-btn ab-btn--outline">${icon('search')}<span>Search</span></button>
        </form>
      </div>
      <div id="inv-list">${skeletonLines(3)}</div>
    </div>`;
  const listEl = $('#inv-list', mount);
  let page = { bookings: [], total: 0 };

  async function load() {
    listEl.innerHTML = skeletonLines(3);
    try {
      page = await api.admin.retail.invoices({ filter, q, limit: INVOICES_PAGE, offset });
      if (ctx.isStale()) return;
      render();
    } catch (err) {
      if (ctx.isStale()) return;
      listEl.innerHTML = errorState(err, { retryLabel: 'Load bookings again' });
      const retry = $('[data-retry]', listEl);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render() {
    const rows = page.bookings || [];
    if (!rows.length) {
      listEl.innerHTML = emptyState({
        icon: 'file-text',
        title: filter === 'due' ? 'No invoices due' : 'No bookings found',
        body: filter === 'due'
          ? 'Every confirmed booking that checked out four or more days ago has its invoice.'
          : 'No accepted booking matches the search.',
      });
      return;
    }
    const from = offset + 1;
    const to = offset + rows.length;
    listEl.innerHTML = `
      ${sectionHead(filter === 'due' ? 'Invoice due' : 'Bookings', `${fmtNumber(page.total)} total`)}
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr>
            <th>Booking</th><th>Agency</th><th>Guest</th><th>Check-out</th><th class="ab-num">To invoice</th><th>Invoice</th><th></th>
          </tr></thead>
          <tbody>
            ${rows.map((b) => `<tr data-booking="${esc(b.id)}">
                <td class="ab-td-strong" data-label="Booking"><span class="ab-mono">${esc(b.reference)}</span><div class="ab-caption ab-muted">${esc(b.hotel)}</div></td>
                <td data-label="Agency">${esc(b.agency_name)}</td>
                <td data-label="Guest">${esc(b.guest || '—')}</td>
                <td data-label="Check-out">${esc(b.checkout)}<div class="ab-caption ab-muted">${b.days_since_checkout >= 0 ? `${fmtNumber(b.days_since_checkout)} days ago` : 'upcoming'}${b.status === 'confirmed' ? '' : ` · ${esc(humanize(b.status))}`}</div></td>
                <td class="ab-num" data-label="To invoice">${esc(fmtMoney(b.amount, b.currency))}</td>
                <td data-label="Invoice">${b.invoice
                  ? `<span class="ab-mono">${esc(b.invoice.invoice_number)}</span><div class="ab-caption ab-muted">${esc(b.invoice.invoice_date)} · ${esc(fmtMoney(b.invoice.amount, b.invoice.currency))}${b.invoice.has_file ? '' : ' · no file'}</div>`
                  : '<span class="ab-muted">—</span>'}</td>
                <td><div class="ab-btnrow" style="justify-content:flex-end">
                  <button type="button" class="ab-btn ab-btn--sm ab-btn--brand" data-upload>${icon('upload')}<span>${b.invoice ? 'Replace' : 'Upload invoice'}</span></button>
                  ${b.invoice && b.invoice.has_file ? `<a class="ab-btn ab-btn--sm ab-btn--outline" href="/internal/v1/retail/bookings/${esc(b.id)}/invoice" target="_blank" rel="noopener">${icon('file-text')}<span>View</span></a>` : ''}
                  ${b.invoice ? `<button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-delete>${icon('trash')}<span>Delete</span></button>` : ''}
                </div></td>
              </tr>`).join('')}
          </tbody>
        </table>
      </div>
      <div class="ab-btnrow">
        <span class="ab-caption ab-muted">${fmtNumber(from)}–${fmtNumber(to)} of ${fmtNumber(page.total)}</span>
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-prev ${offset === 0 ? 'disabled' : ''}>Previous</button>
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-next ${to >= page.total ? 'disabled' : ''}>Next</button>
      </div>`;
  }

  listEl.addEventListener('click', (e) => {
    if (e.target.closest('[data-prev]')) {
      offset = Math.max(0, offset - INVOICES_PAGE);
      load();
      return;
    }
    if (e.target.closest('[data-next]')) {
      offset += INVOICES_PAGE;
      load();
      return;
    }
    const row = e.target.closest('[data-booking]');
    if (!row) return;
    const b = (page.bookings || []).find((x) => String(x.id) === row.dataset.booking);
    if (!b) return;
    if (e.target.closest('[data-upload]')) openInvoiceUpload(b, load);
    if (e.target.closest('[data-delete]')) {
      openConfirm({
        title: `Delete invoice ${b.invoice.invoice_number}?`,
        body: `The agency will no longer be able to download it from booking ${b.reference}. This is recorded in the audit trail.`,
        confirmLabel: 'Delete invoice',
        onConfirm: async () => {
          const done = await run(() => api.admin.retail.deleteInvoice(b.id), 'Invoice deleted.');
          if (done !== null) load();
        },
      });
    }
  });

  $('#inv-filter', mount).addEventListener('submit', (e) => {
    e.preventDefault();
    filter = $('#inv-scope', mount).value;
    q = $('#inv-q', mount).value.trim();
    offset = 0;
    load();
  });

  await load();
}

/** Upload (or replace) the PDF finance issued for a booking. */
function openInvoiceUpload(b, onSaved) {
  const today = new Date().toISOString().slice(0, 10);
  const inv = b.invoice;
  const overlay = openOverlay({
    title: `${inv ? 'Replace' : 'Upload'} invoice — ${b.reference}`,
    body: `<div class="ab-stack-3">
      <p class="ab-body-sm ab-muted">${esc(b.agency_name)} owes ${esc(fmtMoney(b.amount, b.currency))} for this booking. The agency is e-mailed the PDF.</p>
      <div class="ab-field">
        <label for="iu-file">Invoice PDF (max 10 MB)</label>
        <input class="ab-input" id="iu-file" type="file" accept="application/pdf,.pdf" data-autofocus>
      </div>
      <div class="ab-field">
        <label for="iu-number">Invoice number</label>
        <input class="ab-input" id="iu-number" maxlength="64" autocomplete="off" value="${esc(inv ? inv.invoice_number : '')}">
      </div>
      <div class="ab-field">
        <label for="iu-date">Invoice date</label>
        <input class="ab-input" id="iu-date" type="date" value="${esc(inv ? inv.invoice_date : today)}">
      </div>
      <div class="ab-field">
        <label for="iu-amount">Amount</label>
        <input class="ab-input" id="iu-amount" type="number" step="0.01" min="0.01" value="${esc(inv ? inv.amount : b.amount)}">
      </div>
      <div class="ab-field">
        <label for="iu-currency">Currency</label>
        <select class="ab-input" id="iu-currency">${currencyOptions(inv ? inv.currency : b.currency)}</select>
      </div>
      <div id="iu-error"></div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="iu-save">${icon('upload')}<span>${inv ? 'Replace invoice' : 'Upload invoice'}</span></button>`,
  });
  const surface = overlay.surface;
  $('#iu-save', surface).addEventListener('click', async () => {
    const errEl = $('#iu-error', surface);
    const file = $('#iu-file', surface).files[0];
    const number = $('#iu-number', surface).value.trim();
    const date = $('#iu-date', surface).value;
    const amount = Number($('#iu-amount', surface).value);
    const fail = (msg) => { errEl.innerHTML = alertStrip(msg, 'danger'); };
    if (!file) return fail('Choose the invoice PDF.');
    if (file.size > 10 * 1024 * 1024) return fail('The invoice file is larger than 10 MB.');
    if (!number) return fail('Enter the invoice number.');
    if (!date) return fail('Enter the invoice date.');
    if (!(amount > 0)) return fail('The amount must be greater than zero.');
    errEl.innerHTML = '';
    const form = new FormData();
    form.set('file', file);
    form.set('invoice_number', number);
    form.set('invoice_date', date);
    form.set('amount', String(amount));
    form.set('currency', $('#iu-currency', surface).value);
    const btn = $('#iu-save', surface);
    btn.disabled = true;
    const saved = await run(() => api.admin.retail.uploadInvoice(b.id, form), 'Invoice saved; the agency has been e-mailed.');
    btn.disabled = false;
    if (saved) {
      overlay.close();
      onSaved();
    }
  });
}
