/* API bookings list (/bookings?channel=api): the bookings the linked API
   client made with its API key, read-only, beside the agency's own list
   (page-bookings.js, the "Retail" choice). app.js routes here only when /me
   carries api_bookings.available; anyone else gets the retail list.

   The filters are the server's (contract §4.13 "API bookings"): status, a
   check-in range, and EXACT matches on the itinerary id, the client's own
   reference and the guest e-mail -- there is no free-text search. They live in
   the URL (?channel=api&status=&from=&to=&itinerary_id=&client_reference=
   &email=&sort=&page=), so a reload or the back button returns the same list.

   Figures are the API's: its price and currency to the cent, its own
   cancellation deadline, no retail buffer, no sale, cost or margin. */

import { t } from './i18n.js';
import { api, esc, icon, fmtDay, fmtMoney2, fmtNumber } from './core.js';
import { nightsText } from './search-ui.js';
import {
  apiHasLiveKey, apiStatusHTML, apiBadgeHTML, apiDeadlineText, channelTabsHTML, wireChannelTabs,
} from './api-channel.js';

const PAGE = 50;
export const API_STATUSES = ['confirmed', 'on_request', 'cancelled'];
export const API_SORTS = ['created_desc', 'created_asc', 'checkin_asc'];
const DAY = /^\d{4}-\d{2}-\d{2}$/;
const TEXT_FILTERS = ['itinerary_id', 'client_reference', 'email'];

function readFilter() {
  const q = new URLSearchParams(location.search);
  const f = {
    status: API_STATUSES.includes(q.get('status')) ? q.get('status') : '',
    from: DAY.test(q.get('from') || '') ? q.get('from') : '',
    to: DAY.test(q.get('to') || '') ? q.get('to') : '',
    sort: API_SORTS.includes(q.get('sort')) ? q.get('sort') : '',
    page: Math.max(1, parseInt(q.get('page'), 10) || 1),
  };
  for (const k of TEXT_FILTERS) f[k] = (q.get(k) || '').trim().slice(0, 254);
  return f;
}

function toURL(f) {
  const q = new URLSearchParams({ channel: 'api' });
  for (const k of ['status', 'from', 'to', ...TEXT_FILTERS, 'sort']) if (f[k]) q.set(k, f[k]);
  if (f.page > 1) q.set('page', String(f.page));
  return `/bookings?${q}`;
}

export async function render(ctx) {
  const f = readFilter();
  const data = await api.apiBookings({
    status: f.status, from: f.from, to: f.to, itinerary_id: f.itinerary_id, client_reference: f.client_reference,
    email: f.email, sort: f.sort, limit: PAGE, offset: (f.page - 1) * PAGE,
  });
  if (!ctx.alive()) return t('nav.bookings');
  const rows = data.bookings || [];
  const total = data.total || 0;
  const filtered = !!(f.status || f.from || f.to || f.itinerary_id || f.client_reference || f.email);
  const opts = (values, selected, label, allKey) => [...(allKey ? [['', t(allKey)]] : []), ...values.map((v) => [v, label(v)])]
    .map(([v, l]) => `<option value="${esc(v)}"${v === selected ? ' selected' : ''}>${esc(l)}</option>`).join('');
  const text = (name, key, type) => `<div class="r-field"><label for="ab-${name}">${esc(t(key))}</label>
    <input class="r-input" id="ab-${name}" name="${name}" type="${type}" value="${esc(f[name])}" maxlength="254" autocomplete="off" spellcheck="false"></div>`;

  ctx.main.innerHTML = `<section class="r-page r-page--wide r-api-list">
    <header class="r-page-head"><div>
      <h1>${esc(t('bookings.title'))}</h1>
      <p class="r-muted">${esc(t('apiBookings.intro'))}</p>
    </div></header>
    ${channelTabsHTML('api')}
    <p class="r-note" data-api-readonly>${icon('info', 'r-i--sm')}<span>${esc(t('apiBookings.listNote'))}</span></p>
    <form class="r-card r-report-filter" role="search" novalidate data-filter>
      <div class="r-report-fields">
        <div class="r-field"><label for="ab-status">${esc(t('bookings.status'))}</label>
          <select class="r-input" id="ab-status" name="status">${opts(API_STATUSES, f.status, (s) => t('bstatus.' + s), 'bookings.allStatuses')}</select></div>
        <div class="r-field"><label for="ab-from">${esc(t('bookings.checkinFrom'))}</label>
          <input class="r-input" id="ab-from" name="from" type="date" value="${esc(f.from)}"></div>
        <div class="r-field"><label for="ab-to">${esc(t('bookings.checkinTo'))}</label>
          <input class="r-input" id="ab-to" name="to" type="date" value="${esc(f.to)}"></div>
        <div class="r-field"><label for="ab-sort">${esc(t('apiBookings.sort'))}</label>
          <select class="r-input" id="ab-sort" name="sort">${opts(API_SORTS, f.sort || 'created_desc', (s) => t('apiBookings.sort_' + s))}</select></div>
        ${text('itinerary_id', 'apiBookings.filterItinerary', 'search')}
        ${text('client_reference', 'apiBookings.filterClientRef', 'search')}
        ${text('email', 'apiBookings.filterEmail', 'email')}
        <div class="r-report-apply r-filterbar-actions">
          <button type="submit" class="r-btn r-btn--primary">${icon('filter')}<span>${esc(t('bookings.apply'))}</span></button>
          ${filtered ? `<a class="r-btn r-btn--ghost" href="/bookings?channel=api" data-link>${esc(t('filter.clear'))}</a>` : ''}
        </div>
      </div>
      <p class="r-hint">${esc(t('apiBookings.exactHint'))}</p>
    </form>
    ${rows.length ? `<div class="r-card r-card--flush"><table class="r-table r-table--click r-api-table">
      <thead><tr>
        <th scope="col" class="r-api-c-id">${esc(t('apiBookings.itinerary'))}<span class="r-api-ref-inline"> / ${esc(t('apiBookings.clientRef'))}</span></th>
        <th scope="col" class="r-api-ref-cell">${esc(t('apiBookings.clientRef'))}</th>
        <th scope="col" class="r-api-c-hotel">${esc(t('bookings.hotel'))}</th><th scope="col" class="r-api-c-stay">${esc(t('apiBookings.dates'))}</th>
        <th scope="col" class="r-right r-api-c-rooms">${esc(t('apiBookings.rooms'))}</th><th scope="col" class="r-api-c-status">${esc(t('bookings.status'))}</th>
        <th scope="col" class="r-right r-api-c-price">${esc(t('apiBookings.price'))}</th><th scope="col" class="r-api-c-deadline">${esc(t('apiBookings.deadline'))}</th>
      </tr></thead>
      <tbody>${rows.map(rowHTML).join('')}</tbody></table></div>
      ${exportNoteHTML(ctx)}
      ${pagerHTML(f, total, rows.length)}`
    : emptyHTML(ctx, filtered)}
  </section>`;

  wireChannelTabs(ctx, 'api');
  const form = ctx.main.querySelector('[data-filter]');
  const apply = () => {
    const v = (n) => (form.elements[n] ? form.elements[n].value.trim() : '');
    const next = { status: v('status'), from: v('from'), to: v('to'), sort: v('sort') === 'created_desc' ? '' : v('sort'), page: 1 };
    for (const k of TEXT_FILTERS) next[k] = v(k);
    ctx.navigate(toURL(next), { replace: true });
  };
  form.addEventListener('submit', (e) => { e.preventDefault(); apply(); });
  form.addEventListener('change', (e) => { if (e.target.tagName === 'SELECT') apply(); });

  // A whole row opens the booking; the itinerary cell is the real link.
  ctx.main.querySelector('tbody')?.addEventListener('click', (e) => {
    if (e.target.closest('a')) return;
    const tr = e.target.closest('tr[data-itinerary]');
    if (tr) ctx.navigate(apiBookingHref(tr.dataset.itinerary));
  });
  ctx.main.querySelector('[data-pager]')?.addEventListener('click', (e) => {
    const b = e.target.closest('[data-page]');
    if (!b) return;
    ctx.navigate(toURL({ ...f, page: Number(b.dataset.page) }));
    window.scrollTo(0, 0);
  });
  return `${t('apiBookings.channelApi')} · ${t('nav.bookings')}`;
}

/** The SPA path of one API booking. */
export function apiBookingHref(itineraryId) {
  return `/api-bookings/${encodeURIComponent(itineraryId)}`;
}

/** Why the list is empty: a test key stores nothing; a filter matched
    nothing (they are exact); or no API booking was made yet. */
function emptyHTML(ctx, filtered) {
  let key = filtered ? 'apiBookings.noneFiltered' : 'apiBookings.none';
  if (!apiHasLiveKey(ctx.me)) key = 'apiBookings.testKey';
  return `<div class="r-card r-empty" data-api-empty="${key.split('.')[1]}">${icon(key === 'apiBookings.testKey' ? 'key' : 'code', 'r-i--xl')}
    <h2>${esc(t(key))}</h2><p>${esc(t(key + 'Hint'))}</p></div>`;
}

/** The bookings export of Finance -> Reports carries the API bookings (its
    Channel column says which is which); the list's own retail export does
    not, so the API choice points there instead of offering a file. */
function exportNoteHTML(ctx) {
  if (!ctx.can('export')) return '';
  return `<p class="r-note r-api-export" data-api-export>${icon('download', 'r-i--sm')}<span>${esc(t('apiBookings.exportNote'))}${
    ctx.can('view_finance') ? ` <a class="r-link" href="/finance?view=reports" data-link>${esc(t('apiBookings.exportLink'))}</a>` : ''}</span></p>`;
}

function rowHTML(b) {
  const guest = [b.guest_first_name, b.guest_last_name].filter(Boolean).join(' ');
  const deadline = apiDeadlineText(b);
  return `<tr data-itinerary="${esc(b.itinerary_id)}">
    <td data-label="${esc(t('apiBookings.itinerary'))}" class="r-api-idcell"><span class="r-api-hotel"><a class="r-link r-mono r-api-id" href="${esc(apiBookingHref(b.itinerary_id))}" data-link>${esc(b.itinerary_id)}</a>${
      b.client_reference ? `<small class="r-mono r-muted r-break r-api-ref-inline">${esc(b.client_reference)}</small>` : ''}</span></td>
    <td data-label="${esc(t('apiBookings.clientRef'))}" class="r-break r-api-ref-cell">${b.client_reference ? `<span class="r-mono">${esc(b.client_reference)}</span>` : '<span class="r-muted">—</span>'}</td>
    <td data-label="${esc(t('bookings.hotel'))}" class="r-cell-hotel"><span class="r-api-hotel"><strong class="r-break">${esc(b.hotel_name)}</strong>${
      guest ? `<small class="r-muted r-break">${esc(guest)}</small>` : ''}</span></td>
    <td data-label="${esc(t('apiBookings.dates'))}" class="r-num"><span class="r-api-hotel"><span><span class="r-nowrap">${esc(fmtDay(b.checkin))} –</span> <span class="r-nowrap">${esc(fmtDay(b.checkout))}</span></span>
      <small class="r-muted">${esc(nightsText(b.nights))}</small></span></td>
    <td data-label="${esc(t('apiBookings.rooms'))}" class="r-num r-right">${roomsCellHTML(b)}</td>
    <td data-label="${esc(t('bookings.status'))}"><span class="r-cell-pills">${apiBadgeHTML()} ${apiStatusHTML(b)}</span></td>
    <td data-label="${esc(t('apiBookings.price'))}" class="r-num r-right">${priceHTML(b)}</td>
    <td data-label="${esc(t('apiBookings.deadline'))}" class="r-num">${deadline ? esc(deadline) : '<span class="r-muted">—</span>'}</td>
  </tr>`;
}

/** "2", or "1 of 2 booked" once some rooms are cancelled. */
export function roomsText(b) {
  const n = Number(b.room_count) || (b.rooms || []).length || 1;
  if (b.partially_cancelled && b.active_room_count != null) return t('apiBookings.roomsActive', { active: fmtNumber(b.active_room_count), n: fmtNumber(n) });
  return fmtNumber(n);
}

/** The rooms cell: "2 of 3 booked" on a phone card; at desktop width the
    narrow column shows "2 / 3" over "Booked" (CSS picks one; the other is
    display:none, so a screen reader reads one). */
function roomsCellHTML(b) {
  if (!b.partially_cancelled || b.active_room_count == null) return esc(roomsText(b));
  const n = Number(b.room_count) || (b.rooms || []).length || 1;
  return `<span class="r-api-rooms-long">${esc(roomsText(b))}</span><span class="r-total-stack r-api-rooms-short" title="${esc(roomsText(b))}"><strong>${
    esc(fmtNumber(b.active_room_count))} / ${esc(fmtNumber(n))}</strong><small class="r-muted">${esc(t('bookingRooms.statusLive'))}</small></span>`;
}

/** The API price; once some rooms are cancelled, what is still booked over
    the booked total. */
function priceHTML(b) {
  if (!b.partially_cancelled || b.active_total_amount == null) return `<strong>${esc(fmtMoney2(b.total_amount, b.currency))}</strong>`;
  return `<span class="r-total-stack"><strong data-active-total>${esc(fmtMoney2(b.active_total_amount, b.currency))}</strong>
    <small class="r-muted r-total-booked">${esc(t('bookings.totalBooked', { total: fmtMoney2(b.total_amount, b.currency) }))}</small></span>`;
}

function pagerHTML(f, total, shown) {
  const first = (f.page - 1) * PAGE + 1;
  const last = first + shown - 1;
  const pages = Math.max(1, Math.ceil(total / PAGE));
  return `<nav class="r-pager" data-pager aria-label="${esc(t('pager.label'))}">
    <span class="r-muted r-num">${esc(t('pager.range', { first: fmtNumber(first), last: fmtNumber(last), total: fmtNumber(total) }))}</span>
    <span class="r-pager-btns">
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-page="${f.page - 1}"${f.page <= 1 ? ' disabled' : ''}>${icon('chevron-left')}<span>${esc(t('pager.prev'))}</span></button>
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-page="${f.page + 1}"${f.page >= pages ? ' disabled' : ''}><span>${esc(t('pager.next'))}</span>${icon('chevron-right')}</button>
    </span></nav>`;
}
