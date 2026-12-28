/* Bookings (/bookings): the agency's bookings and its sub-agencies', newest
   first. The filters live in the URL (?q=&status=&from=&to=&agency=&page=), so
   a reload or the back button returns the same list. A role that sees only
   its own bookings gets exactly those -- the server filters, not this file. */

import { t, currentLang } from './i18n.js';
import {
  api, bookingsExportURL, esc, icon, fmtDay, fmtDate, fmtMoney, fmtMoney2, fmtNumber, agencyOptions, bookingStatusPill, BOOKING_STATUSES,
} from './core.js';
import { nightsText } from './search-ui.js';
import { subtree } from './agency-cache.js';
import { apiBookingsAvailable, channelTabsHTML, wireChannelTabs } from './api-channel.js';

const PAGE = 50;
function readFilter() {
  const q = new URLSearchParams(location.search);
  const page = Math.max(1, parseInt(q.get('page'), 10) || 1);
  return {
    q: (q.get('q') || '').trim(),
    status: [...BOOKING_STATUSES].includes(q.get('status')) ? q.get('status') : '',
    from: /^\d{4}-\d{2}-\d{2}$/.test(q.get('from') || '') ? q.get('from') : '',
    to: /^\d{4}-\d{2}-\d{2}$/.test(q.get('to') || '') ? q.get('to') : '',
    agency: /^\d+$/.test(q.get('agency') || '') ? q.get('agency') : '',
    page,
  };
}

function toURL(f) {
  const q = new URLSearchParams();
  for (const k of ['q', 'status', 'from', 'to', 'agency']) if (f[k]) q.set(k, f[k]);
  if (f.page > 1) q.set('page', String(f.page));
  const s = q.toString();
  return s ? `/bookings?${s}` : '/bookings';
}

export async function render(ctx) {
  const f = readFilter();
  const [agencies, data] = await Promise.all([
    subtree(ctx),
    api.bookings({
      q: f.q, status: f.status, from: f.from, to: f.to, agency_id: f.agency, limit: PAGE, offset: (f.page - 1) * PAGE,
    }),
  ]);
  if (!ctx.alive()) return t('nav.bookings');
  const rows = data.bookings || [];
  const total = data.total || 0;
  // The agency column only when some row is a sub-agency's.
  const showAgency = rows.some((b) => !b.own_agency);
  const filtered = !!(f.q || f.status || f.from || f.to || f.agency);
  // The Retail | API choice, only for a principal who may see API bookings;
  // for everyone else '' -- the page is exactly what it always was.
  const channels = apiBookingsAvailable(ctx.me) ? `${channelTabsHTML('retail')}\n    ` : '';
  const statusOpts = [['', t('bookings.allStatuses')], ...BOOKING_STATUSES.map((s) => [s, t('bstatus.' + s)])]
    .map(([v, l]) => `<option value="${v}"${v === f.status ? ' selected' : ''}>${esc(l)}</option>`).join('');

  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <header class="r-page-head"><div>
      <h1>${esc(t('bookings.title'))}</h1>
      <p class="r-muted">${esc(t(ctx.can('view_all_bookings') ? 'bookings.intro' : 'bookings.introOwn'))}</p>
    </div>
    ${ctx.can('search') ? `<a class="r-btn r-btn--outline" href="/search" data-link>${icon('search')}<span>${esc(t('bookings.newBooking'))}</span></a>` : ''}
    </header>
    ${channels}<form class="r-card r-filterbar" role="search" data-filter>
      <div class="r-field r-filterbar-q"><label for="b-q">${esc(t('bookings.search'))}</label>
        <input class="r-input" id="b-q" name="q" type="search" value="${esc(f.q)}" placeholder="${esc(t('bookings.searchPlaceholder'))}" autocomplete="off"></div>
      <div class="r-field"><label for="b-status">${esc(t('bookings.status'))}</label>
        <select class="r-input" id="b-status" name="status">${statusOpts}</select></div>
      <div class="r-field"><label for="b-from">${esc(t('bookings.checkinFrom'))}</label>
        <input class="r-input" id="b-from" name="from" type="date" value="${esc(f.from)}"></div>
      <div class="r-field"><label for="b-to">${esc(t('bookings.checkinTo'))}</label>
        <input class="r-input" id="b-to" name="to" type="date" value="${esc(f.to)}"></div>
      ${agencies.length > 1 ? `<div class="r-field"><label for="b-agency">${esc(t('bookings.agency'))}</label>
        <select class="r-input" id="b-agency" name="agency"><option value="">${esc(t('bookings.allAgencies'))}</option>${agencyOptions(agencies, f.agency)}</select></div>` : ''}
      <div class="r-filterbar-actions">
        <button type="submit" class="r-btn r-btn--primary">${icon('filter')}<span>${esc(t('bookings.apply'))}</span></button>
        ${filtered ? `<a class="r-btn r-btn--ghost" href="/bookings" data-link>${esc(t('filter.clear'))}</a>` : ''}
      </div>
    </form>
    ${rows.length ? `<div class="r-card r-card--flush"><table class="r-table r-table--click">
      <thead><tr>
        <th scope="col">${esc(t('bookings.reference'))}</th><th scope="col">${esc(t('bookings.hotel'))}</th>
        <th scope="col">${esc(t('bookings.guest'))}</th><th scope="col">${esc(t('bookings.checkin'))}</th>
        <th scope="col">${esc(t('bookings.nights'))}</th><th scope="col">${esc(t('bookings.status'))}</th>
        ${showAgency ? `<th scope="col">${esc(t('bookings.agency'))}</th>` : ''}
        <th scope="col" class="r-right">${esc(t('bookings.total'))}</th><th scope="col">${esc(t('bookings.created'))}</th>
      </tr></thead>
      <tbody>${rows.map((b) => rowHTML(b, showAgency)).join('')}</tbody></table></div>
      ${exportHTML(ctx, f, total)}
      ${pagerHTML(f, total, rows.length)}`
    : `<div class="r-card r-empty">${icon('calendar', 'r-i--xl')}<h2>${esc(t(filtered ? 'bookings.noneFiltered' : 'bookings.none'))}</h2>
        <p>${esc(t(filtered ? 'bookings.noneFilteredHint' : 'bookings.noneHint'))}</p>
        ${filtered ? `<a class="r-btn r-btn--outline" href="/bookings" data-link>${esc(t('filter.clear'))}</a>` : ''}</div>`}
  </section>`;

  if (channels) wireChannelTabs(ctx, 'retail');
  const form = ctx.main.querySelector('[data-filter]');
  const apply = () => {
    const v = (n) => (form.elements[n] ? form.elements[n].value.trim() : '');
    ctx.navigate(toURL({ q: v('q'), status: v('status'), from: v('from'), to: v('to'), agency: v('agency'), page: 1 }), { replace: true });
  };
  form.addEventListener('submit', (e) => { e.preventDefault(); apply(); });
  form.addEventListener('change', (e) => { if (e.target.tagName === 'SELECT') apply(); });

  // A whole row opens the booking; the reference cell is the real link (for
  // the keyboard and for "open in a new tab").
  ctx.main.querySelector('tbody')?.addEventListener('click', (e) => {
    if (e.target.closest('a')) return;
    const tr = e.target.closest('tr[data-id]');
    if (tr) ctx.navigate(`/bookings/${encodeURIComponent(tr.dataset.id)}`);
  });
  ctx.main.querySelector('[data-pager]')?.addEventListener('click', (e) => {
    const b = e.target.closest('[data-page]');
    if (!b) return;
    ctx.navigate(toURL({ ...f, page: Number(b.dataset.page) }));
    window.scrollTo(0, 0);
  });
  return t('nav.bookings');
}

/** CSV / Excel of the list as filtered right now (all pages), for roles that
    may export; the server applies the list's own visibility rules. */
function exportHTML(ctx, f, total) {
  if (!ctx.can('export')) return '';
  const filter = { q: f.q, status: f.status, from: f.from, to: f.to, agency_id: f.agency };
  const lang = currentLang();
  const link = (fmt, key) => `<a class="r-btn r-btn--outline r-btn--sm" data-export="${fmt}" href="${esc(bookingsExportURL(filter, fmt, lang))}" download>${icon('download', 'r-i--sm')}<span>${esc(t(key))}</span></a>`;
  return `<div class="r-export-bar"><span class="r-muted">${esc(t('bookings.exportHint', { total: fmtNumber(total) }))}</span>
    ${link('csv', 'bookings.exportCsv')}${link('xlsx', 'bookings.exportXlsx')}</div>`;
}

/** Whether finance's invoice has reached a booking: issued, or still to come
    for a live (confirmed) booking. Nothing for any other status. */
function invoiceBadge(b) {
  if (b.invoice && b.invoice.has_file) {
    return ` <span class="r-pill r-pill--success" data-invoice="issued" title="${esc(b.invoice.invoice_number)}">${esc(t('bookings.invoiceIssued'))}</span>`;
  }
  return b.status === 'confirmed'
    ? ` <span class="r-pill r-pill--neutral" data-invoice="pending">${esc(t('bookings.invoicePending'))}</span>` : '';
}

function rowHTML(b, showAgency) {
  // A booking the supplier never confirmed has no itinerary: our own number opens it.
  const ref = b.itinerary_id || `#${b.id}`;
  const guest = [b.guest_first_name, b.guest_last_name].filter(Boolean).join(' ');
  return `<tr data-id="${esc(b.id)}">
    <td data-label="${esc(t('bookings.reference'))}"><a class="r-link r-mono" href="/bookings/${esc(b.id)}" data-link>${esc(ref)}</a></td>
    <td data-label="${esc(t('bookings.hotel'))}" class="r-cell-hotel"><strong class="r-break">${esc(b.hotel_name)}</strong></td>
    <td data-label="${esc(t('bookings.guest'))}" class="r-break">${esc(guest || '—')}</td>
    <td data-label="${esc(t('bookings.checkin'))}" class="r-num">${esc(fmtDay(b.checkin))}</td>
    <td data-label="${esc(t('bookings.nights'))}" class="r-num">${esc(nightsText(b.nights))}</td>
    <td data-label="${esc(t('bookings.status'))}"><span class="r-cell-pills">${bookingStatusPill(b.status, b.confirming)}${partlyBadge(b)}${invoiceBadge(b)}</span></td>
    ${showAgency ? `<td data-label="${esc(t('bookings.agency'))}" class="r-break">${b.own_agency
      ? `<span class="r-muted">${esc(t('bookings.ownAgency'))}</span>` : esc(b.agency_name)}</td>` : ''}
    <td data-label="${esc(t('bookings.total'))}" class="r-num r-right"><span class="r-paytotal">${payMethodHTML(b)}${totalHTML(b)}</span></td>
    <td data-label="${esc(t('bookings.created'))}" class="r-num">${esc(fmtDate(b.created_at))}</td>
  </tr>`;
}

/** A booking with some rooms cancelled and the others still booked. */
function partlyBadge(b) {
  return b.partially_cancelled
    ? ` <span class="r-pill r-pill--warning" data-partly>${esc(t('booking.partlyCancelled'))}</span>` : '';
}

/** The total the row shows: the sale total, or -- once some rooms are
    cancelled -- what the rooms still booked cost, over the booked total. The
    exports keep their columns. */
function totalHTML(b) {
  if (!b.partially_cancelled || b.active_sale_total == null) return `<strong>${esc(fmtMoney(b.sale_total, b.currency))}</strong>`;
  return `<span class="r-total-stack"><strong data-active-total>${esc(fmtMoney2(b.active_sale_total, b.currency))}</strong>
    <small class="r-muted r-total-booked">${esc(t('bookings.totalBooked', { total: fmtMoney2(b.sale_total, b.currency) }))}</small></span>`;
}

/** A small mark for how the booking was paid: the customer's card(s) or the
    agency's credit. The text is there for screen readers and the tooltip. */
function payMethodHTML(b) {
  const card = b.payment_method === 'card';
  const label = card ? t('bookings.paidCard') : t('bookings.paidCredit');
  return `<span class="r-paymark${card ? ' is-card' : ''}" title="${esc(label)}">${icon(card ? 'credit-card' : 'wallet', 'r-i--sm')}<span class="r-sr">${esc(label)}</span></span>`;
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
