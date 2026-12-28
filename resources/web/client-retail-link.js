/* ============================================================================
   client-retail-link.js — an API client's link to a root retail agency
   ----------------------------------------------------------------------------
   Contract §4.10 "Client ↔ retail agency link". Operator only (the server
   answers a viewer 403 before any validation; nothing here branches on the
   role). Imported statically by the two lazy admin modules, never by app.js:

     pages-accounts.js  the clients table's link line, the "Retail account"
                        section of the client edit dialog (link, change the
                        credit source, unlink, history) and the wording of the
                        client status confirm.
     pages-retail.js    the "Linked to API client" line on a root agency and
                        the operator wording of every link refusal.

   credit_source is effective at once. With `client` the pair has one limit:
   the client's credit_available_usd already counts the agency's website
   balance, so the table shows it as always, with a small "Single limit"
   marker, and the Retail account section shows the split (API used, website
   used). A client without credit_single_limit renders exactly as before.
   Every link change and an unlink moves money between the two limits, so
   each confirm shows the server's preview warnings first.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtMoney, fmtDateTime, skeletonLines, alertStrip, openOverlay, toast,
} from './core.js';

/**
 * Every documented refusal reason as operator wording: the link routes'
 * `details.reason` and the candidates' `ineligible_reason` /
 * `client_ineligible_reason` (one vocabulary), plus the retail agency PUT's
 * `agency_linked_to_client`. The one map every message comes from; the
 * server's own text is shown only for a reason this map does not know.
 */
export const LINK_REASON_TEXT = {
  agency_not_root:
    'Only a root agency can be linked. This agency sits under a parent agency.',
  credit_currency_not_usd:
    'This agency’s credit currency is not USD. Switch its credit currency to USD on the Retail agencies screen first, then link it. That works only while its ledger holds no entries in another currency; otherwise open a new USD agency.',
  agency_already_linked:
    'This agency is already linked to another API client. Unlink it from that client first.',
  client_already_linked:
    'This client is already linked to a retail agency. Unlink it first to link a different agency.',
  client_suspended:
    'This client is suspended, and a suspended client cannot be newly linked. Reactivate the client first.',
  not_linked:
    'This client is no longer linked to a retail agency.',
  agency_linked_to_client:
    'This agency is linked to an API client, so its credit currency must stay USD. Unlink it on the Clients screen first if the currency really has to change.',
  payments_recorded_on_client:
    'This agency’s credit is its linked API client’s single limit, so its payments are recorded on that client (Clients screen, Record payment), not on the agency’s ledger.',
  ledger_in_other_currency:
    'This agency’s ledger already holds entries in {currency}. A ledger is never converted, so its credit currency cannot be changed. To work in another currency, open a new root agency in that currency; a new agency with no ledger entries can be switched to USD and linked to an API client.',
};

/** A reason as operator wording with its {currency} filled in (the agency's
    current credit currency when known); '' for a reason the map does not know. */
export function linkReasonText(reason, { currency } = {}) {
  const text = LINK_REASON_TEXT[reason];
  if (!text) return '';
  return text.replace('{currency}', currency || 'its current currency');
}

const usd = (v) => fmtMoney(v, 'USD', { decimals: 2 });

/** A website balance as words: a negative open balance is money the agency
    paid ahead, so it is a credit, never a bare minus. */
function webUsedText(v) {
  const n = Number(v);
  if (Number.isFinite(n) && n < 0) return `${usd(-n)} prepaid (credit balance)`;
  return usd(v);
}

/** The website balance staying on the agency (website_balance_stays_on_agency),
    by its sign: a balance owed, or a credit the agency paid ahead. */
function balanceStaysText(p) {
  const x = Number(p.website_balance_usd);
  const agency = p.agency_name || 'the agency';
  if (!Number.isFinite(x)) return `${agency}'s website balance stays on its own ledger and counts against its own retail limit; this client's available API credit changes by the same amount.`;
  if (x < 0) {
    return `${agency} keeps its website credit of ${usd(-x)} on its own ledger; this client's available API credit falls by ${usd(-x)}. Record a payment on this client if the partner needs that room back.`;
  }
  return `${agency}'s website balance of ${usd(x)} stays on its own ledger and counts against its own retail limit; this client's available API credit rises by ${usd(x)}. Record a retail payment on the agency or lower this client's limit.`;
}

/**
 * Every preview warning as operator wording, in the server's order. The
 * change takes effect at once, so `ack(p)` is true when confirming would
 * leave a party with nothing to book on right away: the pair's one figure
 * below zero, or the agency over its own retail limit once its balance moves
 * back to it. Anything else is information. A code this map does not know
 * gets a generic line (never a broken dialog).
 */
export const LINK_WARNING_TEXT = {
  combined_available_negative: {
    ack: () => true,
    title: 'Combined available is below zero',
    text: (p) => `Combined available is ${usd(p.combined && p.combined.available_usd)}: neither this client's API bookings nor ${p.agency_name || 'the agency'}'s website bookings can be made until this client's credit limit is raised or a payment is recorded.`,
  },
  partner_available_drops: {
    ack: () => false,
    title: 'The partner’s available API credit falls',
    text: (p) => (p.partner_available_drop_usd !== null && p.partner_available_drop_usd !== undefined
      ? `This client's available API credit falls by ${usd(p.partner_available_drop_usd)} at once: ${p.agency_name || 'the agency'}'s open retail balance counts against the same limit.`
      : `This client's available API credit falls at once by ${p.agency_name || 'the agency'}'s open retail balance.`),
  },
  website_unlimited: {
    ack: () => false,
    title: 'Website booking is unlimited',
    text: (p) => `This client has no credit limit, so ${p.agency_name || 'the linked agency'}'s website booking is unlimited too.`,
  },
  website_balance_stays_on_agency: {
    ack: (p) => Number(p.agency && p.agency.available) < 0,
    title: 'The website balance moves back to the agency',
    text: balanceStaysText,
  },
};

/** The preview's warnings as alert strips (escaped by alertStrip), plus the
    tick when one of them asks for it. */
function warningsHTML(p, tickLabel) {
  const out = [];
  let ack = false;
  for (const code of (p.warnings || [])) {
    const w = LINK_WARNING_TEXT[code];
    // The combined warning belongs to the combined figure: no figure, no warning.
    if (code === 'combined_available_negative' && !p.combined) continue;
    if (!w) {
      out.push(alertStrip(`The server raised a warning this screen does not describe (${code}).`, 'warning'));
      continue;
    }
    out.push(alertStrip(w.text(p), 'warning', w.title));
    if (w.ack(p)) ack = true;
  }
  if (ack) out.push(`<label class="ab-check"><input type="checkbox" data-rl-ack><span class="ab-check-label">${esc(tickLabel)}</span></label>`);
  return out.join('');
}
const money = (v, cur) => fmtMoney(v, cur, { decimals: 2 });

/** One error as operator wording: a known reason, else by status, else the server's text. */
export function linkErrorMessage(err) {
  const reason = err && err.details && err.details.reason;
  if (reason && LINK_REASON_TEXT[reason]) return linkReasonText(reason);
  if (err && err.status === 403) return 'Only an operator can manage retail links.';
  if (err && err.status === 404) return 'The client or the agency no longer exists, or it belongs to another Organization.';
  return (err && err.message) || 'The request failed.';
}

/** A 404 or 409 on a write means the link changed under us: reload, do not retry. */
const isStale = (err) => !!err && (err.status === 404 || err.status === 409);

const CREDIT_SOURCE = {
  client: {
    label: 'Use this client’s credit limit',
    short: 'This client’s credit limit',
    help: 'One limit, at once: the agency’s website bookings and its open retail balance count against this client’s USD credit limit, and its payments are recorded on this client.',
  },
  retail_ledger: {
    label: 'Keep a separate retail limit',
    short: 'Separate retail limit',
    help: 'Two limits: the agency books on its own retail credit limit and ledger, where its payments are recorded; this client’s limit covers API bookings only.',
  },
};

const PAYMENTS_ON = {
  client: 'On this client only (website included)',
  client_and_agency: 'API on this client, website on the agency’s retail ledger',
};

const sourceWords = (s) => (CREDIT_SOURCE[s] ? CREDIT_SOURCE[s].short : (s || '—'));

/** The agency's state as a badge; a suspension caused by this client is told apart. */
function agencyStatusBadge(status, suspendedByClient) {
  if (status === 'active') return '<span class="ab-status ab-status--success">Active</span>';
  return suspendedByClient
    ? '<span class="ab-status ab-status--neutral">Suspended with this client</span>'
    : '<span class="ab-status ab-status--warning">Suspended</span>';
}

/* --------------------------------------------------------------------------
   The clients table
   -------------------------------------------------------------------------- */

/**
 * The link line under a client's name in the clients table; '' when the
 * client is not linked, so an unlinked row renders exactly as before.
 */
export function retailLinkCellHTML(c) {
  const l = c && c.retail_link;
  if (!l) return '';
  let badge = '';
  if (l.agency_status && l.agency_status !== 'active') {
    badge = l.agency_suspended_by_client
      ? ' <span class="ab-badge ab-badge--outline">Suspended with client</span>'
      : ' <span class="ab-badge ab-badge--outline">Agency suspended</span>';
  }
  return `<div class="ab-caption ab-muted ab-rl-cell" data-retail-link>${icon('link', 'ab-i--sm')}<span>Retail: ${esc(l.agency_name)}</span>${badge}</div>`;
}

/**
 * The "Single limit" marker under the Available figure in the clients table
 * (that figure already counts the agency's website balance); '' unless
 * credit_single_limit, so every other row renders exactly as before.
 */
export function singleLimitCellHTML(c) {
  if (!c || c.credit_single_limit !== true) return '';
  return '<div class="ab-caption ab-muted" data-single-limit>Single limit (API + website)</div>';
}

/** The split under a `client`-mode link, for the Retail account section; ''
    unless credit_single_limit. */
function singleLimitHTML(c) {
  if (!c || c.credit_single_limit !== true) return '';
  return `<div class="ab-stack-2 ab-rl-split" data-single-limit-split>
      <h4 class="ab-label">One limit: API + website (USD)</h4>
      <div class="ab-kv">
        <div class="ab-kv-row"><span class="ab-kv-k">Credit limit</span><span class="ab-kv-v">${c.unlimited ? 'Unlimited' : esc(usd(c.credit_limit_usd))}</span></div>
        <div class="ab-kv-row"><span class="ab-kv-k">Paid</span><span class="ab-kv-v">${esc(usd(c.credit_paid_usd))}</span></div>
        <div class="ab-kv-row"><span class="ab-kv-k">API used</span><span class="ab-kv-v" data-api-used>${esc(usd(c.credit_used_api_usd))}</span></div>
        <div class="ab-kv-row"><span class="ab-kv-k">Website used (agency open balance)</span><span class="ab-kv-v" data-web-used>${esc(webUsedText(c.credit_used_web_usd))}</span></div>
        <div class="ab-kv-row ab-kv-row--total"><span class="ab-kv-k">Available</span><span class="ab-kv-v" data-available>${c.unlimited ? 'Unlimited' : esc(usd(c.credit_available_usd))}</span></div>
      </div>
    </div>`;
}

/**
 * The extra sentence the client status confirm needs while the client is
 * linked; '' when it is not linked or the status does not change.
 */
export function clientStatusLinkNote(client, nextStatus) {
  const l = client && client.retail_link;
  if (!l || !nextStatus || nextStatus === client.status) return '';
  const agency = l.agency_name || 'the linked agency';
  if (nextStatus === 'suspended') {
    return `Suspending ${client.name} also suspends its linked retail agency ${agency}: every login of that agency and of the agencies below it is closed on its next request. Existing bookings are not touched.`;
  }
  const rule = `Reactivating ${client.name} reopens its linked retail agency ${agency} only if the agency was suspended together with this client.`;
  if (l.agency_status === 'active') return `${rule} ${agency} is active, so it is not affected.`;
  return l.agency_suspended_by_client
    ? `${rule} That is the case here: ${agency} is reactivated too.`
    : `${rule} ${agency} was suspended separately, so it stays suspended.`;
}

/* --------------------------------------------------------------------------
   The Retail account section of the client edit dialog
   -------------------------------------------------------------------------- */

function historyEventText(ev) {
  const agency = ev.agency_name || 'the agency';
  switch (ev.event) {
    case 'linked':
      return `Linked to ${agency}, credit source: ${sourceWords(ev.credit_source_after)}`;
    case 'credit_source_changed':
      return `Credit source changed: ${sourceWords(ev.credit_source_before)} → ${sourceWords(ev.credit_source_after)}`;
    case 'unlinked':
      return `Unlinked from ${agency}`;
    case 'agency_suspended_by_client':
      return `${agency} suspended together with this client`;
    case 'agency_reactivated_by_client':
      return `${agency} reactivated together with this client`;
    default:
      return `${ev.event || 'Change'} (${agency})`;
  }
}

function historyHTML(res) {
  const events = (res && res.events) || [];
  if (!events.length) return '<p class="ab-caption ab-muted">No link events yet.</p>';
  return `<div class="ab-tablewrap"><table class="ab-table">
      <thead><tr><th>When</th><th>Who</th><th>What</th></tr></thead>
      <tbody>${events.map((ev) => `<tr>
        <td class="ab-caption" data-label="When">${esc(fmtDateTime(ev.created_at))}</td>
        <td data-label="Who">${esc(ev.actor || 'Unknown')}</td>
        <td data-label="What">${esc(historyEventText(ev))}</td>
      </tr>`).join('')}</tbody></table></div>
    ${Number(res.total) > events.length ? `<p class="ab-caption ab-muted" data-rl-history-more>Showing the latest ${esc(events.length)} of ${esc(res.total)} changes.</p>` : ''}`;
}

function linkedHTML(client) {
  const l = client.retail_link;
  const changed = l.updated_at && l.updated_at !== l.linked_at;
  return `
    <div class="ab-stack-3">
      <div class="ab-kv">
        <div class="ab-kv-row"><span class="ab-kv-k">Agency</span><span class="ab-kv-v">${esc(l.agency_name)} ${agencyStatusBadge(l.agency_status, l.agency_suspended_by_client)}</span></div>
        <div class="ab-kv-row"><span class="ab-kv-k">Credit source</span><span class="ab-kv-v">${esc(sourceWords(l.credit_source))}</span></div>
        <div class="ab-kv-row"><span class="ab-kv-k">Payments recorded</span><span class="ab-kv-v">${esc(PAYMENTS_ON[l.payments_recorded_on] || l.payments_recorded_on || '—')}</span></div>
        <div class="ab-kv-row"><span class="ab-kv-k">Linked</span><span class="ab-kv-v">${esc(fmtDateTime(l.linked_at))} · ${esc(l.linked_by || 'Unknown')}</span></div>
        ${changed ? `<div class="ab-kv-row"><span class="ab-kv-k">Last change</span><span class="ab-kv-v">${esc(fmtDateTime(l.updated_at))} · ${esc(l.updated_by || 'Unknown')}</span></div>` : ''}
      </div>
      ${singleLimitHTML(client)}
      <div class="ab-btnrow">
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-rl-change>${icon('sliders')}<span>Change credit source</span></button>
        <button type="button" class="ab-btn ab-btn--sm ab-btn--danger" data-rl-unlink>${icon('x')}<span>Unlink</span></button>
      </div>
    </div>`;
}

function historyDisclosureHTML() {
  return `<details class="ab-disclosure" data-rl-history>
      <summary>${icon('clock')}<span>History</span>${icon('chevron-down', 'ab-chevron')}</summary>
      <div class="ab-disclosure-body" data-rl-history-body>${skeletonLines(2)}</div>
    </details>`;
}

/**
 * Render the Retail account section into `el` for `client` (a GET
 * /clients/{id} answer) and keep it current. onChanged(client|null) runs after
 * every link write (the fresh client, or null when the section reloaded after
 * a refusal), so the caller can refresh its table.
 */
export function mountRetailLinkSection(el, initialClient, { onChanged } = {}) {
  let client = initialClient;
  let candidates = null;

  async function reload() {
    el.innerHTML = skeletonLines(2);
    try {
      client = await api.admin.client(client.id);
    } catch (err) {
      el.innerHTML = alertStrip(linkErrorMessage(err), 'danger', 'The retail account could not be loaded');
      return;
    }
    render();
  }

  function render() {
    if (client.retail_link) {
      el.innerHTML = `<div class="ab-stack-3">${linkedHTML(client)}${historyDisclosureHTML()}</div>`;
      return;
    }
    el.innerHTML = `<div class="ab-stack-3" data-rl-unlinked>${skeletonLines(1)}</div>${historyDisclosureHTML()}`;
    loadCandidates();
  }

  async function loadCandidates() {
    const slot = $('[data-rl-unlinked]', el);
    try {
      candidates = await api.admin.clientRetailLink.candidates(client.id);
    } catch (err) {
      if (slot) slot.innerHTML = alertStrip(linkErrorMessage(err), 'danger', 'The retail agencies could not be loaded');
      return;
    }
    if (!slot || !slot.isConnected) return;
    const agencies = candidates.agencies || [];
    const eligible = agencies.filter((a) => a.eligible).length;
    const reason = candidates.client_ineligible_reason;
    if (reason) {
      slot.innerHTML = `<p class="ab-caption ab-muted">Not linked to a retail agency.</p>
        ${alertStrip(LINK_REASON_TEXT[reason] || reason, 'warning', 'This client cannot be linked')}`;
      return;
    }
    slot.innerHTML = `
      <p class="ab-body-sm">Not linked to a retail agency. Linking connects this API client to one root retail agency, so the two accounts are managed together.</p>
      <p class="ab-caption ab-muted">${agencies.length
        ? `${esc(eligible)} of ${esc(agencies.length)} root ${agencies.length === 1 ? 'agency' : 'agencies'} can be linked.`
        : 'This Organization has no root retail agency yet. Create one on the Retail agencies screen.'}</p>
      <div class="ab-btnrow">
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-rl-link${agencies.length ? '' : ' disabled'}>${icon('link')}<span>Link a retail agency</span></button>
      </div>`;
  }

  async function loadHistory() {
    const body = $('[data-rl-history-body]', el);
    if (!body) return;
    body.innerHTML = skeletonLines(2);
    try {
      body.innerHTML = historyHTML(await api.admin.clientRetailLink.history(client.id));
    } catch (err) {
      body.innerHTML = alertStrip(linkErrorMessage(err), 'danger', 'The history could not be loaded');
    }
  }

  function changed(fresh) {
    if (fresh) {
      client = fresh;
      render();
    } else {
      reload();
    }
    if (onChanged) onChanged(fresh || null);
  }

  /**
   * Unlinking moves money like a switch to retail_ledger, so the confirm
   * reads that preview first and shows its warnings. A failed preview does
   * not block the unlink: the dialog says the effect could not be shown.
   */
  function confirmUnlink() {
    const l = client.retail_link;
    const agency = l.agency_name || 'the agency';
    const keep = l.agency_status !== 'active'
      ? (l.agency_suspended_by_client
        ? ` ${agency} was suspended together with this client and stays suspended after unlinking; reactivate it on the Retail agencies screen if needed.`
        : ` ${agency} stays suspended.`)
      : '';
    const overlay = openOverlay({
      title: `Unlink ${agency}?`,
      body: `<div class="ab-stack-3 ab-rl-dialog">
          <p class="ab-body-sm">${esc(`${client.name} and ${agency} stop being connected. The agency's logins and bookings stay as they are, and so do this client's API key and payments; from now on each books on its own limit.${keep}`)}</p>
          <div data-rl-unlink-effect>${skeletonLines(2)}</div>
        </div>`,
      footer: `<button type="button" class="ab-btn ab-btn--outline" data-autofocus data-close>Cancel</button>
               <button type="button" class="ab-btn ab-btn--danger" id="rl-unlink-confirm" disabled>${icon('x')}<span>Unlink</span></button>`,
    });
    const effect = $('[data-rl-unlink-effect]', overlay.surface);
    const go = $('#rl-unlink-confirm', overlay.surface);
    const sync = () => { const ack = $('[data-rl-ack]', effect); go.disabled = !!ack && !ack.checked; };
    effect.addEventListener('change', sync);
    api.admin.clientRetailLink.preview(client.id, l.agency_id, 'retail_ledger').then((p) => {
      if (!effect.isConnected) return;
      const notes = warningsHTML(p, 'I understand; unlink anyway.');
      effect.innerHTML = notes || '<p class="ab-caption ab-muted">No money moves between the two limits.</p>';
      sync();
    }).catch((err) => {
      if (!effect.isConnected) return;
      effect.innerHTML = alertStrip(`${linkErrorMessage(err)} Unlinking still works; check this client's available and the agency's ledger afterwards.`, 'warning', 'The effect of unlinking could not be shown');
      go.disabled = false;
    });
    go.addEventListener('click', async () => {
      go.disabled = true;
      overlay.close('confirmed');
      try {
        const fresh = await api.admin.clientRetailLink.remove(client.id);
        toast(`Unlinked from ${agency}.`);
        changed(fresh);
      } catch (err) {
        toast(linkErrorMessage(err), 'danger');
        if (isStale(err)) changed(null);
      }
    });
  }

  el.addEventListener('click', (e) => {
    if (e.target.closest('[data-rl-link]')) {
      openLinkDialog({ client, mode: 'link', onDone: changed });
    } else if (e.target.closest('[data-rl-change]')) {
      openLinkDialog({ client, mode: 'change', onDone: changed });
    } else if (e.target.closest('[data-rl-unlink]')) {
      confirmUnlink();
    }
  });
  el.addEventListener('toggle', (e) => {
    if (e.target.matches('[data-rl-history]') && e.target.open) loadHistory();
  }, true);

  render();
  return { reload };
}

/* --------------------------------------------------------------------------
   The link / change-credit-source dialog
   -------------------------------------------------------------------------- */

function candidateRowHTML(a, picked) {
  const reason = a.ineligible_reason;
  const who = reason === 'agency_already_linked' && a.linked_client
    ? ` (linked to ${a.linked_client.name})`
    : '';
  const why = reason ? `${LINK_REASON_TEXT[reason] || reason}${who}` : '';
  return `<label class="ab-check ab-rl-option${reason ? ' is-disabled' : ''}">
      <input type="radio" name="rl-agency" value="${esc(a.id)}"${reason ? ' disabled' : ''}${picked ? ' checked' : ''}>
      <span class="ab-rl-option-text">
        <span class="ab-label">${esc(a.name)}${a.status !== 'active' ? ' <span class="ab-badge ab-badge--outline">Suspended</span>' : ''}</span>
        <span class="ab-caption ab-muted">Retail credit limit ${esc(money(a.credit_limit, a.credit_currency))}</span>
        ${why ? `<span class="ab-caption ab-rl-why">${esc(why)}</span>` : ''}
      </span>
    </label>`;
}

function sourceRowHTML(key, picked) {
  const s = CREDIT_SOURCE[key];
  return `<label class="ab-check ab-rl-option">
      <input type="radio" name="rl-source" value="${esc(key)}"${picked ? ' checked' : ''}>
      <span class="ab-rl-option-text">
        <span class="ab-label">${esc(s.label)}</span>
        <span class="ab-caption ab-muted">${esc(s.help)}</span>
      </span>
    </label>`;
}

/** The preview answer as a small summary: client, agency, combined. */
function previewHTML(p) {
  const c = p.client || {};
  const a = p.agency || {};
  const cur = a.credit_currency;
  const parts = [];
  parts.push(`<div class="ab-rl-grid">
      <div class="ab-stack-2">
        <h4 class="ab-label">Client (USD)</h4>
        <div class="ab-kv">
          <div class="ab-kv-row"><span class="ab-kv-k">Credit limit</span><span class="ab-kv-v">${c.unlimited ? 'Unlimited' : esc(usd(c.credit_limit_usd))}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Paid</span><span class="ab-kv-v">${esc(usd(c.credit_paid_usd))}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Used</span><span class="ab-kv-v">${esc(usd(c.credit_used_usd))}</span></div>
          <div class="ab-kv-row ab-kv-row--total"><span class="ab-kv-k">Available</span><span class="ab-kv-v">${c.unlimited ? 'Unlimited' : esc(usd(c.credit_available_usd))}</span></div>
        </div>
      </div>
      <div class="ab-stack-2">
        <h4 class="ab-label" data-rl-preview-agency>${esc(p.agency_name || 'Agency')} (${esc(cur || '—')})</h4>
        <div class="ab-kv">
          <div class="ab-kv-row"><span class="ab-kv-k">Retail credit limit</span><span class="ab-kv-v">${esc(money(a.credit_limit, cur))}</span></div>
          <div class="ab-kv-row"><span class="ab-kv-k">Open balance</span><span class="ab-kv-v">${esc(money(a.outstanding, cur))}</span></div>
          <div class="ab-kv-row ab-kv-row--total"><span class="ab-kv-k">Available</span><span class="ab-kv-v">${esc(money(a.available, cur))}</span></div>
        </div>
      </div>
    </div>`);
  if (p.combined) {
    parts.push(`<div class="ab-kv"><div class="ab-kv-row ab-kv-row--total"><span class="ab-kv-k">Combined available (client available − agency open balance)</span><span class="ab-kv-v">${p.combined.unlimited ? 'Unlimited' : esc(usd(p.combined.available_usd))}</span></div></div>`);
  }
  return parts.join('');
}

/**
 * mode 'link': pick a root agency and a credit source. mode 'change': the
 * linked agency is fixed, only the credit source changes. Either way the
 * server's preview must load before the confirm button is enabled.
 */
function openLinkDialog({ client, mode, onDone }) {
  const link = client.retail_link;
  const isChange = mode === 'change';
  let agencyId = isChange && link ? String(link.agency_id) : '';
  let source = isChange && link ? link.credit_source : '';
  let preview = null;
  let seq = 0;

  const container = document.createElement('div');
  container.className = 'ab-stack-4 ab-rl-dialog';
  container.innerHTML = `
    <div class="ab-stack-2">
      <h3 class="ab-label">Root agency</h3>
      <div data-rl-agencies>${isChange
        ? `<p class="ab-body-sm">${esc(link.agency_name)} ${agencyStatusBadge(link.agency_status, link.agency_suspended_by_client)}</p>`
        : skeletonLines(3)}</div>
    </div>
    <div class="ab-stack-2">
      <h3 class="ab-label">Credit source</h3>
      <div data-rl-sources>${sourceRowHTML('client', source === 'client')}${sourceRowHTML('retail_ledger', source === 'retail_ledger')}</div>
    </div>
    <div data-rl-preview></div>
    <div data-rl-error></div>`;

  const overlay = openOverlay({
    title: isChange ? `Change credit source: ${client.name}` : `Link a retail agency: ${client.name}`,
    body: container,
    wide: true,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="rl-confirm" disabled>${icon(isChange ? 'check' : 'link')}<span>${isChange ? 'Change credit source' : 'Link agency'}</span></button>`,
  });
  const confirmBtn = $('#rl-confirm', overlay.surface);
  const previewEl = $('[data-rl-preview]', container);
  const errorEl = $('[data-rl-error]', container);

  function ready() {
    if (!preview || !preview.eligible || preview.action === 'none') return false;
    const ack = $('[data-rl-ack]', container);
    return !ack || ack.checked;
  }
  const syncConfirm = () => { confirmBtn.disabled = !ready(); };

  async function loadAgencies() {
    const slot = $('[data-rl-agencies]', container);
    try {
      const res = await api.admin.clientRetailLink.candidates(client.id);
      if (!slot.isConnected) return;
      if (res.client_ineligible_reason) {
        slot.innerHTML = alertStrip(LINK_REASON_TEXT[res.client_ineligible_reason] || res.client_ineligible_reason, 'warning', 'This client cannot be linked');
        $$('input[name="rl-source"]', container).forEach((i) => { i.disabled = true; });
        return;
      }
      const agencies = res.agencies || [];
      if (!agencies.length) {
        slot.innerHTML = '<p class="ab-caption ab-muted">This Organization has no root retail agency yet. Create one on the Retail agencies screen.</p>';
        return;
      }
      const eligible = agencies.filter((a) => a.eligible);
      slot.innerHTML = `<div class="ab-rl-list">${agencies.map((a) => candidateRowHTML(a, String(a.id) === agencyId)).join('')}</div>
        ${eligible.length ? '' : '<p class="ab-caption ab-muted">No agency can be linked right now; each one says why.</p>'}`;
    } catch (err) {
      slot.innerHTML = alertStrip(linkErrorMessage(err), 'danger', 'The retail agencies could not be loaded');
    }
  }

  async function loadPreview() {
    preview = null;
    errorEl.innerHTML = '';
    syncConfirm();
    if (!agencyId || !source) {
      previewEl.innerHTML = '<p class="ab-caption ab-muted">Choose an agency and a credit source to see what the link means for both accounts.</p>';
      return;
    }
    const mine = ++seq;
    previewEl.innerHTML = skeletonLines(3);
    try {
      const p = await api.admin.clientRetailLink.preview(client.id, agencyId, source);
      if (mine !== seq || !previewEl.isConnected) return;
      preview = p;
      const notes = [];
      if (!p.eligible) {
        notes.push(alertStrip(LINK_REASON_TEXT[p.ineligible_reason] || p.ineligible_message || 'This link is not possible.', 'danger', 'Cannot link'));
      } else if (p.action === 'none') {
        notes.push(alertStrip('This is already the link’s credit source; there is nothing to change.', 'info'));
      }
      // Only combined_available_negative asks for the tick; the other two are information.
      notes.push(warningsHTML(p, `I understand; ${isChange ? 'change the credit source' : 'link'} anyway.`));
      previewEl.innerHTML = `<div class="ab-stack-3">${previewHTML(p)}${notes.join('')}</div>`;
    } catch (err) {
      if (mine !== seq || !previewEl.isConnected) return;
      previewEl.innerHTML = `${alertStrip(linkErrorMessage(err), 'danger', 'The preview could not be loaded')}
        <div class="ab-btnrow" style="margin-top:var(--space-3)"><button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-rl-retry>${icon('refresh')}<span>Load the preview again</span></button></div>`;
    }
    syncConfirm();
  }

  container.addEventListener('change', (e) => {
    const t = e.target;
    if (t.name === 'rl-agency') { agencyId = t.value; loadPreview(); }
    else if (t.name === 'rl-source') { source = t.value; loadPreview(); }
    else if (t.matches('[data-rl-ack]')) syncConfirm();
  });
  container.addEventListener('click', (e) => {
    if (e.target.closest('[data-rl-retry]')) loadPreview();
  });

  confirmBtn.addEventListener('click', async () => {
    if (!ready()) return;
    confirmBtn.disabled = true;
    errorEl.innerHTML = '';
    try {
      const fresh = await api.admin.clientRetailLink.set(client.id, { agency_id: Number(agencyId), credit_source: source });
      overlay.close();
      toast(isChange ? `Credit source changed to “${sourceWords(source)}”.` : `Linked to ${preview.agency_name || 'the agency'}.`);
      onDone(fresh);
    } catch (err) {
      if (isStale(err)) {
        // Someone else changed the link (or the agency) meanwhile: say why and
        // show the section as it now stands rather than retrying a stale choice.
        overlay.close();
        toast(linkErrorMessage(err), 'danger');
        onDone(null);
        return;
      }
      errorEl.innerHTML = alertStrip(linkErrorMessage(err), 'danger', err && err.field ? `Field: ${err.field}` : '');
      syncConfirm();
    }
  });

  if (!isChange) loadAgencies();
  loadPreview();
}

/* --------------------------------------------------------------------------
   The retail operator screens
   -------------------------------------------------------------------------- */

/** "Linked to API client <name>" for a root agency; '' when not linked. */
export function linkedClientHTML(agency, { block = false } = {}) {
  const lc = agency && agency.linked_client;
  if (!lc) return '';
  const inner = `${icon('link', 'ab-i--sm')}<span>Linked to API client <a href="/admin/clients">${esc(lc.name)}</a></span>`;
  return block
    ? `<div class="ab-caption ab-rl-cell" data-linked-client>${inner}</div>`
    : `<span class="ab-rl-cell" data-linked-client>${inner}</span>`;
}
