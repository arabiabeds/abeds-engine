/* ============================================================================
   pages-sessions.js — the session log (operator only)
   ----------------------------------------------------------------------------
   /admin/sessions          every shopping / booking / cancellation / rebook /
                            webhook session, filterable by booking, kind,
                            status, principal, date and free text
   /admin/sessions/:id      one session as a timeline: step by step, one row
                            per exchange (a client or supplier request with
                            its response), opening the exchange with each
                            part copyable; the engine's notes behind a toggle

   The Gimmonix log portal is the model: a booking's history is several
   sessions (its shopping session, then each cancellation, rebook or webhook
   as a session of its own), and a session is an ordered list of entries whose
   raw bodies open one at a time. Bodies are fetched only when opened -- the
   detail route carries metadata alone, so a session with twenty 2 MB supplier
   answers still lists in one round trip.

   Design: docs/superpowers/specs/2026-09-20-session-log-design.md.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtNumber, fmtDateTime, fmtRelative, humanize,
  sectionHead, pageHead, skeletonLines, emptyState, errorState, jsonView, openOverlay, announce,
} from './core.js';
import { navigate } from './router.js';

const KINDS = ['shopping', 'booking', 'cancellation', 'cancel_quote', 'rebook', 'change', 'update', 'messaging', 'webhook', 'backoffice', 'sweep'];
const STATUSES = ['ok', 'error', 'in_progress'];

const KIND_VARIANT = {
  shopping: 'info', booking: 'success', cancellation: 'danger', cancel_quote: 'outline', rebook: 'warning', change: 'warning',
  update: 'outline', messaging: 'outline', webhook: 'brand', backoffice: 'outline', sweep: 'outline',
};

function kindBadge(kind) {
  return `<span class="ab-badge ab-badge--${KIND_VARIANT[kind] || 'outline'}">${esc(humanize(kind))}</span>`;
}

function statusBadge(status) {
  const variant = status === 'ok' ? 'success' : status === 'error' ? 'danger' : 'warning';
  return `<span class="ab-status ab-status--${variant}">${icon(status === 'ok' ? 'check-circle' : status === 'error' ? 'x' : 'clock', 'ab-i--sm')}${esc(humanize(status))}</span>`;
}

function fmtBytes(n) {
  const v = Number(n) || 0;
  if (v < 1024) return `${v} B`;
  if (v < 1024 * 1024) return `${(v / 1024).toFixed(1)} KB`;
  if (v < 1024 * 1024 * 1024) return `${(v / (1024 * 1024)).toFixed(1)} MB`;
  return `${(v / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/** One line of what a session was about, from its summary. */
function summaryLine(s) {
  const sm = s.summary || {};
  const parts = [];
  if (sm.destination) parts.push(String(sm.destination));
  else if (sm.property_name) parts.push(String(sm.property_name));
  else if (sm.property_id) parts.push(String(sm.property_id));
  else if (sm.region_id) parts.push(`region ${sm.region_id}`);
  if (sm.checkin && sm.checkout) parts.push(`${sm.checkin} → ${sm.checkout}`);
  if (sm.occupancy) parts.push(`${sm.occupancy} pax`);
  if (sm.event_type) parts.push(String(sm.event_type));
  if (sm.supplier && !s.supplier_codes?.length) parts.push(String(sm.supplier));
  return parts.join(' · ');
}

/* ==========================================================================
   /admin/sessions — list
   ========================================================================== */

export async function pageAdminSessions(ctx) {
  const q = ctx.query || {};
  const filters = {
    itinerary_id: q.itinerary_id || '',
    kind: q.kind || '',
    status: q.status || '',
    principal: q.principal || '',
    q: q.q || '',
    from: q.from || '',
    to: q.to || '',
  };
  const offset = Number(q.offset) || 0;
  const limit = 50;

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${pageHead('Session log', {
        lead: 'Every search, quote, booking, cancellation, rebook and supplier delivery as a session, with each client and supplier '
          + 'request and response openable. A session that produced a booking is kept forever; the rest for the retention window.',
      })}
      <div id="sl-stats"></div>
      <form class="ab-card ab-card--pad" id="sl-filters" novalidate>
        <div class="ab-searchgrid">
          <div class="ab-field">
            <label for="sf-itin">Itinerary id</label>
            <div class="ab-inputwrap">${icon('hash')}
              <input class="ab-input ab-mono" id="sf-itin" name="itinerary_id" type="search" placeholder="10123456789" value="${esc(filters.itinerary_id)}">
            </div>
          </div>
          <div class="ab-field">
            <label for="sf-kind">Kind</label>
            <select class="ab-select" id="sf-kind" name="kind">
              <option value="">Any kind</option>
              ${KINDS.map((k) => `<option value="${k}"${filters.kind === k ? ' selected' : ''}>${esc(humanize(k))}</option>`).join('')}
            </select>
          </div>
          <div class="ab-field">
            <label for="sf-status">Status</label>
            <select class="ab-select" id="sf-status" name="status">
              <option value="">Any status</option>
              ${STATUSES.map((s) => `<option value="${s}"${filters.status === s ? ' selected' : ''}>${esc(humanize(s))}</option>`).join('')}
            </select>
          </div>
          <div class="ab-field">
            <label for="sf-principal">Principal</label>
            <input class="ab-input ab-mono" id="sf-principal" name="principal" type="search" placeholder="api key or portal:user" value="${esc(filters.principal)}">
          </div>
          <div class="ab-field">
            <label for="sf-from">From</label>
            <input class="ab-input" id="sf-from" name="from" type="date" value="${esc(filters.from)}">
          </div>
          <div class="ab-field">
            <label for="sf-to">To</label>
            <input class="ab-input" id="sf-to" name="to" type="date" value="${esc(filters.to)}">
          </div>
          <div class="ab-field">
            <label for="sf-q">Text</label>
            <div class="ab-inputwrap">${icon('search')}
              <input class="ab-input" id="sf-q" name="q" type="search" placeholder="destination, property, session id…" value="${esc(filters.q)}">
            </div>
          </div>
          <div class="ab-field ab-searchsubmit">
            <span class="ab-field-label" aria-hidden="true">&nbsp;</span>
            <div class="ab-btnrow">
              <button type="submit" class="ab-btn ab-btn--brand ab-grow">${icon('filter')}<span>Apply</span></button>
              <button type="button" class="ab-btn ab-btn--ghost" data-clear>${icon('rotate-ccw')}<span class="ab-hide-sm">Clear</span></button>
            </div>
          </div>
        </div>
      </form>
      <section>
        ${sectionHead('Sessions', '<span id="sl-count"></span>')}
        <div id="sl-list"></div>
        <div id="sl-pager" class="ab-btnrow ab-mt-3"></div>
      </section>
    </div>`;

  const form = $('#sl-filters', ctx.view);
  const go = (extra = {}) => {
    const next = new URLSearchParams();
    new FormData(form).forEach((v, k) => {
      if (String(v).trim()) next.set(k, String(v).trim());
    });
    Object.keys(extra).forEach((k) => {
      if (extra[k]) next.set(k, String(extra[k]));
    });
    navigate(`/admin/sessions${next.toString() ? `?${next}` : ''}`);
  };
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    go();
  });
  $('[data-clear]', form).addEventListener('click', () => navigate('/admin/sessions'));

  loadStats(ctx);
  await loadList(ctx, filters, offset, limit, go);
}

async function loadStats(ctx) {
  const host = $('#sl-stats', ctx.view);
  if (!host) return;
  try {
    const st = await api.admin.sessions.stats();
    if (ctx.isStale() || !$('#sl-stats', ctx.view)) return;
    const kinds = Object.keys(st.by_kind || {}).sort().map((k) => `${kindBadge(k)} <span class="ab-mono">${fmtNumber(st.by_kind[k])}</span>`).join(' ');
    host.innerHTML = `
      <div class="ab-card ab-card--pad">
        <div class="ab-searchgrid ab-searchgrid--3col">
          <div class="ab-stack-1"><span class="ab-eyebrow">Sessions on record</span><strong class="ab-mono">${fmtNumber(st.sessions)}</strong>
            <span class="ab-caption ab-muted">${fmtNumber(st.linked)} linked to a booking (kept forever)</span></div>
          <div class="ab-stack-1"><span class="ab-eyebrow">On disk</span><strong class="ab-mono">${fmtBytes(st.bytes_on_disk)}</strong>
            <span class="ab-caption ab-muted">${fmtNumber(st.day_files)} day files · ${fmtNumber(st.archive_files)} archive months${st.oldest_day ? ` · oldest day ${esc(st.oldest_day)}` : ''}</span></div>
          <div class="ab-stack-1"><span class="ab-eyebrow">Policy</span><strong>${fmtNumber(st.retention_days)}-day retention</strong>
            <span class="ab-caption ab-muted">${st.dropped_writes ? `<span class="ab-badge ab-badge--danger">${fmtNumber(st.dropped_writes)} dropped writes</span>` : 'no dropped writes'}</span></div>
        </div>
        ${kinds ? `<p class="ab-caption ab-mt-3">${kinds}</p>` : ''}
      </div>`;
  } catch (err) {
    host.innerHTML = errorState(err, { retryLabel: 'Load stats again' });
    const retry = $('[data-retry]', host);
    if (retry) retry.addEventListener('click', () => loadStats(ctx));
  }
}

async function loadList(ctx, filters, offset, limit, go) {
  const host = $('#sl-list', ctx.view);
  if (!host) return;
  host.innerHTML = `<div class="ab-stack">${Array.from({ length: 5 })
    .map(() => `<div class="ab-card ab-card--pad">${skeletonLines(2, ['40%', '78%'])}</div>`)
    .join('')}</div>`;
  try {
    const query = { limit, offset };
    Object.keys(filters).forEach((k) => {
      if (filters[k]) query[k] = filters[k];
    });
    const res = await api.admin.sessions.list(query);
    if (ctx.isStale() || !$('#sl-list', ctx.view)) return;
    const list = res.sessions || [];
    const total = res.total || 0;
    const count = $('#sl-count', ctx.view);
    if (count) count.textContent = `${fmtNumber(offset + list.length)} of ${fmtNumber(total)}`;
    announce(`${list.length} sessions listed.`);
    if (!list.length) {
      host.innerHTML = emptyState({
        icon: 'activity',
        title: 'No sessions match',
        body: offset ? 'This page is past the end of the list.' : 'Nothing has been logged with these filters. A partner search or a portal search starts a session.',
      });
      $('#sl-pager', ctx.view).innerHTML = '';
      return;
    }
    host.innerHTML = `
      <div class="ab-tablewrap"><table class="ab-table">
        <thead><tr>
          <th scope="col">Started</th><th scope="col">Kind</th><th scope="col">Status</th>
          <th scope="col">Principal</th><th scope="col">Booking</th><th scope="col">About</th>
          <th scope="col">Suppliers</th><th scope="col" class="ab-num">Steps</th><th scope="col" class="ab-num">Size</th>
        </tr></thead>
        <tbody>${list.map(sessionRow).join('')}</tbody>
      </table></div>`;
    $$('tr[data-href]', host).forEach((tr) => {
      tr.addEventListener('click', (e) => {
        if (e.target.closest('a,button')) return;
        navigate(tr.dataset.href);
      });
    });
    const pager = $('#sl-pager', ctx.view);
    pager.innerHTML = `
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-prev${offset <= 0 ? ' disabled' : ''}>${icon('chevron-left')}<span>Newer</span></button>
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-next${offset + list.length >= total ? ' disabled' : ''}><span>Older</span>${icon('chevron-right')}</button>`;
    $('[data-prev]', pager).addEventListener('click', () => go({ offset: Math.max(0, offset - limit) }));
    $('[data-next]', pager).addEventListener('click', () => go({ offset: offset + limit }));
  } catch (err) {
    host.innerHTML = errorState(err, { retryLabel: 'Load sessions again' });
    const retry = $('[data-retry]', host);
    if (retry) retry.addEventListener('click', () => loadList(ctx, filters, offset, limit, go));
  }
}

function sessionRow(s) {
  const href = `/admin/sessions/${encodeURIComponent(s.id)}`;
  return `<tr data-href="${esc(href)}">
    <td data-label="Started"><a href="${esc(href)}" data-link class="ab-td-strong">${esc(fmtDateTime(s.started_at))}</a>
      <div class="ab-caption ab-muted">${esc(fmtRelative(s.last_at || s.started_at))}</div></td>
    <td data-label="Kind">${kindBadge(s.kind)}</td>
    <td data-label="Status">${statusBadge(s.status)}</td>
    <td data-label="Principal"><span class="ab-mono">${esc(s.principal || '—')}</span></td>
    <td data-label="Booking">${s.itinerary_id
      ? `<a class="ab-mono" href="/admin/sessions?itinerary_id=${encodeURIComponent(s.itinerary_id)}" data-link>${esc(s.itinerary_id)}</a>`
      : '<span class="ab-muted">—</span>'}</td>
    <td data-label="About">${esc(summaryLine(s)) || '<span class="ab-muted">—</span>'}</td>
    <td data-label="Suppliers">${(s.supplier_codes || []).map((c) => `<span class="ab-badge ab-badge--outline">${esc(c)}</span>`).join(' ') || '<span class="ab-muted">—</span>'}</td>
    <td class="ab-num" data-label="Steps">${fmtNumber(s.steps || 0)}</td>
    <td class="ab-num" data-label="Size">${fmtBytes(s.bytes)}</td>
  </tr>`;
}


/* ==========================================================================
   /admin/sessions/:id — one session
   ========================================================================== */

export async function pageAdminSessionDetail(ctx) {
  const id = ctx.params[0];
  ctx.view.innerHTML = `<div class="ab-stack-6">${pageHead('Session', { eyebrow: esc(id) })}<div id="sd-body">${skeletonLines(6)}</div></div>`;
  const host = $('#sd-body', ctx.view);
  try {
    const res = await api.admin.sessions.get(id);
    if (ctx.isStale()) return;
    renderDetail(ctx, host, res.session, res.entries || [], res.links || []);
  } catch (err) {
    host.innerHTML = errorState(err, { retryLabel: 'Load the session again' });
    const retry = $('[data-retry]', host);
    if (retry) retry.addEventListener('click', () => pageAdminSessionDetail(ctx));
  }
}

function renderDetail(ctx, host, s, entries, links) {
  const sm = s.summary || {};
  const summaryRows = Object.keys(sm).sort().map((k) => `<div class="ab-kv-row"><span class="ab-kv-k">${esc(humanize(k))}</span><span class="ab-kv-v">${esc(typeof sm[k] === 'object' ? JSON.stringify(sm[k]) : String(sm[k]))}</span></div>`).join('');
  const rows = sessionRows(entries);
  const steps = new Map();
  rows.forEach((r) => {
    if (!steps.has(r.step)) steps.set(r.step, []);
    steps.get(r.step).push(r);
  });
  const noteCount = rows.filter((r) => r.type === 'note').length;

  host.innerHTML = `
    <div class="ab-stack-6">
      <div class="ab-btnrow">
        <a class="ab-btn ab-btn--ghost ab-btn--sm" href="/admin/sessions" data-link>${icon('chevron-left')}<span>All sessions</span></a>
        ${s.itinerary_id ? `<a class="ab-btn ab-btn--outline ab-btn--sm" href="/admin/sessions?itinerary_id=${encodeURIComponent(s.itinerary_id)}" data-link>${icon('layers')}<span>Every session of ${esc(s.itinerary_id)}</span></a>` : ''}
        <a class="ab-btn ab-btn--brand ab-btn--sm" href="${esc(api.admin.sessions.exportURL(s.id))}" download>${icon('download')}<span>Download .txt</span></a>
      </div>
      <div class="ab-card ab-card--pad">
        <div class="ab-pagehead-row ab-pagehead-row--top">
          <div class="ab-stack-1">
            <p class="ab-eyebrow">${kindBadge(s.kind)} ${statusBadge(s.status)}</p>
            <div class="ab-sl-idrow">
              <h2 class="ab-mono">${esc(s.id)}</h2>
              <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-btn--icon" data-copy="${esc(s.id)}" title="Copy the session id" aria-label="Copy the session id">${icon('copy', 'ab-i--sm')}</button>
            </div>
            <p class="ab-body-sm ab-muted">Started ${esc(fmtDateTime(s.started_at))} · last activity ${esc(fmtDateTime(s.last_at))} · ${fmtNumber(s.steps || 0)} step(s) · ${fmtBytes(s.bytes)} stored</p>
          </div>
          <div class="ab-stack-2 ab-items-end">
            <span class="ab-badge ab-badge--outline">Principal: <span class="ab-mono">${esc(s.principal || '—')}</span></span>
            ${(s.supplier_codes || []).map((c) => `<span class="ab-badge ab-badge--info">${esc(c)}</span>`).join(' ')}
          </div>
        </div>
        ${summaryRows ? `<div class="ab-kv ab-mt-3">${summaryRows}</div>` : ''}
        ${links.length ? `<div class="ab-mt-3"><span class="ab-eyebrow">Bookings</span> ${links.map((l) =>
          `<a class="ab-badge ab-badge--${l.relation === 'created' ? 'success' : 'outline'} ab-mono" href="/admin/sessions?itinerary_id=${encodeURIComponent(l.itinerary_id)}" data-link>${esc(l.itinerary_id)} · ${esc(l.relation)}</a>`).join(' ')}</div>` : ''}
        ${s.file ? `<p class="ab-caption ab-muted ab-mt-3">Stored in <span class="ab-mono">${esc(s.file)}</span></p>` : ''}
      </div>
      ${noteCount ? `<div class="ab-btnrow">
        <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-notes-toggle aria-pressed="false">${icon('file-text', 'ab-i--sm')}<span>Show notes (${fmtNumber(noteCount)})</span></button>
        <span class="ab-caption ab-muted">Notes are the engine's own records between the calls (fan-out, selection, search run).</span>
      </div>` : ''}
      ${[...steps.keys()].sort((a, b) => a - b).map((n) => stepSection(n, steps.get(n))).join('')}
      ${!entries.length ? emptyState({ icon: 'activity', title: 'No entries', body: 'This session has a header but its entries are gone — its day file was retired before it was linked to a booking.' }) : ''}
    </div>`;

  wireDetail(host, s, rows, noteCount);
}

function wireDetail(host, s, rows, noteCount) {
  $$('tr[data-row]', host).forEach((tr) => {
    const row = rows[Number(tr.dataset.row)];
    if (!isOpenable(row)) return;
    tr.addEventListener('click', (e) => {
      if (e.target.closest('a') || (e.target.closest('button') && !e.target.closest('.ab-sl-open'))) return;
      // Selecting text in a row (an operation name, a URL) is not a click on it.
      if (!e.target.closest('.ab-sl-open') && String(window.getSelection ? window.getSelection() : '').length) return;
      if (row.type === 'note') {
        openOverlay({ title: `Note #${row.entry.seq} — ${row.entry.name}`, body: jsonView(row.entry.meta || {}), wide: true });
        return;
      }
      openExchange(s, row);
    });
  });
  const toggle = $('[data-notes-toggle]', host);
  if (!toggle) return;
  toggle.addEventListener('click', () => {
    const show = toggle.getAttribute('aria-pressed') !== 'true';
    toggle.setAttribute('aria-pressed', String(show));
    $('span', toggle).textContent = `${show ? 'Hide' : 'Show'} notes (${fmtNumber(noteCount)})`;
    $$('tr[data-note]', host).forEach((tr) => { tr.hidden = !show; });
    $$('tr[data-only-notes]', host).forEach((tr) => { tr.hidden = show; });
  });
}

function isOpenable(row) {
  if (!row) return false;
  return row.type !== 'note' || hasMeta(row.entry);
}

function hasMeta(e) {
  return Boolean(e && e.meta && Object.keys(e.meta).length);
}

/* --------------------------------------------------------------------------
   Rows: one per exchange (a request with its response), one per note.

   The log stores a call as two entries. Since 2026-12 a supplier call's two
   entries share meta.exchange (sessionlog.MetaExchange), and a response is
   paired with the request of the same id, exactly. Entries written before
   carry no id, only the order, the name, the supplier, the URL and the
   times; they are paired by time, and never with an entry that has an id. A
   step can hold several identical calls at once (tiered Juniper HotelAvail,
   a chunked fan-out), whose responses arrive in any order, so "the next
   response with the same name" is not enough. What the entries do carry: a
   request entry is stamped just before the call starts, and a response entry
   is stamped after it, with the call's duration. So a response's own start
   (its time minus its duration) is at or after its request's time, and is
   nearest to it. Responses are matched latest start first, each to the
   latest still unmatched request of the same call that was stamped no later
   than that start. That is exact while the time a response spends being read
   after its headers is shorter than the gap between two identical requests;
   identical calls launched within that gap cannot be told apart by any field
   the log stores.
   -------------------------------------------------------------------------- */

const RESPONSE_OF = { client_request: 'client_response', supplier_request: 'supplier_response' };
const REQUEST_OF = { client_response: 'client_request', supplier_response: 'supplier_request' };

/** Slack for clock rounding when comparing a request's time with a response's start. */
const PAIR_TOLERANCE_US = 2000;

/** An RFC 3339 time in microseconds since the epoch (the log stores nanoseconds; Date keeps ms). */
function atMicros(at) {
  const s = String(at || '');
  const ms = Date.parse(s.replace(/\.(\d{3})\d+/, '.$1'));
  if (Number.isNaN(ms)) return 0;
  const frac = /\.(\d+)/.exec(s);
  return ms * 1000 + (frac ? Number(`${frac[1]}000000`.slice(3, 6)) : 0);
}

/** The time a response's call started, from its own time and duration. */
function responseStart(e) {
  return atMicros(e.at) - (Number(e.duration_ms) || 0) * 1000;
}

/** Entries of one call share a step, a direction, a name, a supplier and an account... */
function callKey(e, requestKind) {
  return [e.step || 1, requestKind, e.name, e.supplier || '', (e.meta || {}).supplier_account || ''].join('\u0000');
}

/** ...and a URL, where both entries state one (a supplier call's response repeats its request's). */
function sameURL(request, response) {
  const a = (request.meta || {}).url;
  const b = (response.meta || {}).url;
  return !a || !b || a === b;
}

/** Map request seq -> its response entry. */
function pairResponses(entries) {
  const groups = new Map();
  const group = (key) => {
    if (!groups.has(key)) groups.set(key, { requests: [], responses: [] });
    return groups.get(key);
  };
  entries.forEach((e) => {
    if (RESPONSE_OF[e.kind]) group(callKey(e, e.kind)).requests.push(e);
    else if (REQUEST_OF[e.kind]) group(callKey(e, REQUEST_OF[e.kind])).responses.push(e);
  });
  const out = new Map();
  groups.forEach((g) => matchCalls(g.requests, g.responses, out));
  return out;
}

function exchangeOf(e) {
  return String((e.meta || {}).exchange || '');
}

function matchCalls(requests, responses, out) {
  const open = new Set(requests);
  const byExchange = new Map(requests.filter(exchangeOf).map((q) => [exchangeOf(q), q]));
  responses.filter(exchangeOf).forEach((resp) => {
    const q = byExchange.get(exchangeOf(resp));
    if (!q || !open.has(q) || q.seq >= resp.seq) return;
    open.delete(q);
    out.set(q.seq, resp);
  });
  requests.filter(exchangeOf).forEach((q) => open.delete(q));
  matchByTime([...open], responses.filter((r) => !exchangeOf(r)), out);
}

/** The pairing of entries written before the exchange id (see above). */
function matchByTime(requests, responses, out) {
  const open = new Set(requests);
  [...responses]
    .sort((a, b) => responseStart(b) - responseStart(a) || b.seq - a.seq)
    .forEach((resp) => {
      const before = requests.filter((q) => open.has(q) && q.seq < resp.seq && sameURL(q, resp));
      if (!before.length) return;
      const start = responseStart(resp);
      const fits = before.filter((q) => atMicros(q.at) <= start + PAIR_TOLERANCE_US);
      const pick = (fits.length ? fits : before).reduce((a, b) => (atMicros(b.at) >= atMicros(a.at) ? b : a));
      open.delete(pick);
      out.set(pick.seq, resp);
    });
}

/** Every entry as the rows the detail lists, in sequence order: an exchange
 *  sits where its request sits; a response no request claimed and a note are
 *  rows of their own. */
function sessionRows(entries) {
  const sorted = [...entries].sort((a, b) => a.seq - b.seq);
  const responseOf = pairResponses(sorted);
  const claimed = new Set([...responseOf.values()].map((r) => r.seq));
  const rows = [];
  sorted.forEach((e) => {
    const step = e.step || 1;
    if (RESPONSE_OF[e.kind]) rows.push({ type: 'exchange', step, request: e, response: responseOf.get(e.seq) || null });
    else if (REQUEST_OF[e.kind]) {
      if (!claimed.has(e.seq)) rows.push({ type: 'exchange', step, request: null, response: e });
    } else rows.push({ type: 'note', step, entry: e });
  });
  rows.forEach((r, i) => { r.id = i; });
  return rows;
}

function isSupplierExchange(x) {
  return (x.request || x.response).kind.startsWith('supplier_');
}

/**
 * The offer count a step's fan-out note gives a supplier's exchange. A
 * "fanout:<code>:offers" note counts what one provider fetch produced, and a
 * fetch can make several calls; the count is shown only where it belongs to
 * exactly one exchange: one such note and one exchange of that supplier in
 * the step.
 */
function offerCounts(stepRows) {
  const by = new Map();
  const slot = (code) => {
    if (!by.has(code)) by.set(code, { notes: [], exchanges: [] });
    return by.get(code);
  };
  stepRows.forEach((r) => {
    if (r.type === 'note') {
      const m = /^fanout:(.+):offers$/.exec(r.entry.name || '');
      if (m) slot(m[1]).notes.push(r.entry);
    } else if (isSupplierExchange(r)) {
      slot((r.request || r.response).supplier || '').exchanges.push(r);
    }
  });
  const out = new Map();
  by.forEach(({ notes, exchanges }) => {
    const count = notes.length === 1 ? Number((notes[0].meta || {}).offers_count) : NaN;
    if (exchanges.length === 1 && Number.isFinite(count)) out.set(exchanges[0], count);
  });
  return out;
}

/** The slowest supplier exchange of a step, when more than one has a duration.
 *  The client's exchange is left out: it spans the supplier calls it made. */
function slowestOf(exchanges) {
  const timed = exchanges.filter((x) => isSupplierExchange(x) && x.response && x.response.duration_ms > 0);
  if (timed.length < 2) return null;
  return timed.reduce((a, b) => (b.response.duration_ms > a.response.duration_ms ? b : a));
}

function stepSection(n, rows) {
  const exchanges = rows.filter((r) => r.type === 'exchange');
  const notes = rows.length - exchanges.length;
  const offers = offerCounts(rows);
  const slowest = slowestOf(exchanges);
  const caption = `${fmtNumber(exchanges.length)} exchange${exchanges.length === 1 ? '' : 's'}${notes ? ` · ${fmtNumber(notes)} note${notes === 1 ? '' : 's'}` : ''}`;
  return `
    <section data-step="${n}">
      ${sectionHead(`Step ${n}`, `<span class="ab-caption ab-muted">${caption}</span>`)}
      <div class="ab-tablewrap"><table class="ab-table ab-sl-table">
        <thead><tr>
          <th scope="col" class="ab-num">#</th><th scope="col">Time</th><th scope="col">Party</th><th scope="col">Operation</th>
          <th scope="col" class="ab-num">Status</th><th scope="col" class="ab-num">Duration</th><th scope="col" class="ab-num">Size (req / resp)</th>
          <th scope="col"><span class="ab-visually-hidden">Open</span></th>
        </tr></thead>
        <tbody>
          ${rows.map((r) => (r.type === 'note' ? noteRow(r) : exchangeRow(r, { offers: offers.get(r), slowest: r === slowest }))).join('')}
          ${exchanges.length ? '' : `<tr data-only-notes><td colspan="8" class="ab-caption ab-muted">No requests in this step, only ${fmtNumber(notes)} note${notes === 1 ? '' : 's'}.</td></tr>`}
        </tbody>
      </table></div>
    </section>`;
}

function isoTime(at) {
  const d = new Date(String(at || '').replace(/\.(\d{3})\d+/, '.$1'));
  return Number.isNaN(d.getTime()) ? '' : d.toISOString().slice(11, 23);
}

function httpStatusPill(status, error) {
  if (status) return `<span class="ab-status ab-status--${status >= 500 || error ? 'danger' : status >= 400 ? 'warning' : 'success'}">${status}</span>`;
  if (error) return '<span class="ab-status ab-status--danger">error</span>';
  return '<span class="ab-muted">—</span>';
}

function partyCell(e) {
  const client = e.kind.startsWith('client_');
  const account = (e.meta || {}).supplier_account;
  return `<td data-label="Party"><span class="ab-sl-party${client ? ' ab-sl-party--client' : ''}">${esc(client ? 'Client' : (e.supplier || 'Supplier'))}</span>
    ${account ? `<div class="ab-caption ab-muted">account <span class="ab-mono">${esc(String(account))}</span></div>` : ''}</td>`;
}

function sizeText(e) {
  return e && e.size > 0 ? fmtBytes(e.size) : '—';
}

/* --------------------------------------------------------------------------
   Short forms for the list. A supplier URL can carry kilobytes of query (a
   Rapid availability GET names every property), so the row shows host and
   path only, on one line, and counts the query's parameters; the full URL is
   in the exchange view alone. None of these throws on a malformed value.
   -------------------------------------------------------------------------- */

/** The longest a short form is, before CSS cuts it to the cell with an ellipsis. */
const SHORT_MAX = 160;

function clip(text) {
  const s = String(text || '');
  return s.length > SHORT_MAX ? `${s.slice(0, SHORT_MAX)}…` : s;
}

/** Host and path of a URL, and how many query parameters it carries. */
function urlParts(raw) {
  const s = String(raw || '');
  try {
    const u = new URL(s);
    let params = 0;
    u.searchParams.forEach(() => { params += 1; });
    return { target: clip(`${u.host}${u.pathname}`), params, query: u.search !== '' };
  } catch {
    // A relative or malformed URL: cut the query by hand.
  }
  const q = s.indexOf('?');
  const query = q >= 0 ? s.slice(q + 1) : '';
  return {
    target: clip((q >= 0 ? s.slice(0, q) : s).replace(/^[a-z][a-z0-9+.-]*:\/\//i, '')),
    params: query.split('&').filter(Boolean).length,
    query: q >= 0,
  };
}

/** A text with every URL query in it cut to "?…" (a Go error quotes its whole URL). */
function cutQueries(text) {
  return String(text || '').replace(/([\w/.-])\?[^\s"'<>]+/g, '$1?…');
}

/** The same, clipped for a one-line cell (an operation name, an error). */
function withoutQueries(text) {
  return clip(cutQueries(text));
}

/** The row's one-line URL: host and path, then a muted count of the query's parameters. */
function urlLine(url, method, name) {
  const p = urlParts(url);
  const verb = method && !String(name || '').startsWith(`${method} `) ? `${method} ` : '';
  const hint = p.params
    ? `<span class="ab-sl-qhint">?… ${fmtNumber(p.params)} param${p.params === 1 ? '' : 's'}</span>`
    : p.query ? '<span class="ab-sl-qhint">?…</span>' : '';
  return `<div class="ab-caption ab-muted ab-sl-url" data-url><span class="ab-sl-urltext ab-mono">${esc(verb + p.target)}</span>${hint}</div>`;
}

function exchangeRow(x, { offers, slowest }) {
  const { request, response } = x;
  const anchor = request || response;
  const meta = (response && response.meta) || {};
  const party = anchor.kind.startsWith('client_') ? 'Client' : (anchor.supplier || 'Supplier');
  const url = (request && request.meta && request.meta.url) || meta.url;
  const status = response ? httpStatusPill(response.status, meta.error) : '<span class="ab-status ab-status--warning">no response</span>';
  const ms = response && response.duration_ms ? response.duration_ms : 0;
  const truncated = (request && request.truncated) || (response && response.truncated);
  const name = withoutQueries(anchor.name);
  const method = (request && request.meta && request.meta.method) || meta.method || '';
  return `<tr class="is-clickable ab-sl-row" data-row="${x.id}">
    <td class="ab-num" data-label="#">${anchor.seq}${request && response ? `<div class="ab-caption ab-muted">resp #${response.seq}</div>` : ''}</td>
    <td data-label="Time"><span class="ab-mono">${esc(isoTime(anchor.at))}</span></td>
    ${partyCell(anchor)}
    <td data-label="Operation" class="ab-td-strong ab-sl-op">
      <div class="ab-sl-opline"><button type="button" class="ab-sl-open" aria-label="${esc(`Open exchange ${anchor.seq}: ${party} ${name}`)}">${esc(name)}</button>${truncated ? '<span class="ab-badge ab-badge--warning">truncated</span>' : ''}</div>
      ${request ? '' : '<div class="ab-caption ab-muted">No request entry was recorded for this response.</div>'}
      ${meta.error ? `<div class="ab-caption ab-muted ab-sl-oneline" title="${esc(withoutQueries(meta.error))}">${esc(withoutQueries(meta.error))}</div>` : ''}
      ${url ? urlLine(url, method, anchor.name) : ''}
      ${offers !== undefined ? `<div class="ab-caption ab-muted" data-offers>${fmtNumber(offers)} offer${offers === 1 ? '' : 's'}</div>` : ''}</td>
    <td class="ab-num" data-label="Status">${status}</td>
    <td class="ab-num${slowest ? ' ab-sl-slowest' : ''}" data-label="Duration">${ms ? `${fmtNumber(ms)} ms` : '<span class="ab-muted">—</span>'}${slowest ? '<div class="ab-caption">slowest</div>' : ''}</td>
    <td class="ab-num" data-label="Size (req / resp)">${sizeText(request)} / ${sizeText(response)}</td>
    <td class="ab-sl-chev" aria-hidden="true">${icon('chevron-right', 'ab-i--sm')}</td>
  </tr>`;
}

function noteRow(r) {
  const e = r.entry;
  const meta = e.meta || {};
  const openable = hasMeta(e);
  return `<tr class="ab-sl-note${openable ? ' is-clickable' : ''}" data-row="${r.id}" data-note hidden>
    <td class="ab-num" data-label="#">${e.seq}</td>
    <td data-label="Time"><span class="ab-mono">${esc(isoTime(e.at))}</span></td>
    <td data-label="Party"><span class="ab-sl-party ab-sl-party--note">Note</span></td>
    <td data-label="Operation" class="ab-sl-op">${openable
      ? `<button type="button" class="ab-sl-open" aria-label="${esc(`Open note ${e.seq}: ${withoutQueries(e.name)}`)}">${esc(withoutQueries(e.name))}</button>`
      : `<span class="ab-sl-oneline">${esc(withoutQueries(e.name))}</span>`}
      ${meta.error ? `<div class="ab-caption ab-muted ab-sl-oneline">${esc(withoutQueries(meta.error))}</div>` : ''}</td>
    <td class="ab-num" data-label="Status">${meta.error ? '<span class="ab-status ab-status--danger">error</span>' : '<span class="ab-muted">—</span>'}</td>
    <td class="ab-num" data-label="Duration">${meta.duration_ms ? `${fmtNumber(meta.duration_ms)} ms` : '<span class="ab-muted">—</span>'}</td>
    <td class="ab-num" data-label="Size (req / resp)"><span class="ab-muted">—</span></td>
    <td class="ab-sl-chev" aria-hidden="true">${openable ? icon('chevron-right', 'ab-i--sm') : ''}</td>
  </tr>`;
}

/* ==========================================================================
   The exchange view: one request with its response -- method and URL, every
   header as stored, the body pretty-printed, and a cURL line that reproduces
   the call. Each part copies (and a body also downloads) the ORIGINAL stored
   text, never the pretty-printed rendering. Credentials were cut at write
   time, so the cURL carries "[REDACTED]" where a key would be: it documents
   the call, it does not replay it.
   ========================================================================== */

/** The absolute URL of a request entry: the supplier URL as stored, or the client path on our host. */
function requestURL(e) {
  const m = e.meta || {};
  if (m.url) return String(m.url);
  const host = m.host ? `https://${m.host}` : window.location.origin;
  const path = m.path || e.name.replace(/^[A-Z]+ /, '');
  return `${host}${path}${m.query ? `?${m.query}` : ''}`;
}

function headerTable(headers) {
  const keys = Object.keys(headers || {}).sort();
  if (!keys.length) return '<p class="ab-caption ab-muted">No headers stored.</p>';
  return `<div class="ab-tablewrap"><table class="ab-table ab-table--dense"><tbody>${keys
    .map((k) => `<tr><td class="ab-td-strong ab-mono ab-nowrap">${esc(k)}</td><td class="ab-mono" style="word-break:break-all;white-space:pre-wrap">${esc(String(headers[k]))}</td></tr>`)
    .join('')}</tbody></table></div>`;
}

/** Headers as HTTP lines, the form a copy gives. */
function headerText(headers) {
  return Object.keys(headers || {}).sort().map((k) => `${k}: ${headers[k]}`).join('\n');
}

function renderBody(body, contentType, entry) {
  if (!body) return '<p class="ab-caption ab-muted">No body.</p>';
  const ct = String(contentType || '').toLowerCase();
  const note = `<p class="ab-caption ab-muted">${esc(ct || 'unknown content type')} · ${fmtBytes(body.length)}${entry && entry.truncated ? ' · <strong>truncated at the storage limit</strong>' : ''}</p>`;
  if (ct.includes('json') || /^\s*[[{]/.test(body)) return note + jsonView(body, { maxHeight: '50vh' });
  return `${note}<pre class="ab-json" style="max-height:50vh">${esc(prettyXML(body))}</pre>`;
}

/** Single-quote for a POSIX shell. */
function shq(v) {
  return `'${String(v).replace(/'/g, `'\\''`)}'`;
}

function curlFor(request, body) {
  const m = request.meta || {};
  const method = m.method || request.name.split(' ')[0] || 'GET';
  const lines = [`curl -X ${method} ${shq(requestURL(request))}`];
  const headers = m.request_headers || {};
  Object.keys(headers).sort().forEach((k) => {
    if (/^(content-length|accept-encoding|host|connection)$/i.test(k)) return;
    lines.push(`  -H ${shq(`${k}: ${headers[k]}`)}`);
  });
  if (body) lines.push(`  --data-binary ${shq(body)}`);
  return lines.join(' \\\n');
}

/** The file extension of a stored body, from its content type. */
function bodyExtension(contentType) {
  const ct = String(contentType || '').toLowerCase();
  if (ct.includes('json')) return '.json';
  if (ct.includes('xml')) return '.xml';
  return '.txt';
}

/** Save text as a file, client side: the body is already in the page. */
function downloadText(text, contentType, name) {
  const url = URL.createObjectURL(new Blob([text], { type: contentType || 'text/plain' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.hidden = true;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** A part's heading with its controls on the right. */
function partHead(label, controls = '') {
  return `<div class="ab-sl-parthead"><p class="ab-eyebrow">${esc(label)}</p>${controls ? `<div class="ab-btnrow">${controls}</div>` : ''}</div>`;
}

function copyControl(rawID, what) {
  return `<button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-copy-target="${rawID}" data-copy-exact aria-label="Copy the ${esc(what)}">${icon('copy', 'ab-i--sm')}<span>Copy</span></button>`;
}

/**
 * Builds the overlay's parts. Every copyable text goes into `raw` (element id
 * -> original text), written into hidden elements as textContent after the
 * markup is in place, so the copy delegation reads the stored text exactly.
 */
function exchangeParts(session) {
  const raw = new Map();
  const downloads = {};
  const rawID = (seq, part) => `sl-raw-${seq}-${part}`;
  const holder = (id, text) => {
    raw.set(id, text);
    return `<pre hidden id="${id}"></pre>`;
  };
  const bodyControls = (e, body, side) => {
    if (!body) return '';
    const id = rawID(e.seq, `${side}-body`);
    downloads[side] = { text: body, type: e.content_type, name: `${session.id}-${e.seq}-${side}${bodyExtension(e.content_type)}` };
    return `${e.truncated ? '<span class="ab-badge ab-badge--warning" title="The stored body was cut at the storage limit; copy and download give the stored part.">truncated</span>' : ''}
      ${copyControl(id, `${side} body`)}
      <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-download="${side}" aria-label="Download the ${side} body">${icon('download', 'ab-i--sm')}<span>Download</span></button>
      ${holder(id, body)}`;
  };
  const headersBlock = (e, headers, side) => {
    const id = rawID(e.seq, `${side}-headers`);
    const keys = Object.keys(headers || {});
    return `${partHead('Headers', keys.length ? `${copyControl(id, `${side} headers`)}${holder(id, headerText(headers))}` : '')}
      ${headerTable(headers)}`;
  };
  return { raw, downloads, rawID, holder, bodyControls, headersBlock };
}

/*
 * The two blocks of the exchange view. Request and response each sit in a
 * block of their own with a header bar that names it (label, direction arrow
 * and accent: solid indigo going out, solid teal coming back, no status
 * hue) and carries its key facts, so the boundary reads at a glance and the header stays in view while a long
 * body scrolls under it. A missing side is a block of its own, in a third,
 * dashed style.
 */
function blockHead(side, label, iconKey, facts, meta) {
  return `<header class="ab-sl-blockhead">
      <span class="ab-sl-blocklabel" id="sl-block-${side}">${icon(iconKey, 'ab-i--sm')}<span>${esc(label)}</span></span>
      <span class="ab-sl-blockfacts">${facts}</span>
      ${meta ? `<span class="ab-sl-blockmeta">${meta}</span>` : ''}
    </header>`;
}

function missingBlock(side, label, text) {
  return `<section class="ab-sl-block ab-sl-block--none" aria-labelledby="sl-block-${side}" data-block="${side}">
      ${blockHead(side, label, 'alert-triangle', '', '')}
      <div class="ab-sl-blockbody"><p class="ab-body-sm">${esc(text)}</p></div>
    </section>`;
}

function requestSection(request, reqBody, parts) {
  const m = request.meta || {};
  const urlID = parts.rawID(request.seq, 'url');
  const method = m.method || request.name.split(' ')[0];
  const target = urlParts(requestURL(request)).target;
  const facts = `<strong class="ab-sl-method ab-mono">${esc(method)}</strong><span class="ab-sl-target ab-mono">${esc(target)}</span>`;
  const meta = `#${request.seq} · ${esc(isoTime(request.at))}${request.size > 0 ? ` · ${fmtBytes(request.size)}` : ''}`;
  return `
    <section class="ab-sl-block ab-sl-block--request" aria-labelledby="sl-block-request" data-block="request">
      ${blockHead('request', 'Request', 'arrow-right', facts, meta)}
      <div class="ab-sl-blockbody ab-stack-3">
        ${partHead('URL', `${copyControl(urlID, 'request URL')}${parts.holder(urlID, requestURL(request))}`)}
        <p class="ab-mono ab-sl-fullurl"><strong>${esc(method)}</strong> ${esc(requestURL(request))}</p>
        ${parts.headersBlock(request, m.request_headers, 'request')}
        ${partHead('Payload', parts.bodyControls(request, reqBody, 'request'))}
        ${renderBody(reqBody, request.content_type, request)}
      </div>
    </section>`;
}

/** The response block. A Go error quotes its whole URL: its query is cut, it is in the request block. */
function responseSection(response, respBody, parts) {
  const m = response.meta || {};
  const variant = response.status >= 500 || m.error ? 'danger' : response.status >= 400 ? 'warning' : response.status ? 'success' : 'neutral';
  const facts = `<span class="ab-status ab-status--${variant}" data-http-status>${response.status ? `HTTP ${response.status}` : 'no HTTP status'}</span>`
    + `${response.duration_ms ? `<span class="ab-sl-fact">${icon('clock', 'ab-i--sm')}${fmtNumber(response.duration_ms)} ms</span>` : ''}`
    + `${response.size > 0 ? `<span class="ab-sl-fact">${fmtBytes(response.size)}</span>` : ''}`;
  return `
    <section class="ab-sl-block ab-sl-block--response" aria-labelledby="sl-block-response" data-block="response">
      ${blockHead('response', 'Response', 'arrow-left', facts, `#${response.seq} · ${esc(isoTime(response.at))}`)}
      <div class="ab-sl-blockbody ab-stack-3">
        ${m.error ? `<p class="ab-body-sm ab-sl-error">${icon('alert-circle', 'ab-i--sm')}<span>${esc(cutQueries(m.error))}</span></p>` : ''}
        ${parts.headersBlock(response, m.response_headers, 'response')}
        ${partHead('Body', parts.bodyControls(response, respBody, 'response'))}
        ${renderBody(respBody, response.content_type, response)}
      </div>
    </section>`;
}

async function openExchange(session, x) {
  const { request, response } = x;
  const anchor = request || response;
  const container = document.createElement('div');
  container.className = 'ab-stack-6';
  container.innerHTML = skeletonLines(10);
  const title = `${anchor.supplier ? `${anchor.supplier} · ` : 'Client · '}${withoutQueries(anchor.name)}`;
  openOverlay({ title, body: container, wide: true });

  const load = async (e) => {
    if (!e || !(e.size > 0)) return '';
    const res = await api.admin.sessions.body(session.id, e.seq);
    return res.body || '';
  };
  try {
    const [reqBody, respBody] = await Promise.all([load(request), load(response)]);
    const parts = exchangeParts(session);
    const curlID = `curl-${anchor.seq}`;
    container.innerHTML = `
      ${request ? requestSection(request, reqBody, parts) : missingBlock('request', 'No request', 'No request entry was recorded for this response.')}
      ${response ? responseSection(response, respBody, parts)
        : missingBlock('response', 'No response', `No response was recorded for this request${request.kind === 'supplier_request' ? ': the call did not complete' : ''}.`)}
      <div class="ab-btnrow">
        <a class="ab-btn ab-btn--outline ab-btn--sm" href="${esc(api.admin.sessions.exportURL(session.id, [request, response].filter(Boolean).map((e) => e.seq)))}" download>${icon('download')}<span>Download this exchange (.txt)</span></a>
        <a class="ab-btn ab-btn--ghost ab-btn--sm" href="${esc(api.admin.sessions.exportURL(session.id))}" download>${icon('download')}<span>Whole session</span></a>
      </div>
      ${request ? `
      <section class="ab-stack-3">
        <div class="ab-codebar"><span>cURL (credentials redacted)</span>
          <button type="button" class="ab-copybtn" data-copy-target="${curlID}">${icon('copy', 'ab-i--sm')}<span>Copy</span></button></div>
        <pre class="ab-json" id="${curlID}" style="max-height:40vh">${esc(curlFor(request, reqBody))}</pre>
      </section>` : ''}`;
    parts.raw.forEach((text, id) => {
      const el = container.querySelector(`#${id}`);
      if (el) el.textContent = text;
    });
    container.addEventListener('click', (e) => {
      const btn = e.target.closest('[data-download]');
      const d = btn && parts.downloads[btn.dataset.download];
      if (d) downloadText(d.text, d.type, d.name);
    });
  } catch (err) {
    container.innerHTML = errorState(err);
  }
}

/** Indent an XML string for reading; a body that is not XML comes back as is. */
function prettyXML(text) {
  if (!/^\s*</.test(text) || text.length > 2 * 1024 * 1024) return text;
  let out = '';
  let depth = 0;
  const tokens = text.replace(/>\s+</g, '><').split(/(?=<)|(?<=>)/g);
  tokens.forEach((tok) => {
    if (!tok) return;
    if (/^<\//.test(tok)) depth = Math.max(0, depth - 1);
    const isTag = tok.startsWith('<');
    out += isTag ? `${'  '.repeat(depth)}${tok}\n` : `${'  '.repeat(depth)}${tok.trim()}\n`;
    if (isTag && !/^<\//.test(tok) && !/\/>$/.test(tok) && !/^<\?/.test(tok) && !/^<!/.test(tok)) depth += 1;
  });
  return out;
}
