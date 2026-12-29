/* ============================================================================
   pages-accounts.js — operator account-management screens (contract §4.10)
   ----------------------------------------------------------------------------
   /admin/clients   Clients — a USD credit limit, payment history, and the
                     hard refusal a booking over the limit gets (Step 5 of
                     the accounts/credit-parity plan). The partner keys under
                     them are partner-keys.js.

   pageAdminUsers (Step 3, /admin/users) lives in this same file; each export
   is self-contained and does not share module state with the other.
   ========================================================================== */

import {
  $, api, esc, icon, fmtNumber, fmtMoney, fmtDateTime, sectionHead, skeletonLines, pageHead,
  emptyState, errorState, openOverlay, openConfirm, toast,
} from './core.js';
import { openSupplierAccess, supplierAccessSummary } from './supplier-access.js';
import { retailLinkCellHTML, singleLimitCellHTML, clientStatusLinkNote, mountRetailLinkSection } from './client-retail-link.js';
import { mountPartnerKeyList, mountClientKeys, apiKeyOptions } from './partner-keys.js';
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

/* ==========================================================================
   /admin/users
   ========================================================================== */

export async function pageAdminUsers(ctx) {
  ctx.view.innerHTML = `
    <div class="ab-stack-4">
      ${pageHead('Users', { lead: 'Platform operators and organization accounts. Passwords are stored hashed; PORTAL_USERS only seeds the first account.' })}
      <div class="ab-card ab-card--pad">
        <div class="ab-btnrow">
          <button type="button" class="ab-btn ab-btn--brand" id="user-new">${icon('plus')}<span>New user</span></button>
        </div>
      </div>
      <div id="user-list">${skeletonLines(3)}</div>
    </div>`;

  const listEl = $('#user-list', ctx.view);

  async function load() {
    listEl.innerHTML = skeletonLines(3);
    try {
      const res = await api.admin.portalUsers();
      if (ctx.isStale()) return;
      render(res.users || []);
    } catch (err) {
      listEl.innerHTML = errorState(err, { retryLabel: 'Load users again' });
      const retry = $('[data-retry]', listEl);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render(users) {
    if (!users.length) {
      listEl.innerHTML = emptyState({
        icon: 'users',
        title: 'No users yet',
        body: 'Add one above. PORTAL_USERS only seeds the very first account.',
      });
      return;
    }
    listEl.innerHTML = `
      ${sectionHead('Users', `${fmtNumber(users.length)} total`)}
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr>
            <th>Username</th><th>Kind</th><th>Role</th><th>Status</th><th>Updated</th><th></th>
          </tr></thead>
          <tbody>
            ${users
              .map((u) => `<tr data-user="${esc(u.id)}" data-username="${esc(u.username)}">
                  <td class="ab-td-strong" data-label="Username">${esc(u.username)}</td>
                  <td data-label="Kind">${u.organization_id ? esc(u.organization_name || 'Organization') : '<span class="ab-badge ab-badge--brand">Platform</span>'}</td>
                  <td data-label="Role">${esc(u.role)}</td>
                  <td data-label="Status"><span class="ab-status ab-status--${u.status === 'active' ? 'success' : 'neutral'}">${esc(u.status)}</span></td>
                  <td class="ab-caption ab-muted" data-label="Updated">${fmtDateTime(u.updated_at)}</td>
                  <td>
                    <div class="ab-btnrow" style="justify-content:flex-end">
                      <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-edit>${icon('pencil')}<span>Edit</span></button>
                      <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-reset>${icon('key')}<span>Reset password</span></button>
                      <button type="button" class="ab-btn ab-btn--sm ab-btn--danger" data-delete>${icon('trash')}<span>Delete</span></button>
                    </div>
                  </td>
                </tr>`)
              .join('')}
          </tbody>
        </table>
      </div>`;
  }

  listEl.addEventListener('click', (e) => {
    const row = e.target.closest('[data-user]');
    if (!row) return;
    const id = row.dataset.user;
    const username = row.dataset.username || 'this user';
    if (e.target.closest('[data-edit]')) openUserEditOverlay(id, username, load);
    else if (e.target.closest('[data-reset]')) openUserPasswordOverlay(id, username);
    else if (e.target.closest('[data-delete]')) {
      openConfirm({
        title: `Delete ${username}?`,
        body: `Deleting ${username} removes portal access immediately. A deployment cannot be left with zero active users.`,
        confirmLabel: 'Delete',
        onConfirm: async () => {
          // deletePortalUser answers 204 No Content on success, so run()'s
          // "null means failure" convention cannot tell success from failure
          // here -- a plain try/catch can.
          try {
            await api.admin.deletePortalUser(id);
            toast(`${username} deleted.`);
            load();
          } catch (err) {
            toast((err && err.message) || 'The request failed.', 'danger');
          }
        },
      });
    }
  });

  $('#user-new', ctx.view).addEventListener('click', () => openUserCreateOverlay(load));

  await load();
}

function userFormFields(user) {
  const role = user ? user.role : 'operator';
  return `
    <div class="ab-stack-3">
      ${user ? '' : `<div class="ab-field">
        <label for="uf-username">Username</label>
        <input class="ab-input" id="uf-username" required maxlength="64" autocomplete="off">
      </div>
      <div class="ab-field">
        <label for="uf-password">Password</label>
        <input class="ab-input" id="uf-password" type="password" required minlength="12" autocomplete="new-password">
        <p class="ab-caption ab-muted">At least 12 characters.</p>
      </div>`}
      <div class="ab-field">
        <label for="uf-role">Role</label>
        <select class="ab-input" id="uf-role">
          <option value="viewer"${role === 'viewer' ? ' selected' : ''}>Viewer</option>
          <option value="operator"${role === 'operator' ? ' selected' : ''}>Operator</option>
          <option value="developer"${role === 'developer' ? ' selected' : ''}>Developer (API docs and own test key only)</option>
          <option value="platform_owner"${role === 'platform_owner' ? ' selected' : ''}>Platform owner</option>
        </select>
        <p class="ab-caption ab-muted">Platform owner carries no Organization and requires an existing platform owner to grant.</p>
      </div>
      ${user ? `<div class="ab-field">
        <label for="uf-status">Status</label>
        <select class="ab-input" id="uf-status">
          <option value="active"${user.status === 'active' ? ' selected' : ''}>Active</option>
          <option value="disabled"${user.status === 'disabled' ? ' selected' : ''}>Disabled</option>
        </select>
      </div>` : ''}
    </div>`;
}

function openUserCreateOverlay(onSaved) {
  const overlay = openOverlay({
    title: 'New user',
    body: userFormFields(null),
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="uf-save">${icon('plus')}<span>Add user</span></button>`,
  });
  $('#uf-save', overlay.surface).addEventListener('click', async () => {
    const username = $('#uf-username', overlay.surface).value.trim();
    const password = $('#uf-password', overlay.surface).value;
    const role = $('#uf-role', overlay.surface).value;
    if (!username) {
      toast('Username is required.', 'danger');
      return;
    }
    if (password.length < 12) {
      toast('Password must be at least 12 characters.', 'danger');
      return;
    }
    const created = await run(() => api.admin.createPortalUser({ username, password, role }), `User “${username}” added.`);
    if (created) {
      overlay.close();
      onSaved();
    }
  });
}

function openUserEditOverlay(id, username, onSaved) {
  run(() => api.admin.portalUsers()).then((res) => {
    const user = (res && res.users || []).find((u) => String(u.id) === String(id));
    if (!user) return;
    const overlay = openOverlay({
      title: `Edit ${username}`,
      body: userFormFields(user),
      footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
               <button type="button" class="ab-btn ab-btn--brand" id="uf-save">${icon('check')}<span>Save</span></button>`,
    });
    $('#uf-save', overlay.surface).addEventListener('click', async () => {
      const payload = {
        role: $('#uf-role', overlay.surface).value,
        status: $('#uf-status', overlay.surface).value,
      };
      const saved = await run(() => api.admin.updatePortalUser(id, payload), 'User updated.');
      if (saved) {
        overlay.close();
        onSaved();
      }
    });
  });
}

function openUserPasswordOverlay(id, username) {
  const overlay = openOverlay({
    title: `Reset password — ${username}`,
    body: `<div class="ab-stack-3">
      <div class="ab-field">
        <label for="uf-new-password">New password</label>
        <input class="ab-input" id="uf-new-password" type="password" required minlength="12" autocomplete="new-password" data-autofocus>
        <p class="ab-caption ab-muted">At least 12 characters.</p>
      </div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="uf-pw-save">${icon('check')}<span>Reset password</span></button>`,
  });
  $('#uf-pw-save', overlay.surface).addEventListener('click', async () => {
    const password = $('#uf-new-password', overlay.surface).value;
    if (password.length < 12) {
      toast('Password must be at least 12 characters.', 'danger');
      return;
    }
    const saved = await run(() => api.admin.setPortalUserPassword(id, password), `Password reset for ${username}.`);
    if (saved) overlay.close();
  });
}

/* ==========================================================================
   /admin/clients
   ========================================================================== */

export async function pageAdminClients(ctx) {
  ctx.view.innerHTML = `
    <div class="ab-stack-4">
      ${pageHead('Clients', { lead: 'Clients with a USD credit limit. Blank limit means unlimited; a booking over the limit is refused.' })}
      <div class="ab-card ab-card--pad">
        <div class="ab-btnrow">
          <button type="button" class="ab-btn ab-btn--brand" id="client-new">${icon('plus')}<span>New client</span></button>
        </div>
      </div>
      <div id="client-list">${skeletonLines(3)}</div>
      <div id="partner-key-list"></div>
    </div>`;

  const listEl = $('#client-list', ctx.view);
  let rows = [];
  // A key write can change a client's API key and the other way round.
  const keyList = mountPartnerKeyList($('#partner-key-list', ctx.view), {
    clients: () => rows, onChanged: () => reloadAll(), isStale: () => ctx.isStale(),
  });
  const reloadAll = () => Promise.all([load(), keyList.reload()]);

  async function load() {
    listEl.innerHTML = skeletonLines(3);
    try {
      const res = await api.admin.clients();
      if (ctx.isStale()) return;
      rows = res.clients || [];
      render(rows);
    } catch (err) {
      listEl.innerHTML = errorState(err, { retryLabel: 'Load clients again' });
      const retry = $('[data-retry]', listEl);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render(clients) {
    if (!clients.length) {
      listEl.innerHTML = emptyState({
        icon: 'credit-card',
        title: 'No clients yet',
        body: 'Add one above. A blank credit limit means unlimited.',
      });
      return;
    }
    listEl.innerHTML = `
      ${sectionHead('Clients', `${fmtNumber(clients.length)} total`)}
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr>
            <th>Client</th><th>API key</th><th>Country</th><th class="ab-num">Limit</th><th class="ab-num">Used</th><th class="ab-num">Available</th><th>Suppliers</th><th>Status</th><th></th>
          </tr></thead>
          <tbody>
            ${clients
              .map((c) => `<tr data-client="${esc(c.id)}" data-name="${esc(c.name)}">
                  <td class="ab-td-strong" data-label="Client">${esc(c.name)}${retailLinkCellHTML(c)}</td>
                  <td data-label="API key">${c.api_key ? esc(c.api_key) : '<span class="ab-muted">Not linked</span>'}</td>
                  <td data-label="Country" data-country>${c.country_code
                    ? `<span title="${esc(countryName(c.country_code))}">${esc(c.country_code)}</span>`
                    : '<span class="ab-muted">Not set</span>'}</td>
                  <td class="ab-num" data-label="Limit">${c.unlimited ? '<span class="ab-muted">Unlimited</span>' : fmtMoney(c.credit_limit_usd, 'USD')}</td>
                  <td class="ab-num" data-label="Used">${fmtMoney(c.credit_used_usd, 'USD')}</td>
                  <td class="ab-num" data-label="Available">${c.unlimited ? '—' : fmtMoney(c.credit_available_usd, 'USD')}${singleLimitCellHTML(c)}</td>
                  <td data-label="Suppliers">${c.api_key
                    ? '<span data-access class="ab-muted">…</span>'
                    : '<span class="ab-muted">No API key</span>'}</td>
                  <td data-label="Status"><span class="ab-status ab-status--${c.status === 'active' ? 'success' : 'neutral'}">${esc(c.status)}</span></td>
                  <td>
                    <div class="ab-btnrow" style="justify-content:flex-end">
                      ${c.api_key ? `<button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-suppliers>${icon('shield')}<span>Supplier access</span></button>` : ''}
                      <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pay>${icon('plus')}<span>Record payment</span></button>
                      <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-edit>${icon('pencil')}<span>Edit</span></button>
                    </div>
                  </td>
                </tr>`)
              .join('')}
          </tbody>
        </table>
      </div>`;
    clients.filter((c) => c.api_key).forEach((c) => loadAccess(c.id));
  }

  /** Fill one row's Suppliers cell from its stored rule (the editor's own read). */
  async function loadAccess(id) {
    const find = () => $(`[data-client="${CSS.escape(String(id))}"] [data-access]`, listEl);
    if (!find()) return;
    let text;
    try {
      text = supplierAccessSummary(await api.admin.supplierAccess.getClient(id));
    } catch {
      text = 'Unavailable';
    }
    const el = find();
    if (el) { el.textContent = text; el.classList.remove('ab-muted'); }
  }

  listEl.addEventListener('click', (e) => {
    const row = e.target.closest('[data-client]');
    if (!row) return;
    const id = row.dataset.client;
    const name = row.dataset.name || 'client';
    if (e.target.closest('[data-suppliers]')) openSupplierAccess({ kind: 'client', id, name, onSaved: () => loadAccess(id) });
    else if (e.target.closest('[data-edit]')) openClientEditOverlay(id, name, reloadAll);
    else if (e.target.closest('[data-pay]')) openClientPaymentOverlay(id, name, load);
  });

  $('#client-new', ctx.view).addEventListener('click', () => openClientCreateOverlay(reloadAll));

  await reloadAll();
}

function clientFormFields(client, keys) {
  const limit = client && client.credit_limit_usd !== null && client.credit_limit_usd !== undefined
    ? client.credit_limit_usd
    : '';
  const country = (client && client.country_code) || '';
  return `
    <div class="ab-stack-3">
      <div class="ab-field">
        <label for="cf-name">Name</label>
        <input class="ab-input" id="cf-name" required maxlength="200" autocomplete="off" value="${esc(client ? client.name : '')}">
      </div>
      <div class="ab-field">
        <label for="cf-country">Country</label>
        <select class="ab-input" id="cf-country"${client ? '' : ' required'}>
          ${country ? '' : `<option value="" selected>${client ? 'Not set' : 'Select a country'}</option>`}
          ${countryOptions(country)}
        </select>
        <p class="ab-caption ab-muted">The point of sale sent to Expedia on this client's searches; it can change prices.${country ? ' It can be changed, not cleared.' : ''}</p>
      </div>
      <div class="ab-field">
        <label for="cf-api-key">Live API key</label>
        <select class="ab-input" id="cf-api-key">${apiKeyOptions(keys, client ? client.api_key || '' : '')}</select>
        <p class="ab-caption ab-muted">The key whose live bookings are charged to this client. ${client
          ? 'To make a new one, use API keys below.'
          : 'To make a new one, add the client first and edit it.'}</p>
      </div>
      <div class="ab-field">
        <label for="cf-limit">Credit limit (USD)</label>
        <input class="ab-input" id="cf-limit" type="number" step="0.01" min="0" value="${esc(limit)}" placeholder="Blank = unlimited">
      </div>
      ${client ? `<div class="ab-field">
        <label for="cf-status">Status</label>
        <select class="ab-input" id="cf-status">
          <option value="active"${client.status === 'active' ? ' selected' : ''}>Active</option>
          <option value="suspended"${client.status === 'suspended' ? ' selected' : ''}>Suspended</option>
        </select>
      </div>` : ''}
      <div class="ab-field">
        <label for="cf-notes">Notes</label>
        <textarea class="ab-input" id="cf-notes" rows="2">${esc(client ? client.notes : '')}</textarea>
      </div>
    </div>`;
}

function readClientForm(surface) {
  const limitRaw = $('#cf-limit', surface).value.trim();
  const payload = {
    name: $('#cf-name', surface).value.trim(),
    api_key: $('#cf-api-key', surface).value.trim(),
    credit_limit_usd: limitRaw === '' ? null : Number(limitRaw),
    notes: $('#cf-notes', surface).value.trim(),
  };
  // Sent only when chosen: "" is refused (a country cannot be cleared), and
  // an absent field leaves a stored one unchanged (contract §4.10).
  const country = $('#cf-country', surface).value;
  if (country) payload.country_code = country;
  return payload;
}

/** Flag the country select (a refusal on `country_code`), or clear it. */
function markCountry(surface, invalid) {
  const sel = $('#cf-country', surface);
  if (!sel) return;
  sel.classList.toggle('is-invalid', invalid);
  if (invalid) {
    sel.setAttribute('aria-invalid', 'true');
    sel.focus();
  } else sel.removeAttribute('aria-invalid');
}

/** Like run(), and a refusal on `country_code` also flags the country select. */
async function saveClient(surface, fn, okMessage) {
  markCountry(surface, false);
  try {
    const result = await fn();
    toast(okMessage);
    return result;
  } catch (err) {
    if (err && err.field === 'country_code') markCountry(surface, true);
    toast((err && err.message) || 'The request failed.', 'danger');
    return null;
  }
}

/** The partner keys, for a client dialog; none when they cannot be read. */
const readPartnerKeys = () => api.admin.partnerKeys.list().then((res) => res.partner_keys || []).catch(() => []);

async function openClientCreateOverlay(onSaved) {
  const keys = await readPartnerKeys();
  const overlay = openOverlay({
    title: 'New client',
    body: clientFormFields(null, keys),
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="cf-save">${icon('plus')}<span>Add client</span></button>`,
  });
  $('#cf-save', overlay.surface).addEventListener('click', async () => {
    const payload = readClientForm(overlay.surface);
    markCountry(overlay.surface, false);
    if (!payload.name) {
      toast('Name is required.', 'danger');
      return;
    }
    if (!payload.country_code) {
      markCountry(overlay.surface, true);
      toast('Country is required.', 'danger');
      return;
    }
    const created = await saveClient(overlay.surface, () => api.admin.createClient(payload), `Client “${payload.name}” added.`);
    if (created) {
      overlay.close();
      onSaved();
    }
  });
}

function openClientEditOverlay(id, name, onSaved) {
  run(() => Promise.all([api.admin.client(id), readPartnerKeys()])).then((found) => {
    if (!found) return;
    let client = found[0];
    const keys = found[1];
    // The Retail account section acts at once (its own writes); Save only
    // sends the form above it. It keeps `client` current, so the status
    // confirm below names the link as it stands when Save is pressed.
    let linkChanged = false;
    const overlay = openOverlay({
      title: `Edit ${name}`,
      body: `${clientFormFields(client, keys)}
        <section class="ab-rd-section" style="margin-top:var(--space-5)">
          ${sectionHead('API keys', '<span class="ab-caption ab-muted">Applies at once, not with Save</span>', 'ab-sec--band')}
          <div class="ab-rd-body" id="cf-keys"></div>
        </section>
        <section class="ab-rd-section" style="margin-top:var(--space-5)">
          ${sectionHead('Retail account', '<span class="ab-caption ab-muted">Applies at once, not with Save</span>', 'ab-sec--band')}
          <div class="ab-rd-body" id="cf-retail-link"></div>
        </section>`,
      footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
               <button type="button" class="ab-btn ab-btn--brand" id="cf-save">${icon('check')}<span>Save</span></button>`,
      // A link write refreshes the table even when the dialog is then cancelled.
      onClose: () => { if (linkChanged) onSaved(); },
    });
    mountClientKeys($('#cf-keys', overlay.surface), client, keys, { close: () => overlay.close(), onChanged: onSaved });
    mountRetailLinkSection($('#cf-retail-link', overlay.surface), client, {
      onChanged: (fresh) => {
        linkChanged = true;
        if (fresh) client = fresh;
        else api.admin.client(id).then((c) => { client = c; }).catch(() => {});
      },
    });
    const save = async (payload) => {
      const saved = await saveClient(overlay.surface, () => api.admin.updateClient(id, payload), 'Client updated.');
      if (saved) {
        linkChanged = false; // onSaved below refreshes the table once
        overlay.close();
        onSaved();
      }
    };
    $('#cf-save', overlay.surface).addEventListener('click', () => {
      const payload = readClientForm(overlay.surface);
      payload.status = $('#cf-status', overlay.surface).value;
      // A linked client's status change reaches its retail agency (contract
      // §4.10 "Suspension cascade"): say so before it happens.
      const note = clientStatusLinkNote(client, payload.status);
      if (!note) {
        save(payload);
        return;
      }
      const suspend = payload.status === 'suspended';
      openConfirm({
        title: suspend ? `Suspend ${client.name}?` : `Reactivate ${client.name}?`,
        body: note,
        confirmLabel: suspend ? 'Suspend and save' : 'Reactivate and save',
        confirmIcon: suspend ? 'lock' : 'play',
        onConfirm: () => save(payload),
      });
    });
  });
}

function openClientPaymentOverlay(id, name, onSaved) {
  const overlay = openOverlay({
    title: `Record payment — ${name}`,
    body: `<div class="ab-stack-3">
      <div class="ab-field">
        <label for="pay-amount">Amount (USD)</label>
        <input class="ab-input" id="pay-amount" type="number" step="0.01" min="0.01" data-autofocus>
      </div>
      <div class="ab-field">
        <label for="pay-reference">Reference</label>
        <input class="ab-input" id="pay-reference" maxlength="200" autocomplete="off">
      </div>
      <div class="ab-field">
        <label for="pay-channel">Channel</label>
        <select class="ab-input" id="pay-channel">
          <option value="">—</option>
          <option value="api">API</option>
          <option value="website">Website</option>
        </select>
        <p class="ab-caption ab-muted">Optional: what the payment was for. Every payment tops up the same credit.</p>
      </div>
      <div class="ab-field">
        <label for="pay-note">Note</label>
        <textarea class="ab-input" id="pay-note" rows="2"></textarea>
      </div>
    </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="pay-save">${icon('plus')}<span>Record payment</span></button>`,
  });
  $('#pay-save', overlay.surface).addEventListener('click', async () => {
    const amount = Number($('#pay-amount', overlay.surface).value.trim());
    if (!(amount > 0)) {
      toast('amount_usd must be greater than zero.', 'danger');
      return;
    }
    const payload = {
      amount_usd: amount,
      reference: $('#pay-reference', overlay.surface).value.trim(),
      note: $('#pay-note', overlay.surface).value.trim(),
    };
    // Sent only when stated, so a payment without a channel is the same body as before.
    const channel = $('#pay-channel', overlay.surface).value;
    if (channel) payload.channel = channel;
    const saved = await run(() => api.admin.recordClientPayment(id, payload), 'Payment recorded.');
    if (saved) {
      overlay.close();
      onSaved();
    }
  });
}
