/* Finance -> Reports (/finance?view=reports&from=&to=&by=&agency=&status=):
   a period's bookings and money per agency of the caller's subtree, every
   agency's balance with its parent, and the same bookings as a CSV or Excel
   file. The period is the booking date by default, or the check-in date
   (by=checkin). The filters live in the URL, so a reload or a shared link
   shows the same report.

   Money here is a sum, not a price: it may carry cents, so it is shown with
   fmtMoneyExact, one line per currency -- bookings in different currencies
   are never added together. */

import { t, currentLang } from './i18n.js';
import {
  api, esc, icon, fmtDay, fmtNumber, fmtMoneyExact, fmtMoney2, agencyOptions, treeOrder, isoDay, parseDay, localError,
  showFormError, clearFormError, BOOKING_STATUSES, reportExportURL,
} from './core.js';
import { subtree } from './agency-cache.js';
import { apiBadgeHTML } from './api-channel.js';

const DAY = /^\d{4}-\d{2}-\d{2}$/;

/** The two views of /finance, as tabs (links: each view has its own URL). */
export function financeTabsHTML(active) {
  const tab = (view, href, ic, key) => `<a class="r-tab${active === view ? ' is-active' : ''}" href="${href}" data-link${
    active === view ? ' aria-current="page"' : ''}>${icon(ic, 'r-i--sm')}<span>${esc(t(key))}</span></a>`;
  return `<nav class="r-tabs" aria-label="${esc(t('finance.views'))}">${
    tab('ledger', '/finance', 'wallet', 'finance.tabLedger')}${tab('reports', '/finance?view=reports', 'pie-chart', 'finance.tabReports')}</nav>`;
}

// ---------------------------------------------------------------------------
// The period
// ---------------------------------------------------------------------------

/** The quick periods, as [from, to] local calendar days. */
function presets(now = new Date()) {
  const y = now.getFullYear();
  const m = now.getMonth();
  return {
    month: [isoDay(new Date(y, m, 1)), isoDay(new Date(y, m + 1, 0))],
    lastMonth: [isoDay(new Date(y, m - 1, 1)), isoDay(new Date(y, m, 0))],
    year: [isoDay(new Date(y, 0, 1)), isoDay(new Date(y, 11, 31))],
  };
}
const PRESET_KEYS = { month: 'reports.thisMonth', lastMonth: 'reports.lastMonth', year: 'reports.thisYear' };

function readFilter() {
  const q = new URLSearchParams(location.search);
  const def = presets().month;
  const day = (k, d) => (DAY.test(q.get(k) || '') && parseDay(q.get(k)) ? q.get(k) : d);
  return {
    from: day('from', def[0]),
    to: day('to', def[1]),
    byCheckin: q.get('by') === 'checkin',
    agency: /^\d+$/.test(q.get('agency') || '') ? q.get('agency') : '',
    status: BOOKING_STATUSES.includes(q.get('status')) ? q.get('status') : '',
  };
}

function toURL(f) {
  const q = new URLSearchParams({ view: 'reports', from: f.from, to: f.to });
  if (f.byCheckin) q.set('by', 'checkin');
  if (f.agency) q.set('agency', f.agency);
  if (f.status) q.set('status', f.status);
  return `/finance?${q}`;
}

/** The filter as the server names it (summary and export take the same). */
function serverFilter(f) {
  return { from: f.from, to: f.to, by: f.byCheckin ? 'checkin' : '', agency_id: f.agency, status: f.status };
}

// ---------------------------------------------------------------------------
// The screen
// ---------------------------------------------------------------------------

export async function render(ctx) {
  const f = readFilter();
  const [agencies, data] = await Promise.all([subtree(ctx), api.reportSummary(serverFilter(f))]);
  if (!ctx.alive()) return t('reports.title');

  const rows = ordered(data.agencies || [], agencies);
  const balances = ordered(data.balances || [], agencies);
  const any = rows.some((r) => r.bookings > 0);
  const canExport = ctx.can('export');
  const p = presets();
  const picked = Object.keys(p).find((k) => p[k][0] === f.from && p[k][1] === f.to) || '';
  const statusOpts = [['', t('bookings.allStatuses')], ...BOOKING_STATUSES.map((s) => [s, t('bstatus.' + s)])]
    .map(([v, l]) => `<option value="${v}"${v === f.status ? ' selected' : ''}>${esc(l)}</option>`).join('');
  const lang = currentLang();
  const sf = serverFilter(f);

  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <header class="r-page-head"><div>
      <h1>${esc(t('finance.title'))}</h1>
      <p class="r-muted">${esc(t('reports.intro'))}</p>
    </div></header>
    ${financeTabsHTML('reports')}
    <form class="r-card r-report-filter" role="search" novalidate data-filter>
      <div data-error></div>
      <div class="r-report-picks" role="group" aria-label="${esc(t('reports.quickPeriod'))}">
        ${Object.keys(p).map((k) => `<button type="button" class="r-chip r-chip--btn" data-pick="${k}" aria-pressed="${k === picked}">${
          esc(t(PRESET_KEYS[k]))}</button>`).join('')}
      </div>
      <div class="r-report-fields">
        <div class="r-field"><label for="rp-from">${esc(t('reports.from'))}</label>
          <input class="r-input" id="rp-from" name="from" type="date" value="${esc(f.from)}" required></div>
        <div class="r-field"><label for="rp-to">${esc(t('reports.to'))}</label>
          <input class="r-input" id="rp-to" name="to" type="date" value="${esc(f.to)}" required></div>
        <fieldset class="r-field r-report-basis"><legend>${esc(t('reports.basis'))}</legend>
          <div class="r-seg">
            <label><input type="radio" name="by" value=""${f.byCheckin ? '' : ' checked'}><span>${esc(t('reports.byBooking'))}</span></label>
            <label><input type="radio" name="by" value="checkin"${f.byCheckin ? ' checked' : ''}><span>${esc(t('reports.byCheckin'))}</span></label>
          </div></fieldset>
        ${agencies.length > 1 ? `<div class="r-field"><label for="rp-agency">${esc(t('bookings.agency'))}</label>
          <select class="r-input" id="rp-agency" name="agency"><option value="">${esc(t('bookings.allAgencies'))}</option>${agencyOptions(agencies, f.agency)}</select></div>` : ''}
        <div class="r-field"><label for="rp-status">${esc(t('bookings.status'))}</label>
          <select class="r-input" id="rp-status" name="status">${statusOpts}</select></div>
        <div class="r-report-apply">
          <button type="submit" class="r-btn r-btn--primary">${icon('filter')}<span>${esc(t('bookings.apply'))}</span></button>
        </div>
      </div>
      <p class="r-report-period r-num">${icon('calendar', 'r-i--sm')}<span>${esc(t(f.byCheckin ? 'reports.periodCheckin' : 'reports.periodBooking', {
        from: fmtDay(f.from), to: fmtDay(f.to) }))}</span></p>
    </form>
    ${data.truncated ? `<div class="r-alert r-alert--warning" role="status">${icon('alert-triangle')}
      <div><strong>${esc(t('reports.truncatedTitle'))}</strong><p class="r-alert-detail">${esc(t('reports.truncated'))}</p></div></div>` : ''}
    <section class="r-stack" aria-labelledby="rp-sum-title">
      <div class="r-section-head">
        <h2 class="r-section-title" id="rp-sum-title">${esc(t('reports.summary'))}</h2>
        ${canExport ? `<div class="r-export" role="group" aria-label="${esc(t('reports.export'))}">
          <a class="r-btn r-btn--outline r-btn--sm" data-export="csv" href="${esc(reportExportURL(sf, 'csv', lang))}" download>${icon('download', 'r-i--sm')}<span>${esc(t('reports.exportCsv'))}</span></a>
          <a class="r-btn r-btn--outline r-btn--sm" data-export="xlsx" href="${esc(reportExportURL(sf, 'xlsx', lang))}" download>${icon('download', 'r-i--sm')}<span>${esc(t('reports.exportXlsx'))}</span></a>
        </div>` : ''}
      </div>
      ${any ? summaryTableHTML(rows) : `<div class="r-card r-empty">${icon('pie-chart', 'r-i--xl')}<h2>${esc(t('reports.none'))}</h2>
        <p>${esc(t('reports.noneHint'))}</p></div>`}
      <p class="r-hint">${esc(t('reports.costHint'))}</p>
    </section>${data.api ? apiReportHTML(data.api) : ''}
    ${balances.length ? `<section class="r-stack" aria-labelledby="rp-bal-title">
      <h2 class="r-section-title" id="rp-bal-title">${esc(t('reports.balances'))}</h2>
      ${balancesTableHTML(balances)}
      <p class="r-hint">${esc(t('reports.balanceHint'))}</p>
    </section>` : ''}
  </section>`;

  const form = ctx.main.querySelector('[data-filter]');
  const read = () => {
    const v = (n) => (form.elements[n] ? String(form.elements[n].value || '').trim() : '');
    return { from: v('from'), to: v('to'), byCheckin: v('by') === 'checkin', agency: v('agency'), status: v('status') };
  };
  const apply = (next) => {
    clearFormError(form);
    if (!parseDay(next.from)) return showFormError(form, localError('reports.fromInvalid', 'from'));
    if (!parseDay(next.to)) return showFormError(form, localError('reports.toInvalid', 'to'));
    if (next.to < next.from) return showFormError(form, localError('reports.orderInvalid', 'to'));
    ctx.navigate(toURL(next), { replace: true });
  };
  form.addEventListener('submit', (e) => { e.preventDefault(); apply(read()); });
  form.addEventListener('change', (e) => {
    if (e.target.tagName === 'SELECT' || e.target.name === 'by') apply(read());
  });
  form.querySelector('.r-report-picks').addEventListener('click', (e) => {
    const b = e.target.closest('[data-pick]');
    if (!b) return;
    const [from, to] = presets()[b.dataset.pick];
    apply({ ...read(), from, to });
  });
  return t('reports.title');
}

/** Rows in tree order when the subtree is known (each parent followed by its
    children); the server's own order otherwise. */
function ordered(rows, agencies) {
  if (!agencies || !agencies.length) return rows;
  const rank = new Map(treeOrder(agencies).map((a, i) => [a.id, i]));
  return [...rows].sort((a, b) => (rank.get(a.agency_id) ?? 1e9) - (rank.get(b.agency_id) ?? 1e9));
}

function nameCell(r, label) {
  const depth = Math.max(0, Number(r.depth) || 0);
  return `<td data-label="${esc(label)}" class="r-report-agency"><span class="r-indent" style="--depth:${depth}">${
    depth ? `<span class="r-indent-mark" aria-hidden="true">└</span>` : ''}<strong class="r-break">${esc(r.name)}</strong></span></td>`;
}

/** One line per currency. */
function moneyLines(totals, field) {
  const list = (totals || []).filter((x) => x && x.currency);
  if (!list.length) return '—';
  return `<span class="r-lines">${list.map((x) => `<span>${esc(fmtMoneyExact(x[field], x.currency))}</span>`).join('')}</span>`;
}

/** The period across every row: counts added, money per currency. */
function grandTotal(rows) {
  const out = { bookings: 0, confirmed: 0, on_request: 0, cancelled: 0, by_card: 0, totals: [] };
  const byCur = new Map();
  for (const r of rows) {
    for (const k of ['bookings', 'confirmed', 'on_request', 'cancelled', 'by_card']) out[k] += Number(r[k]) || 0;
    for (const x of r.totals || []) {
      const acc = byCur.get(x.currency) || { currency: x.currency, sale: 0, cost: 0, refund: 0 };
      acc.sale += Number(x.sale) || 0;
      acc.cost += Number(x.cost) || 0;
      acc.refund += Number(x.refund) || 0;
      byCur.set(x.currency, acc);
    }
  }
  out.totals = [...byCur.values()]; // in order of first appearance, like the rows
  return out;
}

const COUNT_COLS = [
  ['bookings', 'reports.bookings'], ['confirmed', 'reports.confirmed'], ['on_request', 'reports.onRequest'],
  ['cancelled', 'reports.cancelled'], ['by_card', 'reports.byCard'],
];
const MONEY_COLS = [['sale', 'reports.sale'], ['cost', 'reports.cost'], ['refund', 'reports.refund']];

function summaryTableHTML(rows) {
  const cells = (r) => `${COUNT_COLS.map(([k, key]) => `<td data-label="${esc(t(key))}" class="r-num r-right">${esc(fmtNumber(r[k] || 0))}</td>`).join('')}
    ${MONEY_COLS.map(([k, key]) => `<td data-label="${esc(t(key))}" class="r-num r-right">${moneyLines(r.totals, k)}</td>`).join('')}`;
  const total = grandTotal(rows);
  return `<div class="r-card r-card--flush r-table-wrap"><table class="r-table r-report-table">
    <thead><tr><th scope="col">${esc(t('reports.agency'))}</th>
      ${[...COUNT_COLS, ...MONEY_COLS].map(([, key]) => `<th scope="col" class="r-right">${esc(t(key))}</th>`).join('')}</tr></thead>
    <tbody>${rows.map((r) => `<tr${r.bookings ? '' : ' class="is-muted"'}>${nameCell(r, t('reports.agency'))}${cells(r)}</tr>`).join('')}</tbody>
    ${rows.length > 1 ? `<tfoot><tr><td data-label="${esc(t('reports.agency'))}"><strong>${esc(t('reports.total'))}</strong></td>${cells(total)}</tr></tfoot>` : ''}
  </table></div>`;
}

/** Where an agency stands with its parent: outstanding > 0 is owed to the
    parent (credit bookings less payments), < 0 is owed BY the parent (the
    agency's margins on card-paid bookings). */
function positionHTML(outstanding) {
  const n = Number(outstanding) || 0;
  if (n > 0.004) return `<span class="r-pill r-pill--warning">${esc(t('reports.owesParent'))}</span>`;
  if (n < -0.004) return `<span class="r-pill r-pill--success">${esc(t('reports.isOwed'))}</span>`;
  return `<span class="r-pill r-pill--neutral">${esc(t('reports.settled'))}</span>`;
}

function balancesTableHTML(rows) {
  return `<div class="r-card r-card--flush r-table-wrap"><table class="r-table r-report-table">
    <thead><tr><th scope="col">${esc(t('reports.agency'))}</th>
      <th scope="col" class="r-right">${esc(t('finance.limit'))}</th>
      <th scope="col" class="r-right">${esc(t('finance.outstanding'))}</th>
      <th scope="col">${esc(t('reports.position'))}</th>
      <th scope="col" class="r-right">${esc(t('finance.available'))}</th></tr></thead>
    <tbody>${rows.map((b) => {
      const out = Number(b.outstanding) || 0;
      const limit = Number(b.credit_limit) || 0;
      const low = !b.unlimited && limit > 0 && Number(b.available) <= 0;
      // A root whose credit is an unlimited linked client's: no limit, nothing to run out of.
      const money = (v) => (b.unlimited ? t('credit.unlimited') : fmtMoneyExact(v, b.credit_currency));
      return `<tr>${nameCell(b, t('reports.agency'))}
        <td data-label="${esc(t('finance.limit'))}" class="r-num r-right">${esc(money(limit))}</td>
        <td data-label="${esc(t('finance.outstanding'))}" class="r-num r-right"><strong class="${out > 0.004 ? 'r-amt-owe' : out < -0.004 ? 'r-amt-credit' : 'r-muted'}">${
          esc(fmtMoneyExact(Math.abs(out), b.credit_currency))}</strong></td>
        <td data-label="${esc(t('reports.position'))}">${positionHTML(out)}</td>
        <td data-label="${esc(t('finance.available'))}" class="r-num r-right"><span class="${low ? 'r-amt-low' : ''}">${esc(money(b.available))}</span></td>
      </tr>`;
    }).join('')}</tbody></table></div>`;
}

/** The linked API client's bookings of the same period and status (contract
    §4.13 "API bookings"): counts and, per currency, the amount owed -- the
    API price of the confirmed and on-request bookings. There is no sale or
    margin for an API booking. Present only when the server sends the api
    block (a principal who may see API bookings, no other agency named). */
function apiReportHTML(a) {
  const cols = [['bookings', 'reports.bookings'], ['confirmed', 'reports.confirmed'], ['on_request', 'reports.onRequest'], ['cancelled', 'reports.cancelled']];
  return `
    <section class="r-stack" aria-labelledby="rp-api-title" data-report-api>
      <h2 class="r-section-title r-report-api-title" id="rp-api-title"><span>${esc(t('apiBookings.reportTitle'))}</span>${apiBadgeHTML()}</h2>
      <div class="r-card r-card--flush r-table-wrap"><table class="r-table r-report-table">
        <thead><tr>${cols.map(([, key]) => `<th scope="col" class="r-right">${esc(t(key))}</th>`).join('')}
          <th scope="col" class="r-right">${esc(t('apiBookings.owed'))}</th></tr></thead>
        <tbody><tr>${cols.map(([k, key]) => `<td data-label="${esc(t(key))}" class="r-num r-right">${esc(fmtNumber(a[k] || 0))}</td>`).join('')}
          <td data-label="${esc(t('apiBookings.owed'))}" class="r-num r-right" data-api-totals>${apiTotalsHTML(a.totals)}</td></tr></tbody>
      </table></div>
      <p class="r-hint">${esc(t('apiBookings.reportHint'))}</p>
    </section>`;
}

/** One line per currency, to the cent (an API price is a partner price). */
function apiTotalsHTML(totals) {
  const list = (totals || []).filter((x) => x && x.currency);
  if (!list.length) return '—';
  return `<span class="r-lines">${list.map((x) => `<span>${esc(fmtMoney2(x.active_total, x.currency))}</span>`).join('')}</span>`;
}
