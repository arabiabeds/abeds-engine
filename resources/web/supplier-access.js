/* ============================================================================
   supplier-access.js — the supplier access rule editor (operator only)
   ----------------------------------------------------------------------------
   One dialog shared by /admin/clients and /admin/retail: "All suppliers" or
   "Only selected suppliers", the effective set for an agency and the change
   history. Imported statically by the two lazy admin modules, never by app.js.

   Supplier accounts (migration 0093): for every supplier that has accounts
   and that the draft serves, an account select. The choice is mandatory (the
   server refuses a save without one, 422); an agency may inherit its nearest
   ancestor's. In "Only selected" mode such a supplier's row carries an
   "account required" marker and its select sits directly under the row.
   With no such supplier the dialog renders exactly as before.
   ========================================================================== */

import {
  $, api, esc, icon, fmtDateTime, skeletonLines, errorState, alertStrip, openOverlay, toast,
} from './core.js';

const KINDS = {
  client: { get: 'getClient', set: 'setClient', history: 'clientHistory', noun: 'client' },
  agency: { get: 'getAgency', set: 'setAgency', history: 'agencyHistory', noun: 'agency' },
};

const nameMap = (rule) => {
  const names = {};
  ((rule && rule.available_suppliers) || []).forEach((s) => { names[s.code] = s.name || s.code; });
  return names;
};

/** A rule as words: null = all suppliers, [] = nothing. */
function ruleText(codes, names) {
  if (codes === null || codes === undefined) return 'All suppliers';
  if (!codes.length) return 'Nothing';
  return codes.map((c) => names[c] || c).join(', ');
}

/** A stored rule (the GET answer) as the short text a list column shows. */
export function supplierAccessSummary(rule) {
  if (!rule || !rule.restricted) return 'All suppliers';
  const codes = rule.supplier_codes || [];
  return codes.length ? ruleText(codes, nameMap(rule)) : 'None';
}

/** An account as an option label: "Name (code)", a disabled one marked. */
function accountLabel(o) {
  return `${o.name || o.code} (${o.code})${o.enabled === false ? ' (disabled)' : ''}`;
}

/** The account select of one supplier (an item of the GET's supplier_accounts). */
function accountRowHTML(item, selected) {
  const code = item.supplier_code;
  const inh = item.inherited;
  const first = inh
    ? `<option value="">${esc(`Inherited: ${inh.account_name || inh.account_code} (from ${inh.from_agency_name || `agency ${inh.from_agency_id}`})`)}</option>`
    : `<option value=""${selected == null ? ' selected' : ''} disabled>Choose an account</option>`;
  const opts = (item.options || []).map((o) => `<option value="${esc(o.id)}"${String(o.id) === String(selected) ? ' selected' : ''}>${esc(accountLabel(o))}</option>`).join('');
  return `<div class="ab-field" data-account-row="${esc(code)}">
      <label for="sa-acc-${esc(code)}">${esc(item.supplier_name || code)}${String(item.supplier_name || '').toLowerCase() === String(code).toLowerCase() ? '' : ` <span class="ab-caption ab-muted ab-mono">${esc(code)}</span>`}</label>
      <select class="ab-select" id="sa-acc-${esc(code)}" data-account-for="${esc(code)}">${first}${opts}</select>
      <p class="ab-caption ab-muted" data-account-note></p>
    </div>`;
}

function historyHTML(res, names) {
  const events = (res && res.events) || [];
  if (!events.length) return '<p class="ab-caption ab-muted">No changes yet.</p>';
  return `<div class="ab-tablewrap"><table class="ab-table">
      <thead><tr><th>Who</th><th>When</th><th>Change</th></tr></thead>
      <tbody>${events.map((ev) => `<tr>
        <td data-label="Who">${esc(ev.actor || 'Unknown')}</td>
        <td class="ab-caption" data-label="When">${esc(fmtDateTime(ev.created_at))}</td>
        <td data-label="Change">${esc(ruleText(ev.before, names))} ${icon('arrow-right', 'ab-i--sm')} ${esc(ruleText(ev.after, names))}</td>
      </tr>`).join('')}</tbody></table></div>
    ${res.total > events.length ? `<p class="ab-caption ab-muted">Showing the latest ${esc(events.length)} of ${esc(res.total)} changes.</p>` : ''}`;
}

/**
 * Open the editor. kind: 'client' | 'agency'; id and name identify the subject.
 * onSaved runs after a successful save.
 */
export function openSupplierAccess({ kind, id, name, onSaved }) {
  const k = KINDS[kind];
  const container = document.createElement('div');
  container.innerHTML = skeletonLines(4);
  const overlay = openOverlay({
    title: `Supplier access: ${name}`,
    body: container,
    wide: true,
    footer: `<button type="button" class="ab-btn ab-btn--ghost" data-close>Close</button>
             <button type="button" class="ab-btn ab-btn--brand" id="sa-save" disabled>Save access</button>`,
  });
  const saveBtn = $('#sa-save', overlay.surface);

  let state = null; // the last server answer
  let restricted = false; // the draft
  let picked = new Set();
  let rows = [];
  let names = {};
  let accounts = []; // supplier_accounts of the last answer
  let accDraft = {}; // supplier code -> account id (number) or null
  let flagged = new Set(); // codes the last refusal named

  const storedAccount = (item) => (item.selected_account_id == null ? null : item.selected_account_id);

  const sameSet = (a, b) => a.size === b.size && [...a].every((c) => b.has(c));
  const changedAccounts = () => accounts.filter((a) => accDraft[a.supplier_code] !== storedAccount(a));
  const dirty = () => state && (restricted !== !!state.restricted
    || (restricted && !sameSet(picked, new Set(state.supplier_codes || [])))
    || changedAccounts().length > 0);

  // A parent agency that does not serve the supplier makes the choice moot.
  // Known only when the answer tells it apart: the effective set without the
  // code, while the agency's own rule has none or includes the code.
  const ancestorsExclude = (code) => {
    if (kind !== 'agency') return false;
    const eff = state.effective;
    if (!eff || !eff.restricted || (eff.supplier_codes || []).includes(code)) return false;
    return !state.restricted || (state.supplier_codes || []).includes(code);
  };
  const served = (code) => (!restricted || picked.has(code)) && !ancestorsExclude(code);
  const chosen = (a) => accDraft[a.supplier_code] != null || !!a.inherited;
  /** The suppliers the draft serves that have accounts but no choice yet. */
  const missingAccounts = () => accounts.filter((a) => served(a.supplier_code) && !chosen(a));
  const supplierLabel = (code) => {
    const a = accounts.find((x) => x.supplier_code === code);
    return (a && a.supplier_name) || names[code] || code;
  };

  /**
   * Show the account selects of the served suppliers and their notes. Each
   * supplier has ONE select node: under its checkbox row in "Only selected"
   * mode, in the #sa-accounts section otherwise (or when it has no row). The
   * node is moved, never copied, so its value is the draft's.
   */
  function refreshAccounts() {
    const box = $('#sa-accounts', container);
    if (!box) return;
    let shown = 0;
    accounts.forEach((a) => {
      const code = a.supplier_code;
      const row = container.querySelector(`[data-account-row="${CSS.escape(code)}"]`);
      if (!row) return;
      const check = restricted && container.querySelector(`#sa-list [data-code="${CSS.escape(code)}"]`);
      const anchor = check && check.closest('label');
      if (anchor) {
        if (anchor.nextElementSibling !== row) anchor.after(row);
        row.style.margin = '0 0 var(--space-3) var(--space-6)';
      } else if (row.parentElement !== box) {
        // Back into the section, in the answer's order.
        const later = accounts.slice(accounts.indexOf(a) + 1)
          .map((x) => box.querySelector(`:scope > [data-account-row="${CSS.escape(x.supplier_code)}"]`)).find(Boolean);
        box.insertBefore(row, later || null);
        row.style.margin = '';
      }
      const visible = served(code) || accDraft[code] != null || flagged.has(code);
      row.hidden = !visible;
      if (visible && row.parentElement === box) shown++;
      const sel = $('select', row);
      const note = $('[data-account-note]', row);
      const opt = (a.options || []).find((o) => String(o.id) === String(accDraft[code]));
      let text = '';
      if (!served(code)) text = `Not served to this ${k.noun} now; the account is kept for when it is.`;
      else if (!chosen(a)) text = `Required. Until one is saved, this ${k.noun} still books on the supplier's main login.`;
      else if (opt && opt.enabled === false) text = 'This account is disabled: bookings through it fail until it is enabled on the supplier screen.';
      else if (accDraft[code] == null && a.inherited) text = 'Inherited from a parent agency; pick an account to override it.';
      if (note) note.textContent = text;
      if (sel) sel.classList.toggle('is-invalid', flagged.has(code) && !chosen(a));
    });
    box.hidden = !shown;
  }

  function refresh() {
    const list = $('#sa-list', container);
    if (list) list.hidden = !restricted;
    const sum = $('#sa-summary', container);
    if (sum) {
      const who = `This ${k.noun} will be served`;
      if (!restricted) sum.innerHTML = `<p><b>${who}:</b> every supplier.</p>`;
      else if (!picked.size) {
        sum.innerHTML = alertStrip('Nothing: no supplier is selected, so nothing will be served until at least one is chosen.', 'warning');
      } else {
        const chosen = rows.filter((r) => picked.has(r.code)).map((r) => r.label);
        sum.innerHTML = `<p><b>${who}:</b> ${esc(chosen.join(', '))}.</p>`;
      }
    }
    refreshAccounts();
    saveBtn.disabled = !dirty();
  }

  container.addEventListener('change', (e) => {
    if (e.target.name === 'sa-mode') restricted = e.target.value === 'only';
    else if (e.target.dataset.accountFor) {
      accDraft[e.target.dataset.accountFor] = e.target.value === '' ? null : Number(e.target.value);
    } else if (e.target.dataset.code) {
      if (e.target.checked) picked.add(e.target.dataset.code);
      else picked.delete(e.target.dataset.code);
    }
    refresh();
  });
  container.addEventListener('click', (e) => {
    const all = e.target.closest('[data-pick]');
    if (!all) return;
    picked = all.dataset.pick === 'all' ? new Set(rows.map((r) => r.code)) : new Set();
    container.querySelectorAll('[data-code]').forEach((c) => { c.checked = picked.has(c.dataset.code); });
    refresh();
  });

  async function load() {
    container.innerHTML = skeletonLines(4);
    saveBtn.disabled = true;
    try {
      state = await api.admin.supplierAccess[k.get](id);
      render();
    } catch (err) {
      container.innerHTML = errorState(err, { retryLabel: 'Load the rule again' });
      const retry = $('[data-retry]', container);
      if (retry) retry.addEventListener('click', load);
    }
  }

  saveBtn.addEventListener('click', async () => {
    if (!state || !dirty()) return;
    const box = $('#sa-error', container);
    const missing = missingAccounts();
    if (missing.length) {
      flagged = new Set(missing.map((a) => a.supplier_code));
      refreshAccounts();
      if (box) box.innerHTML = accountRefusal(missing.map((a) => a.supplier_code));
      const sel = container.querySelector(`[data-account-for="${CSS.escape(missing[0].supplier_code)}"]`);
      if (sel) sel.focus();
      return;
    }
    const payload = restricted ? { restricted: true, supplier_codes: [...picked] } : { restricted: false };
    const changed = changedAccounts();
    if (changed.length) {
      payload.supplier_accounts = {};
      changed.forEach((a) => { payload.supplier_accounts[a.supplier_code] = accDraft[a.supplier_code]; });
    }
    saveBtn.disabled = true;
    try {
      state = await api.admin.supplierAccess[k.set](id, payload);
      toast('Supplier access saved.');
      if (onSaved) onSaved();
      render();
    } catch (err) {
      const codes = err && err.code === 'rule_violation' && err.details && err.details.supplier_codes;
      if (Array.isArray(codes) && codes.length) {
        flagged = new Set(codes);
        refreshAccounts();
        if (box) box.innerHTML = accountRefusal(codes);
      } else if (err && err.status === 409 && accounts.length) {
        if (box) box.innerHTML = alertStrip(`${err.message} Nothing was saved. Pick another account, or close and reopen this dialog to see the accounts that are still free.`, 'danger', 'Account taken');
      } else if (box) {
        box.innerHTML = alertStrip((err && err.message) || 'The request failed.', 'danger');
      }
      saveBtn.disabled = false;
    }
  });

  /** The refusal for suppliers that still need an account (ours or the server's 422). */
  function accountRefusal(codes) {
    const list = codes.map(supplierLabel).join(', ');
    return alertStrip(`Choose an account for: ${list}. A ${k.noun} served by a supplier that has accounts must use one of them; nothing was saved.`, 'danger', 'Account required');
  }

  function render() {
    const available = state.available_suppliers || [];
    names = nameMap(state);
    const known = new Set(available.map((s) => s.code));
    const stored = state.supplier_codes || [];
    // A code in the rule that is no longer listed stays checked, so saving keeps it.
    rows = [
      ...available.map((s) => ({ code: s.code, label: s.name || s.code, note: s.active === false ? 'inactive' : '' })),
      ...stored.filter((c) => !known.has(c)).map((c) => ({ code: c, label: c, note: 'unknown supplier' })),
    ];
    restricted = !!state.restricted;
    picked = new Set(stored);
    accounts = Array.isArray(state.supplier_accounts) ? state.supplier_accounts : [];
    accDraft = {};
    accounts.forEach((a) => { accDraft[a.supplier_code] = storedAccount(a); });
    const withAccounts = new Set(accounts.map((a) => a.supplier_code));
    flagged = new Set();
    const accountsSection = accounts.length ? `
        <section id="sa-accounts" class="ab-stack-2">
          <h3 class="ab-field-label">Supplier accounts</h3>
          <p class="ab-caption ab-muted">These suppliers have extra logins. A ${esc(k.noun)} they serve must book through one of them; an account serves one client or agency.</p>
          ${accounts.map((a) => accountRowHTML(a, accDraft[a.supplier_code])).join('')}
        </section>` : '';

    const eff = state.effective || { restricted: state.restricted, supplier_codes: stored };
    const effCodes = eff.restricted ? (eff.supplier_codes || []) : null;
    const own = state.restricted ? stored : null;
    const differs = JSON.stringify(effCodes && [...effCodes].sort()) !== JSON.stringify(own && [...own].sort());
    const effective = kind === 'agency' && differs
      ? alertStrip(`Effective for this agency today: ${ruleText(effCodes, names)}. A parent agency's rule narrows what a sub-agency can be served; an agency never exceeds its parents.`, 'warning')
      : '';

    container.innerHTML = `
      <div class="ab-stack-3">
        ${state.rules_loaded === false ? alertStrip('The access rules are not loaded on this server yet; a saved rule applies once they are.', 'warning') : ''}
        <fieldset class="ab-field" style="border:0;padding:0;margin:0">
          <legend class="ab-field-label">Which suppliers can this ${k.noun} search and book?</legend>
          <div>
            <label class="ab-check"><input type="radio" name="sa-mode" value="all" ${restricted ? '' : 'checked'}>
              <span class="ab-check-label"><span><b>All suppliers</b><br><span class="ab-caption ab-muted">No rule: every feed, including ones added later.</span></span></span></label>
            <label class="ab-check"><input type="radio" name="sa-mode" value="only" ${restricted ? 'checked' : ''}>
              <span class="ab-check-label"><span><b>Only selected suppliers</b><br><span class="ab-caption ab-muted">Nothing else appears in search or can be booked.</span></span></span></label>
          </div>
        </fieldset>
        <div id="sa-list" ${restricted ? '' : 'hidden'}>
          <div class="ab-btnrow">
            <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pick="all">Select all</button>
            <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-pick="none">Clear</button>
          </div>
          ${rows.length ? rows.map((r) => `<label class="ab-check">
            <input type="checkbox" data-code="${esc(r.code)}" ${picked.has(r.code) ? 'checked' : ''}>
            <span class="ab-check-label"><b>${esc(r.label)}</b>
              <span class="ab-caption ab-muted ab-mono">${esc(r.code)}</span>
              ${r.note ? `<span class="ab-status ab-status--${r.note === 'inactive' ? 'neutral' : 'warning'}">${esc(r.note)}</span>` : ''}${withAccounts.has(r.code) ? '<span class="ab-status ab-status--info" data-account-marker>account required</span>' : ''}</span>
          </label>`).join('') : '<p class="ab-caption ab-muted">This organization has no suppliers.</p>'}
        </div>
        ${accountsSection}<div id="sa-summary"></div>
        ${effective}
        <div id="sa-error"></div>
        <p class="ab-caption ab-muted">${icon('info', 'ab-i--sm')} A saved rule applies within 30 seconds. Existing bookings stay readable and cancellable.</p>
        <section>
          <h3 class="ab-field-label">Change history</h3>
          <div id="sa-history">${skeletonLines(2)}</div>
        </section>
      </div>`;
    refresh();

    api.admin.supplierAccess[k.history](id, 100).then((res) => {
      const el = $('#sa-history', container);
      if (el) el.innerHTML = historyHTML(res, names);
    }).catch((err) => {
      const el = $('#sa-history', container);
      if (el) el.innerHTML = errorState(err, {});
    });
  }

  load();
  return overlay;
}
