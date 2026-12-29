/* ============================================================================
   partner-keys.js: the API keys partners sign with
   ----------------------------------------------------------------------------
   Contract §4.10 "Partner keys". Operator only (the server decides; nothing
   here branches on the role). Imported by pages-accounts.js alone:

     mountPartnerKeyList   the list of every key under the clients table
     mountClientKeys       the "API keys" section of the client edit dialog
     apiKeyOptions         the client form's choice of a live key

   A secret is in one answer only, the create's or the rotate's. It is shown
   once by showSecret(), is never kept in a variable that outlives that dialog
   and cannot be read again.

   A key's in_force is false while the server does not yet treat it as it is
   stored (it has not read the key, or its client's supplier limits, yet). The list,
   the key's dialog, the new secret's dialog and the message after a write say so.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtNumber, fmtDateTime, skeletonLines, sectionHead, alertStrip,
  emptyState, errorState, openOverlay, openConfirm, toast,
} from './core.js';

const EVENT_TEXT = {
  imported: 'Moved here from the API_CLIENTS setting',
  created: 'Created',
  rotated: 'Secret changed',
  disabled: 'Disabled',
  enabled: 'Enabled',
  updated: 'Name, modules or client edited',
};

const modeName = (mode) => (mode === 'live' ? 'Live' : 'Test');
const isActive = (k) => k.status === 'active';

const NOT_IN_FORCE = 'This server does not apply it yet: it has not been able to read the key, or its client’s supplier limits, since the change. It tries again every 30 seconds; open this page again to see whether it works.';

const waits = (k) => k.in_force === false;

const notInForceHTML = (k) => (waits(k) ? alertStrip(NOT_IN_FORCE, 'warning', 'Saved, but not in force yet') : '');

/** Say that a write was saved, and that the server does not apply it yet if so. */
const saved = (k, message) => (waits(k) ? toast(`${message} ${NOT_IN_FORCE}`, 'warning') : toast(message));

function statusHTML(k) {
  return (isActive(k)
    ? '<span class="ab-status ab-status--success">Active</span>'
    : '<span class="ab-status ab-status--neutral">Disabled</span>')
    + (waits(k) ? ' <span class="ab-status ab-status--warning">Not in force yet</span>' : '');
}

/** What is said about a key's secret: never the secret. */
function secretText(k) {
  if (k.previous_secret_until) return `Old secret works until ${fmtDateTime(k.previous_secret_until)}`;
  return k.secret_rotated_at ? `Changed ${fmtDateTime(k.secret_rotated_at)}` : 'Never changed';
}

const modulesText = (k) => ((k.modules || []).length ? k.modules.join(', ') : 'Every module');

const failed = (err) => toast((err && err.message) || 'The request failed.', 'danger');

/** The options of the client form's API key select: the client's own key and
    every live key no client has. A value that is no partner key stays listed, so
    saving the form does not change it. */
export function apiKeyOptions(keys, current) {
  const free = (keys || []).filter((k) => k.mode === 'live' && (!k.client_id || k.api_key === current));
  const option = (value, label) => `<option value="${esc(value)}"${value === current ? ' selected' : ''}>${esc(label)}</option>`;
  return [
    option('', 'No live key'),
    ...(current && !free.some((k) => k.api_key === current) ? [option(current, current)] : []),
    ...free.map((k) => option(k.api_key, `${k.name} · ${k.api_key}${isActive(k) ? '' : ' · disabled'}`)),
  ].join('');
}

/* --------------------------------------------------------------------------
   The secret, once
   -------------------------------------------------------------------------- */

function secretLine(id, label, value) {
  return `<div class="ab-field">
      <span class="ab-label">${esc(label)}</span>
      <div class="ab-btnrow">
        <code class="ab-pk-value" id="${esc(id)}">${esc(value)}</code>
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-copy-target="${esc(id)}">${icon('copy', 'ab-i--sm')}<span>Copy</span></button>
      </div>
    </div>`;
}

/** Show a new secret. The dialog closes only once the operator says it is kept. */
function showSecret({ partner_key: key, api_secret: secret }, onDone) {
  const overlay = openOverlay({
    title: `${modeName(key.mode)} key of ${key.client_name || key.name}`,
    dismissable: false,
    body: `<div class="ab-stack-3" data-pk-secret>
        ${notInForceHTML(key)}
        ${alertStrip('Copy it now and give it to the partner over a safe channel. It is not shown again; if it is lost, change the secret.', 'warning', 'The secret is shown once')}
        ${secretLine('pk-new-key', 'API key (client_id)', key.api_key)}
        ${secretLine('pk-new-secret', 'Secret (client_secret)', secret)}
        ${key.previous_secret_until ? `<p class="ab-body-sm">The old secret works until ${esc(fmtDateTime(key.previous_secret_until))}.</p>` : ''}
        <label class="ab-check"><input type="checkbox" id="pk-kept"><span class="ab-check-label">I have copied the secret</span></label>
      </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--brand" id="pk-done" disabled>${icon('check')}<span>Done</span></button>`,
    onClose: () => { if (onDone) onDone(); },
    onMount: (h) => { const x = $('.ab-dialog-head [data-close]', h.surface); if (x) x.remove(); },
  });
  const done = $('#pk-done', overlay.surface);
  $('#pk-kept', overlay.surface).addEventListener('change', (e) => { done.disabled = !e.target.checked; });
  done.addEventListener('click', () => overlay.close('done'));
}

/* --------------------------------------------------------------------------
   Create, rotate, disable
   -------------------------------------------------------------------------- */

function confirmCreate(client, mode, onChanged) {
  openConfirm({
    title: `Create a ${mode} key for ${client.name}?`,
    body: mode === 'live'
      ? 'The key works at once and its bookings are real, charged to this client. The secret is shown once, on the next screen.'
      : 'The key works at once. Its searches are real and its bookings reach no supplier. The secret is shown once, on the next screen.',
    confirmLabel: `Create ${mode} key`,
    confirmIcon: 'key',
    onConfirm: async () => {
      try {
        showSecret(await api.admin.partnerKeys.create({ client_id: client.id, mode }), onChanged);
      } catch (err) {
        failed(err);
        onChanged(); // a refused create is usually a key made meanwhile
      }
    },
  });
}

function openRotate(k, onChanged) {
  const pending = !!k.previous_secret_until;
  const choice = (value, label, help, disabled) => `<label class="ab-check">
      <input type="radio" name="pk-ends" value="${esc(value)}"${disabled ? ' disabled' : ''}>
      <span class="ab-check-label">${esc(label)}<span class="ab-caption ab-muted" style="display:block">${esc(help)}</span></span>
    </label>`;
  const overlay = openOverlay({
    title: `Change the secret of ${k.name}`,
    body: `<div class="ab-stack-3">
        <p class="ab-body-sm">A new secret is made and shown once. The API key <code>${esc(k.api_key)}</code> stays the same. When should the old secret stop working?</p>
        ${choice('after_24_hours', 'After 24 hours', pending
          ? `Not possible now: the secret before this one still works until ${fmtDateTime(k.previous_secret_until)}.`
          : 'Both secrets work until then, so the partner can switch without an interruption.', pending)}
        ${choice('now', 'Now', 'Every call signed with an older secret is refused from this moment, and so are tokens issued under it. Choose this if the secret has leaked.')}
      </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--danger" id="pk-rotate" disabled>${icon('refresh')}<span>Change secret</span></button>`,
  });
  const go = $('#pk-rotate', overlay.surface);
  overlay.surface.addEventListener('change', () => { go.disabled = !$('input[name="pk-ends"]:checked', overlay.surface); });
  go.addEventListener('click', async () => {
    go.disabled = true;
    try {
      const res = await api.admin.partnerKeys.rotate(k.api_key, $('input[name="pk-ends"]:checked', overlay.surface).value);
      overlay.close();
      showSecret(res, onChanged);
    } catch (err) {
      go.disabled = false;
      failed(err);
    }
  });
}

function confirmActive(k, active, onChanged) {
  const act = async () => {
    try {
      saved(await api.admin.partnerKeys.setActive(k.api_key, active), `${k.name} is ${active ? 'enabled' : 'disabled'}.`);
    } catch (err) {
      failed(err);
    }
    onChanged();
  };
  if (active) { act(); return; }
  openConfirm({
    title: `Disable ${k.name}?`,
    body: `Every call with ${k.api_key} is refused from this moment, reads and cancellations of existing bookings included. Bookings stay as they are. The key can be enabled again with the same secret.`,
    confirmLabel: 'Disable key',
    confirmIcon: 'lock',
    onConfirm: act,
  });
}

/* --------------------------------------------------------------------------
   One key: edit, actions, history
   -------------------------------------------------------------------------- */

function eventsHTML(events) {
  if (!events.length) return '<p class="ab-caption ab-muted">No history yet.</p>';
  return `<div class="ab-tablewrap"><table class="ab-table">
      <thead><tr><th>When</th><th>Who</th><th>What</th></tr></thead>
      <tbody>${events.map((ev) => `<tr>
        <td class="ab-caption" data-label="When">${esc(fmtDateTime(ev.created_at))}</td>
        <td data-label="Who">${esc(ev.actor)}</td>
        <td data-label="What">${esc(EVENT_TEXT[ev.action] || ev.action)}</td>
      </tr>`).join('')}</tbody></table></div>`;
}

function clientFieldHTML(k, keys, clients) {
  if (k.mode === 'live') {
    return `<p class="ab-caption ab-muted">${k.client_id
      ? `Client: ${esc(k.client_name)}. To move the key, edit the client.`
      : 'No client has this key, so its live bookings are refused. Give it to one in the client’s edit dialog.'}</p>`;
  }
  const taken = new Set(keys.filter((o) => o.mode === 'test' && o.api_key !== k.api_key).map((o) => o.client_id));
  const options = clients.filter((c) => !taken.has(c.id))
    .map((c) => `<option value="${esc(c.id)}"${c.id === k.client_id ? ' selected' : ''}>${esc(c.name)}</option>`);
  return `<div class="ab-field">
      <label for="pk-client">Client</label>
      <select class="ab-input" id="pk-client"><option value="">No client</option>${options.join('')}</select>
      <p class="ab-caption ab-muted">Shown beside that client’s live key. A client has at most one test key.</p>
    </div>`;
}

function openKey(k, { keys, clients, modules }, onChanged) {
  const chosen = new Set(k.modules || []);
  const overlay = openOverlay({
    title: k.name,
    body: `<div class="ab-stack-3">
        ${notInForceHTML(k)}
        <div class="ab-kv">
          <div class="ab-kv-row"><span class="ab-kv-k">API key</span><span class="ab-kv-v" data-pk-key>${esc(k.api_key)}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Mode</span><span class="ab-kv-v">${esc(modeName(k.mode))} ${statusHTML(k)}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Secret</span><span class="ab-kv-v">${esc(secretText(k))}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Created</span><span class="ab-kv-v">${esc(fmtDateTime(k.created_at))} · ${esc(k.created_by || 'Unknown')}</span></div>
        </div>
        ${k.public_sandbox ? alertStrip('This key and its secret are printed in the documentation. It cannot be disabled and its secret cannot be changed.', 'info', 'Public sandbox key') : `<div class="ab-btnrow">
          <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pk-rotate${isActive(k) ? '' : ' disabled'}>${icon('refresh')}<span>Change secret</span></button>
          ${isActive(k)
            ? `<button type="button" class="ab-btn ab-btn--sm ab-btn--danger" data-pk-disable>${icon('lock')}<span>Disable</span></button>`
            : `<button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pk-enable>${icon('play')}<span>Enable</span></button>`}
        </div>`}
        <div class="ab-field">
          <label for="pk-name">Name</label>
          <input class="ab-input" id="pk-name" maxlength="200" autocomplete="off" value="${esc(k.name)}">
        </div>
        ${clientFieldHTML(k, keys, clients)}
        <fieldset class="ab-field">
          <legend class="ab-label">Modules</legend>
          <p class="ab-caption ab-muted">What the key may call. None ticked means every module.</p>
          ${modules.map((m) => `<label class="ab-check"><input type="checkbox" name="pk-module" value="${esc(m)}"${chosen.has(m) ? ' checked' : ''}><span class="ab-check-label">${esc(m)}</span></label>`).join('')}
        </fieldset>
        <details class="ab-disclosure" data-pk-history>
          <summary>${icon('clock')}<span>History</span>${icon('chevron-down', 'ab-chevron')}</summary>
          <div class="ab-disclosure-body" data-pk-events>${skeletonLines(2)}</div>
        </details>
      </div>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="pk-save">${icon('check')}<span>Save</span></button>`,
  });
  const { surface } = overlay;
  surface.addEventListener('click', (e) => {
    const act = (fn) => { overlay.close(); fn(); };
    if (e.target.closest('[data-pk-rotate]')) act(() => openRotate(k, onChanged));
    else if (e.target.closest('[data-pk-disable]')) act(() => confirmActive(k, false, onChanged));
    else if (e.target.closest('[data-pk-enable]')) act(() => confirmActive(k, true, onChanged));
  });
  $('[data-pk-history]', surface).addEventListener('toggle', async (e) => {
    if (!e.target.open) return;
    const slot = $('[data-pk-events]', surface);
    try {
      slot.innerHTML = eventsHTML((await api.admin.partnerKeys.events(k.api_key)).events || []);
    } catch (err) {
      slot.innerHTML = alertStrip((err && err.message) || 'The request failed.', 'danger', 'The history could not be loaded');
    }
  });
  $('#pk-save', surface).addEventListener('click', async () => {
    const client = $('#pk-client', surface);
    const payload = {
      name: $('#pk-name', surface).value.trim(),
      modules: $$('input[name="pk-module"]:checked', surface).map((el) => el.value),
    };
    if (client && client.value) payload.client_id = Number(client.value);
    try {
      saved(await api.admin.partnerKeys.update(k.api_key, payload), 'Partner key updated.');
    } catch (err) {
      failed(err);
      return;
    }
    overlay.close();
    onChanged();
  });
}

/* --------------------------------------------------------------------------
   The list under the clients table
   -------------------------------------------------------------------------- */

function rowHTML(k) {
  return `<tr data-pk="${esc(k.api_key)}">
      <td class="ab-td-strong" data-label="Name">${esc(k.name)}</td>
      <td data-label="API key">${esc(k.api_key)}</td>
      <td data-label="Mode"><span class="ab-badge ab-badge--outline">${esc(modeName(k.mode))}</span></td>
      <td data-label="Client">${k.client_id ? esc(k.client_name) : '<span class="ab-muted">None</span>'}</td>
      <td data-label="Modules">${esc(modulesText(k))}</td>
      <td class="ab-caption" data-label="Secret">${esc(secretText(k))}</td>
      <td data-label="Status">${statusHTML(k)}</td>
      <td><div class="ab-btnrow" style="justify-content:flex-end">
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pk-open>${icon('key')}<span>Manage</span></button>
      </div></td>
    </tr>`;
}

/**
 * Render every partner key into `el` and return its reload(). clients() is the
 * clients table's rows; onChanged runs after a write, so the caller can reload
 * that table too.
 */
export function mountPartnerKeyList(el, { clients, onChanged, isStale }) {
  let answer = { partner_keys: [], modules: [] };

  async function reload() {
    el.innerHTML = skeletonLines(3);
    try {
      const res = await api.admin.partnerKeys.list();
      if (isStale()) return;
      answer = { partner_keys: res.partner_keys || [], modules: res.modules || [] };
    } catch (err) {
      if (isStale()) return;
      el.innerHTML = errorState(err, { retryLabel: 'Load partner keys again' });
      const retry = $('[data-retry]', el);
      if (retry) retry.addEventListener('click', reload);
      return;
    }
    const keys = answer.partner_keys;
    el.innerHTML = !keys.length
      ? emptyState({
        icon: 'key',
        title: 'No partner keys',
        body: 'The Partner API answers 503 until there is one. Create a key in a client’s edit dialog, or import the ones of the API_CLIENTS setting.',
      })
      : `${sectionHead('Partner keys', `${fmtNumber(keys.length)} total`)}
        <div class="ab-tablewrap"><table class="ab-table">
          <thead><tr><th>Name</th><th>API key</th><th>Mode</th><th>Client</th><th>Modules</th><th>Secret</th><th>Status</th><th></th></tr></thead>
          <tbody>${keys.map(rowHTML).join('')}</tbody>
        </table></div>`;
  }

  el.addEventListener('click', (e) => {
    const row = e.target.closest('[data-pk]');
    if (!row || !e.target.closest('[data-pk-open]')) return;
    const k = answer.partner_keys.find((o) => o.api_key === row.dataset.pk);
    if (k) openKey(k, { keys: answer.partner_keys, clients: clients(), modules: answer.modules }, onChanged);
  });

  return { reload };
}

/* --------------------------------------------------------------------------
   The client edit dialog's "API keys" section
   -------------------------------------------------------------------------- */

function clientKeyHTML(mode, k) {
  return `<div class="ab-kv-row" data-pk-mode="${esc(mode)}">
      <span class="ab-kv-k">${esc(modeName(mode))}</span>
      <span class="ab-kv-v">${k
        ? `${esc(k.api_key)} ${statusHTML(k)}<span class="ab-caption ab-muted" style="display:block">${esc(secretText(k))}</span>`
        : `<button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pk-create="${esc(mode)}">${icon('plus')}<span>Create ${esc(mode)} key</span></button>`}</span>
    </div>`;
}

/**
 * Show the live and the test key of `client` in `el`, with a button to create
 * the missing one. The other actions are in the list. close() closes the edit
 * dialog before a create: its form still holds the key as it was.
 */
export function mountClientKeys(el, client, keys, { close, onChanged }) {
  const own = (mode) => keys.find((k) => k.mode === mode && k.client_id === client.id);
  el.innerHTML = `<div class="ab-stack-3">
      <div class="ab-kv">${clientKeyHTML('live', own('live'))}${clientKeyHTML('test', own('test'))}</div>
      <p class="ab-caption ab-muted">Change a secret or disable a key under Partner keys, below the clients.</p>
    </div>`;
  el.addEventListener('click', (e) => {
    const btn = e.target.closest('[data-pk-create]');
    if (!btn) return;
    close();
    confirmCreate(client, btn.dataset.pkCreate, onChanged);
  });
}
