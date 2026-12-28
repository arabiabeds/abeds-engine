/* ============================================================================
   pages-bookings.js — bookings list, booking detail, hotel messaging
   ----------------------------------------------------------------------------
   /bookings            list with server-side filters and sort
   /bookings/:itinerary real route (not a modal), deep-linkable on a cold load:
                        itinerary, price breakdown, guest, HCN, cancellation
                        quote, property notifications, and the messaging screen.
   ========================================================================== */

import {
  $, $$, api, esc, icon, node, fill, fmtNumber, fmtMoney, moneyParts, fmtDate, fmtDateRange,
  fmtDateTime, fmtRelative, nightsBetween, plural, humanize, sectionHead, pageHead, skeletonLines,
  partySize, fmtParty, bookingPassengerRows, bookingAdults, bookingChildrenAges,
  isRoomCancelled, isPartlyCancelled, emptyState, errorState, alertStrip, statusPill, dataStrip, openOverlay, toast,
  announce, MSG_CATEGORIES, rateTermsHTML, bedTypeKV, BED_NOTE, refundBadge,
} from './core.js';
import { navigate } from './router.js';

/* ==========================================================================
   Bookings list
   ========================================================================== */

const LIST_SORTS = [
  ['created_desc', 'Newest first'],
  ['created_asc', 'Oldest first'],
  ['checkin_asc', 'Check-in soonest'],
];
const STATUSES = ['CONFIRMED', 'PENDING', 'CANCELLED'];

export async function pageBookings(ctx) {
  const q = ctx.query;
  const filters = {
    status: q.status || '',
    itinerary_id: q.itinerary_id || '',
    email: q.email || '',
    checkin_from: q.checkin_from || '',
    checkin_to: q.checkin_to || '',
    sort: LIST_SORTS.some(([v]) => v === q.sort) ? q.sort : 'created_desc',
  };

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${pageHead('Bookings', {
        lead: 'Every itinerary created through this portal or the partner API.',
        actions: `<a class="ab-btn ab-btn--accent" href="/">${icon('plus')}<span>New search</span></a>`,
      })}

      <form class="ab-card ab-card--pad" id="bk-filters" novalidate>
        <div class="ab-searchgrid ab-searchgrid--3col">
          <div class="ab-field">
            <label for="bf-status">Status</label>
            <select class="ab-select" id="bf-status" name="status">
              <option value="">Any status</option>
              ${STATUSES.map((s) => `<option value="${s}"${filters.status === s ? ' selected' : ''}>${esc(humanize(s))}</option>`).join('')}
            </select>
          </div>
          <div class="ab-field">
            <label for="bf-itin">Itinerary id</label>
            <div class="ab-inputwrap">
              ${icon('hash')}
              <input class="ab-input ab-mono" id="bf-itin" name="itinerary_id" type="search" placeholder="10123456789" value="${esc(filters.itinerary_id)}">
            </div>
          </div>
          <div class="ab-field">
            <label for="bf-from">Check-in from</label>
            <input class="ab-input ab-num" id="bf-from" name="checkin_from" type="date" value="${esc(filters.checkin_from)}">
          </div>
          <div class="ab-field">
            <label for="bf-to">Check-in to</label>
            <input class="ab-input ab-num" id="bf-to" name="checkin_to" type="date" value="${esc(filters.checkin_to)}">
          </div>
          <div class="ab-field">
            <label for="bf-sort">Order</label>
            <select class="ab-select" id="bf-sort" name="sort">
              ${LIST_SORTS.map(([v, l]) => `<option value="${v}"${filters.sort === v ? ' selected' : ''}>${esc(l)}</option>`).join('')}
            </select>
          </div>
          <div class="ab-field ab-searchsubmit">
            <span class="ab-field-label" aria-hidden="true">&nbsp;</span>
            <div class="ab-btnrow">
              <button type="submit" class="ab-btn ab-btn--brand ab-grow">${icon('filter')}<span>Apply</span></button>
              <button type="reset" class="ab-btn ab-btn--ghost" data-clear>${icon('rotate-ccw')}<span class="ab-hide-sm">Clear</span></button>
            </div>
          </div>
        </div>
      </form>

      <section>
        ${sectionHead('Results', '<span id="bk-count"></span>')}
        <div id="bk-list"></div>
      </section>
    </div>`;

  const form = $('#bk-filters', ctx.view);
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const next = {};
    new FormData(form).forEach((v, k) => {
      if (String(v).trim()) next[k] = String(v).trim();
    });
    navigate(`/bookings${new URLSearchParams(next).toString() ? `?${new URLSearchParams(next)}` : ''}`);
  });
  $('[data-clear]', form).addEventListener('click', (e) => {
    e.preventDefault();
    navigate('/bookings');
  });

  await loadBookingList(ctx, filters);
}

async function loadBookingList(ctx, filters) {
  const host = $('#bk-list', ctx.view);
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(6, ['100%', '88%', '94%', '76%', '90%', '64%'])}</div>`;
  try {
    const query = { limit: 100, sort: filters.sort };
    ['status', 'itinerary_id', 'email', 'checkin_from', 'checkin_to'].forEach((k) => {
      if (filters[k]) query[k] = filters[k];
    });
    const res = await api.bookings(query);
    if (ctx.isStale()) return;
    const list = res.bookings || [];
    const count = $('#bk-count', ctx.view);
    if (count) count.textContent = `${fmtNumber(res.returned || list.length)} of ${fmtNumber(res.total || list.length)}`;
    announce(`${list.length} bookings listed.`);

    if (!list.length) {
      host.innerHTML = emptyState({
        icon: 'receipt',
        title: 'No bookings match',
        body: 'Nothing here with those filters. Clear them, or search availability and book a refundable rate.',
        action: `<a class="ab-btn ab-btn--outline" href="/">${icon('search')}<span>Search availability</span></a>`,
      });
      return;
    }

    host.innerHTML = `
      <div class="ab-card ab-bk-table">
        <div class="ab-tablewrap"><table class="ab-table">
          <thead><tr>
            <th scope="col">Itinerary</th><th scope="col">Property</th><th scope="col">Guest</th>
            <th scope="col">Stay</th><th scope="col" class="ab-num">Nights</th>
            <th scope="col">Status</th><th scope="col" class="ab-num">Total</th><th scope="col"></th>
          </tr></thead>
          <tbody>${list.map(bookingTableRow).join('')}</tbody>
        </table></div>
      </div>
      <div class="ab-bk-cards ab-rows">${list.map(bookingCard).join('')}</div>`;

    // Whole-row click is a convenience; the itinerary link is the real control.
    $$('tr[data-href]', host).forEach((tr) => {
      tr.classList.add('is-clickable');
      tr.addEventListener('click', (e) => {
        if (e.target.closest('a,button')) return;
        navigate(tr.dataset.href);
      });
    });
  } catch (err) {
    if (ctx.isStale()) return;
    host.innerHTML = errorState(err, { retryLabel: 'Reload bookings' });
    $('[data-retry]', host).addEventListener('click', () => loadBookingList(ctx, filters));
  }
}

function bookingTableRow(b) {
  const href = `/bookings/${encodeURIComponent(b.itinerary_id)}`;
  const guest = b.guest || {};
  return `<tr data-href="${esc(href)}">
    <td><a class="ab-plainlink ab-mono" href="${esc(href)}">${esc(b.itinerary_id)}</a></td>
    <td class="ab-td-strong">${esc(b.property_name || b.property_id)}<br><span class="ab-caption">${esc(b.room_name || '')}</span></td>
    <td class="ab-nowrap">${esc([guest.first_name, guest.last_name].filter(Boolean).join(' ') || '—')}</td>
    <td class="ab-nowrap">${esc(fmtDateRange(b.checkin_date, b.checkout_date))}</td>
    <td class="ab-num">${esc(String(b.nights || nightsBetween(b.checkin_date, b.checkout_date)))}</td>
    <td><span class="ab-inline" style="gap:var(--space-1)">${statusPill(b.status)}<span class="ab-badge ab-badge--info" style="font-size:11px">${icon('shield', 'ab-i--xs')}Simulated</span></span></td>
    <td class="ab-num">${esc(fmtMoney(b.total_amount, b.currency))}</td>
    <td><a class="ab-btn ab-btn--ghost ab-btn--icon ab-btn--sm" href="${esc(href)}" aria-label="Open itinerary ${esc(b.itinerary_id)}">${icon('chevron-right')}</a></td>
  </tr>`;
}

function bookingCard(b) {
  const href = `/bookings/${encodeURIComponent(b.itinerary_id)}`;
  const price = moneyParts(b.total_amount, b.currency);
  return `<article class="ab-row ab-row--stacked">
    <div class="ab-row-body">
      <div class="ab-row-meta">
        <span class="ab-mono">${esc(b.itinerary_id)}</span>${statusPill(b.status)}<span class="ab-badge ab-badge--info" style="font-size:11px">${icon('shield', 'ab-i--xs')}Simulated</span>
      </div>
      <h3 class="ab-row-title"><a href="${esc(href)}">${esc(b.property_name || b.property_id)}</a></h3>
      <p class="ab-caption">${icon('bed', 'ab-i--sm')} ${esc(b.room_name || 'Room')}</p>
      <p class="ab-caption ab-num">${icon('calendar', 'ab-i--sm')} ${esc(fmtDateRange(b.checkin_date, b.checkout_date))} · ${esc(
    plural(b.nights || nightsBetween(b.checkin_date, b.checkout_date), 'night')
  )}</p>
    </div>
    <div class="ab-row-side">
      <div>
        <p class="ab-caption">Total</p>
        <p class="ab-row-price"><span class="ab-row-price-cur">${esc(price.code)}</span>${esc(price.figure)}</p>
      </div>
      <a class="ab-btn ab-btn--brand ab-btn--block" href="${esc(href)}">${icon('arrow-right')}<span>Open itinerary</span></a>
    </div>
  </article>`;
}

/* ==========================================================================
   Booking detail
   ========================================================================== */

export async function pageBookingDetail(ctx) {
  const itinerary = ctx.params[0];
  let poller = null;

  ctx.view.innerHTML = `<div class="ab-stack-4">
    <a class="ab-btn ab-btn--ghost ab-btn--sm" href="/bookings">${icon('arrow-left')}<span>All bookings</span></a>
    <div class="ab-card ab-card--pad">${skeletonLines(3, ['40%', '72%', '56%'])}</div>
    <div class="ab-card ab-card--pad">${skeletonLines(5)}</div>
  </div>`;

  let booking;
  try {
    const res = await api.booking(itinerary);
    booking = res && res.booking ? res.booking : res;
  } catch (err) {
    if (ctx.isStale()) return;
    ctx.view.innerHTML = `<div class="ab-stack-4">
      <a class="ab-btn ab-btn--ghost ab-btn--sm" href="/bookings">${icon('arrow-left')}<span>All bookings</span></a>
      ${errorState(err, { retryLabel: 'Try loading it again' })}
    </div>`;
    $('[data-retry]', ctx.view).addEventListener('click', () => navigate(location.pathname));
    return;
  }
  if (ctx.isStale()) return;

  document.title = `Itinerary ${itinerary} — arabiabeds`;
  renderBooking(ctx, booking);

  // Async side panels load in parallel; each owns its own error state.
  loadMessages(ctx, itinerary);
  loadPenalties(ctx, itinerary, booking);
  loadPropertyNotifications(ctx, itinerary);

  // Refresh the thread while the operator is on the page.
  poller = setInterval(() => {
    if (document.hidden) return;
    loadMessages(ctx, itinerary, { quiet: true });
  }, 15000);

  return () => {
    if (poller) clearInterval(poller);
  };
}

function renderBooking(ctx, b) {
  const nights = b.nights || nightsBetween(b.checkin_date, b.checkout_date);
  const guest = b.guest || {};
  const cancelled = String(b.status || '').toUpperCase() === 'CANCELLED';
  const perNight = nights ? Number(b.total_amount || 0) / nights : null;
  const multi = (b.rooms || []).length > 1;
  // Some rooms cancelled on their own (partial cancellation): total_amount
  // stays what was sold, active_total_amount is what the live rooms cost.
  const partly = isPartlyCancelled(b) && b.active_total_amount != null;

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      <div class="ab-inline" style="justify-content:space-between;gap:var(--space-3);flex-wrap:wrap">
        <a class="ab-btn ab-btn--ghost ab-btn--sm" href="/bookings">${icon('arrow-left')}<span>All bookings</span></a>
        <div class="ab-btnrow">
          <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-edit-guest>
            ${icon('pencil')}<span>Update guest details</span>
          </button>
          <button type="button" class="ab-btn ab-btn--danger ab-btn--sm" data-cancel${cancelled ? ' disabled aria-disabled="true"' : ''}>
            ${icon('x')}<span>${cancelled ? 'Cancelled' : 'Cancel booking'}</span>
          </button>
        </div>
      </div>

      ${pageHead(b.property_name || b.property_id || 'Booking', {
        eyebrow: `Itinerary <span class="ab-mono">${esc(b.itinerary_id)}</span>`,
        actions: `<a class="ab-btn ab-btn--outline ab-btn--sm" href="/property/${encodeURIComponent(b.property_id)}?in=${esc(
          b.checkin_date
        )}&out=${esc(b.checkout_date)}&occ=${esc(bookingPartyParam(b))}&cur=${esc(b.currency || 'USD')}">
            ${icon('building')}<span>View property</span>
          </a>`,
      })}
      ${String(b.status || '').toUpperCase() === 'BOOKING'
        ? `<div data-booking-unsettled>${alertStrip('The supplier has not answered this booking yet. It is being confirmed and settles within a few minutes; reload the page then, and do not book this stay again.', 'warning', 'Being confirmed with the supplier')}</div>`
        : ''}
      <div class="ab-wrap">
        ${statusPill(b.status)}
        <span class="ab-badge ab-badge--info">${icon('shield', 'ab-i--sm')}Simulated (Test Booking)</span>
        ${refundBadge(b.refundability, b.refundable)}
        ${b.hcn ? `<span class="ab-badge ab-badge--brand">${icon('key', 'ab-i--sm')}HCN ${esc(b.hcn)}</span>` : ''}
        ${b.booking_id ? `<span class="ab-badge ab-badge--outline">${icon('hash', 'ab-i--sm')}${esc(b.booking_id)}</span>` : ''}
      </div>

      ${dataStrip(
        [
          { label: 'Check-in', value: fmtDate(b.checkin_date), big: true },
          { label: 'Check-out', value: fmtDate(b.checkout_date), big: true },
          { label: 'Nights', value: String(nights) },
          { label: 'Guests', value: multi ? bookingPartySummary(b) : String(partySize(bookingAdults(b), bookingChildrenAges(b))) },
          { label: 'Total', value: fmtMoney(b.total_amount, b.currency), big: true },
          partly ? { label: 'Remaining (live rooms)', value: fmtMoney(b.active_total_amount, b.currency), big: true } : null,
        ],
        { inverse: true }
      )}

      <div class="ab-booking-grid">
        <div class="ab-stack-6">
          <section>
            ${sectionHead('Messages with the property', '<span id="msg-count"></span>')}
            <div id="msg-panel"></div>
          </section>

          <section>
            ${sectionHead('Itinerary')}
            <div class="ab-card ab-card--pad">
              <div class="ab-kv">
                ${kv('Property', `${b.property_name || ''} (id ${b.property_id || '—'})`)}
                ${
                  multi
                    ? bookingRoomsKV(b)
                    : `${kv('Room', `${b.room_name || '—'} (id ${b.room_id || '—'})`)}
                ${bedTypeKV(((b.rooms || [])[0] || {}).bed_type)}
                ${kv('Rate plan', b.rate_plan_id || '—')}`
                }
                ${kv('Stay', `${fmtDateRange(b.checkin_date, b.checkout_date)} · ${plural(nights, 'night')}`)}
                ${multi ? '' : kv('Occupancy', fmtParty(bookingAdults(b), bookingChildrenAges(b)))}
                ${kv('Created', fmtDateTime(b.created_at))}
                ${b.updated_at ? kv('Last updated', fmtDateTime(b.updated_at)) : ''}
                ${b.special_instructions ? kv('Special instructions', b.special_instructions) : ''}
              </div>
            </div>
          </section>
          ${
            (b.remarks && b.remarks.length) || (b.tax_lines && b.tax_lines.length)
              ? `<section>
                  ${sectionHead('Hotel remarks, taxes and fees')}
                  <div class="ab-card ab-card--pad">${rateTermsHTML(b, b.currency)}</div>
                </section>`
              : ''
          }
        </div>

        <div class="ab-stack-6">
          <section>
            ${sectionHead('Price')}
            <div class="ab-card ab-card--pad">
              <div class="ab-kv">
                ${kv('Nights', String(nights))}
                ${perNight ? kv('Average per night', fmtMoney(perNight, b.currency)) : ''}
                ${kv('Currency', b.currency || '—')}
                ${kv('Cancellation', b.refundable ? 'Refundable rate' : 'Non-refundable rate')}
                ${Number(b.due_at_property) > 0 ? kv('Payable at the property', fmtMoney(b.due_at_property, b.currency)) : ''}
                <div class="ab-kv-row ab-kv-row--total">
                  <span class="ab-kv-k">Total charged</span>
                  <span class="ab-kv-v">${esc(fmtMoney(b.total_amount, b.currency))}</span>
                </div>
                ${partly ? `<div class="ab-kv-row" data-remaining-total>
                  <span class="ab-kv-k">Remaining after cancelled rooms</span>
                  <span class="ab-kv-v">${esc(fmtMoney(b.active_total_amount, b.currency))}</span>
                </div>` : ''}
              </div>
            </div>
          </section>

          <section>
            ${sectionHead('Guest')}
            <div class="ab-card ab-card--pad">
              <div class="ab-kv">
                ${kv('Name', [guest.first_name, guest.last_name].filter(Boolean).join(' ') || '—')}
                ${kv('Email', guest.email || '—')}
                ${kv('Phone', guest.phone || '—')}
              </div>
              <div class="ab-kv" style="margin-top:var(--space-3)">
                ${bookingPassengerRows(b, [guest.first_name, guest.last_name].filter(Boolean).join(' '))
                  .map((row) => (row.cancelled ? kvHTML(row.label, `${esc(row.value)} ${CANCELLED_BADGE}`) : kv(row.label, row.value)))
                  .join('')}
              </div>
              <p class="ab-hint" style="margin-top:var(--space-3)">${icon('lock')} The guest name on portal
                bookings is fixed to <span class="ab-mono">Test Test</span> by business rule 5.</p>
            </div>
          </section>

          <section>
            ${sectionHead('Cancellation quote')}
            <div id="penalty-panel"></div>
          </section>

          <section>
            ${sectionHead('Property notifications')}
            <div id="propnotif-panel"></div>
          </section>
        </div>
      </div>
    </div>`;

  $('[data-edit-guest]', ctx.view).addEventListener('click', () => openGuestDialog(ctx, b));
  const cancelBtn = $('[data-cancel]', ctx.view);
  if (!cancelled) cancelBtn.addEventListener('click', () => openCancelDialog(ctx, b));
}

/* Multi-room bookings (§4.5 rooms): one row per requested room. */
const BOOKING_BOARDS = { RO: 'Room only', BB: 'Breakfast', HB: 'Half board', FB: 'Full board', AI: 'All inclusive' };

function roomOccupants(r) {
  const ages = r.children_ages || [];
  return [plural(r.adults || 0, 'adult')]
    .concat(ages.length ? [`${plural(ages.length, 'child', 'children')} (${ages.join(', ')})`] : [])
    .join(', ');
}

function bookingPartySummary(b) {
  const rooms = b.rooms || [];
  const adults = rooms.reduce((n, r) => n + Number(r.adults || 0), 0);
  const kids = rooms.reduce((n, r) => n + (r.children_ages || []).length, 0);
  return [plural(rooms.length, 'room'), plural(adults, 'adult')].concat(kids ? [plural(kids, 'child', 'children')] : []).join(' · ');
}

/** The occ= value that searches this booking's party again (searchform.js partyParam). */
function bookingPartyParam(b) {
  const rooms = b.rooms || [];
  if (rooms.length < 2) return String(b.occupancy || 2);
  return rooms.map((r) => String(r.adults || 1) + ((r.children_ages || []).length ? `-${r.children_ages.join(',')}` : '')).join('|');
}

function bookingRoomsKV(b) {
  return (b.rooms || [])
    .map((r) => {
      const facts = [r.room_name || r.room_id || 'Room', BOOKING_BOARDS[r.board_type] || r.board_type, roomOccupants(r)];
      if (Number(r.total_amount) > 0) facts.push(fmtMoney(r.total_amount, b.currency));
      const label = `Room ${Number(r.room_index) + 1}`;
      const text = facts.filter(Boolean).join(' · ');
      // The bed requested for this room (Expedia bed options), with the request note.
      const bed = String(r.bed_type || '').trim()
        ? `<span class="ab-bed-line" data-room-bed>Bed type: ${esc(r.bed_type)}<span class="ab-bed-note">${esc(BED_NOTE)}</span></span>` : '';
      if (!isRoomCancelled(r)) return bed ? kvHTML(label, `${esc(text)}${bed}`) : kv(label, text);
      // A room cancelled on its own: when, and what it refunded / cost.
      const money = [];
      if (r.refund_amount != null) money.push(`refund ${fmtMoney(r.refund_amount, b.currency)}`);
      if (Number(r.penalty_amount) > 0) money.push(`penalty ${fmtMoney(r.penalty_amount, b.currency)}`);
      const when = r.cancelled_at ? `Cancelled ${fmtDate(r.cancelled_at)}` : 'Cancelled';
      return kvHTML(label, `${esc(text)} ${CANCELLED_BADGE}<span class="ab-caption ab-muted" data-room-cancelled>${esc([when, ...money].join(' · '))}</span>${bed}`);
    })
    .join('');
}

// Marks a room cancelled on its own (partial cancellation) on the booking detail.
const CANCELLED_BADGE = '<span class="ab-badge ab-badge--danger" data-cancelled-room>Cancelled</span>';

function kv(k, v) {
  return `<div class="ab-kv-row"><span class="ab-kv-k">${esc(k)}</span><span class="ab-kv-v">${esc(v)}</span></div>`;
}

/** kv with an already-escaped HTML value. */
function kvHTML(k, html) {
  return `<div class="ab-kv-row"><span class="ab-kv-k">${esc(k)}</span><span class="ab-kv-v">${html}</span></div>`;
}

/* --- cancellation penalties (contract shape, §4.5) ---------------------- */

async function loadPenalties(ctx, itinerary, booking) {
  const host = $('#penalty-panel', ctx.view);
  if (!host) return;
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(3, ['62%', '80%', '48%'])}</div>`;
  try {
    const p = await api.cancelPenalties(itinerary);
    if (ctx.isStale() || !$('#penalty-panel', ctx.view)) return;
    // Treat a zero penalty as free even if the flag says otherwise, so the
    // headline never contradicts the figure underneath it.
    const free = Boolean(p.is_free_cancellation) || Number(p.penalty_amount || 0) === 0;
    fill(
      $('#penalty-panel', ctx.view),
      `<div class="ab-card ab-card--pad ab-stack-4">
        ${
          free
            ? alertStrip(p.message || 'Cancelling now costs nothing.', 'success', 'Free cancellation')
            : alertStrip(p.message || 'A penalty applies if this itinerary is cancelled now.', 'warning', 'Penalty applies')
        }
        <div class="ab-kv">
          ${kv('Penalty if cancelled now', fmtMoney(p.penalty_amount, p.currency || booking.currency))}
          ${kv('Refund', fmtMoney(p.refund_amount, p.currency || booking.currency))}
          ${p.cancel_deadline && new Date(p.cancel_deadline).getTime() > Date.now() ? kv('Free until', fmtDate(p.cancel_deadline)) : ''}
        </div>
      </div>`
    );
  } catch (err) {
    if (ctx.isStale() || !$('#penalty-panel', ctx.view)) return;
    fill($('#penalty-panel', ctx.view), alertStrip(err.message, 'warning', 'Quote unavailable'));
  }
}

/* --- property notifications (CHECKIN_INSTRUCTION | PARKING_INFO | KEY_CODE) */

const PROP_NOTIF_ICONS = {
  CHECKIN_INSTRUCTION: 'front-desk-24h',
  PARKING_INFO: 'parking',
  KEY_CODE: 'key',
};

async function loadPropertyNotifications(ctx, itinerary) {
  const host = $('#propnotif-panel', ctx.view);
  if (!host) return;
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(2, ['70%', '90%'])}</div>`;
  try {
    const res = await api.bookingNotifications(itinerary);
    if (ctx.isStale() || !$('#propnotif-panel', ctx.view)) return;
    const list = (res && res.notifications) || [];
    if (!list.length) {
      fill(
        $('#propnotif-panel', ctx.view),
        emptyState({
          icon: 'bell',
          title: 'Nothing from the property yet',
          body: 'Arrival instructions, parking information and key codes appear here when the property sends them.',
        })
      );
      return;
    }
    fill(
      $('#propnotif-panel', ctx.view),
      `<div class="ab-card"><div class="ab-stack" style="gap:0">${list
        .map(
          (n, i) => `<div style="padding:var(--space-4);${i ? 'border-top:1px solid var(--border-subtle)' : ''}">
            <p class="ab-eyebrow">${icon(PROP_NOTIF_ICONS[n.type] || 'info', 'ab-i--sm')} ${esc(humanize(n.type))}</p>
            <p class="ab-label" style="margin-top:var(--space-1)">${esc(n.title || '')}</p>
            <p class="ab-body-sm" style="margin-top:var(--space-1)">${esc(n.content || '')}</p>
            <p class="ab-caption" style="margin-top:var(--space-2)">${icon('clock', 'ab-i--sm')} ${esc(fmtDateTime(n.issued_at))}</p>
          </div>`
        )
        .join('')}</div></div>`
    );
  } catch (err) {
    if (ctx.isStale() || !$('#propnotif-panel', ctx.view)) return;
    if (err.code === 'not_supported') {
      fill(
        $('#propnotif-panel', ctx.view),
        emptyState({
          icon: 'bell',
          title: 'Property notifications are not available for this booking',
          body: 'The supplier this booking was made with does not deliver notifications from the property.',
        })
      );
      return;
    }
    fill($('#propnotif-panel', ctx.view), alertStrip(err.message, 'warning', 'Notifications unavailable'));
  }
}

/* ==========================================================================
   Hotel messaging screen
   ========================================================================== */

const SENDER_META = {
  GUEST: { label: 'You (agency)', icon: 'user', cls: 'guest' },
  PROPERTY: { label: 'Property', icon: 'building', cls: 'property' },
  SYSTEM: { label: 'System', icon: 'info', cls: 'system' },
};

async function loadMessages(ctx, itinerary, { quiet = false } = {}) {
  const host = $('#msg-panel', ctx.view);
  if (!host) return;
  if (!quiet) {
    host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['60%', '86%', '48%', '72%'])}</div>`;
  }
  try {
    const res = await api.messages(itinerary);
    if (ctx.isStale() || !$('#msg-panel', ctx.view)) return;
    renderMessages(ctx, itinerary, (res && res.messages) || []);
    const count = $('#msg-count', ctx.view);
    if (count) count.textContent = `${fmtNumber((res && res.total_messages) || (res.messages || []).length)} messages`;
  } catch (err) {
    if (ctx.isStale() || !$('#msg-panel', ctx.view)) return;
    if (quiet) return; // a failed background refresh must not wipe the thread
    if (err.code === 'not_supported') {
      // The supplier has no hotel messaging (its hotel_messaging capability is
      // off): a property of the booking, not a failure, so no retry.
      fill(
        $('#msg-panel', ctx.view),
        emptyState({
          icon: 'message-square',
          title: 'Messaging is not available for this booking',
          body: 'The supplier this booking was made with does not relay messages to the property.',
        })
      );
      return;
    }
    fill(
      $('#msg-panel', ctx.view),
      `<div class="ab-card ab-card--pad">${errorState(err, { retryLabel: 'Reload the thread' })}</div>`
    );
    $('[data-retry]', ctx.view).addEventListener('click', () => loadMessages(ctx, itinerary));
  }
}

function renderMessages(ctx, itinerary, messages) {
  const host = $('#msg-panel', ctx.view);
  const atBottom = (() => {
    const log = $('#msg-log', host);
    if (!log) return true;
    return log.scrollTop + log.clientHeight >= log.scrollHeight - 40;
  })();

  host.innerHTML = `<div class="ab-card ab-chat">
    <div class="ab-chat-log" id="msg-log" tabindex="0" role="log" aria-label="Conversation with the property">
      ${
        messages.length
          ? messages.map(messageBubble).join('')
          : `<div class="ab-empty" style="border:0;background:transparent">
              <span class="ab-empty-icon">${icon('message-square', 'ab-i--xl')}</span>
              <h3>No messages yet</h3>
              <p>Ask the property about arrival time, room preferences or a transfer. Replies land here.</p>
            </div>`
      }
    </div>
    <form class="ab-composer" id="msg-form" novalidate>
      <div class="ab-composer-top">
        <label class="ab-field-label" for="msg-cat">Category</label>
        <select class="ab-select" id="msg-cat" name="category">
          ${MSG_CATEGORIES.map(([v, l]) => `<option value="${v}">${esc(l)}</option>`).join('')}
        </select>
        <span class="ab-caption" id="msg-status"></span>
      </div>
      <div class="ab-composer-row">
        <label class="ab-visually-hidden" for="msg-text">Message to the property</label>
        <textarea class="ab-textarea" id="msg-text" name="message_text" rows="2" maxlength="2000"
          placeholder="Write to the property…"></textarea>
        <button type="submit" class="ab-btn ab-btn--accent" id="msg-send">
          ${icon('send')}<span>Send</span>
        </button>
      </div>
      <p class="ab-hint">Sent as <strong>GUEST</strong> on itinerary <span class="ab-mono">${esc(itinerary)}</span>. Up to 2000 characters.</p>
    </form>
  </div>`;

  const log = $('#msg-log', host);
  if (atBottom) log.scrollTop = log.scrollHeight;

  $('#msg-form', host).addEventListener('submit', async (e) => {
    e.preventDefault();
    const form = e.currentTarget;
    const text = form.message_text.value.trim();
    const category = form.category.value;
    const status = $('#msg-status', host);
    if (!text) {
      status.textContent = 'Write a message first.';
      form.message_text.focus();
      return;
    }
    const sendBtn = $('#msg-send', host);
    sendBtn.disabled = true;

    // Optimistic append; rolled back if the API rejects it.
    const pending = node(
      messageBubble(
        {
          message_id: 'pending',
          sender_type: 'GUEST',
          sender_name: 'You',
          message_text: text,
          category,
          created_at: new Date().toISOString(),
        },
        { pending: true }
      )
    );
    log.appendChild(pending);
    log.scrollTop = log.scrollHeight;
    form.message_text.value = '';
    status.textContent = 'Sending…';

    try {
      const res = await api.sendMessage(itinerary, {
        message_text: text,
        category,
        sender_type: 'GUEST',
        sender_name: 'Agency desk',
      });
      pending.replaceWith(node(messageBubble(res.message || { message_text: text, sender_type: 'GUEST', created_at: new Date().toISOString(), category })));
      if (res.auto_reply) log.appendChild(node(messageBubble(res.auto_reply)));
      log.scrollTop = log.scrollHeight;
      status.textContent = res.auto_reply ? 'Sent — the property replied.' : 'Sent.';
      announce(res.auto_reply ? 'Message sent, the property replied.' : 'Message sent.');
      // Re-sync so ids and ordering match the server.
      loadMessages(ctx, itinerary, { quiet: true });
    } catch (err) {
      pending.classList.add('is-failed');
      pending.classList.remove('is-pending');
      const bubble = $('.ab-msg-bubble', pending);
      if (bubble) {
        bubble.insertAdjacentHTML(
          'beforeend',
          `<span class="ab-caption" style="display:block;margin-top:var(--space-2);color:var(--danger-100)">Not delivered: ${esc(
            err.message
          )}</span>`
        );
      }
      form.message_text.value = text; // give the text back
      status.textContent = 'The message was not sent.';
      toast(err.message, 'danger');
    } finally {
      sendBtn.disabled = false;
    }
  });
}

function messageBubble(m, { pending = false } = {}) {
  const senderType = String(m.sender_type || 'SYSTEM').toUpperCase();
  const meta = SENDER_META[senderType] || SENDER_META.SYSTEM;
  const category = m.category ? humanize(m.category) : '';
  return `<div class="ab-msg ab-msg--${meta.cls}${pending ? ' is-pending' : ''}">
    <div class="ab-msg-head">
      ${icon(meta.icon, 'ab-i--sm')}
      <span>${esc(m.sender_name || meta.label)}</span>
      ${category ? `<span>· ${esc(category)}</span>` : ''}
      <span>· ${esc(pending ? 'sending…' : fmtRelative(m.created_at))}</span>
    </div>
    <div class="ab-msg-bubble">${esc(m.message_text || '')}</div>
  </div>`;
}

/* ==========================================================================
   Guest update / cancellation dialogs
   ========================================================================== */

function openGuestDialog(ctx, b) {
  const guest = b.guest || {};
  openOverlay({
    title: 'Update guest details',
    body: `<form id="guest-form" class="ab-stack-4" novalidate>
      <div class="ab-searchgrid">
        <div class="ab-field">
          <span class="ab-field-label">First name</span>
          <span class="ab-locked">${icon('lock')}<span>${esc(guest.first_name || '—')}</span></span>
        </div>
        <div class="ab-field">
          <span class="ab-field-label">Last name</span>
          <span class="ab-locked">${icon('lock')}<span>${esc(guest.last_name || '—')}</span></span>
        </div>
      </div>
      <p class="ab-hint">${icon('info')} The guest name cannot be changed here. A booking made in the portal is
        always <span class="ab-mono">Test Test</span> (business rule 5); a partner's or an agency's booking keeps its
        guest's name.</p>
      <div class="ab-field">
        <label for="g-email">Email</label>
        <input class="ab-input" id="g-email" name="email" type="email" value="${esc(guest.email || '')}" data-autofocus>
      </div>
      <div class="ab-field">
        <label for="g-phone">Phone</label>
        <input class="ab-input" id="g-phone" name="phone" type="tel" value="${esc(guest.phone || '')}">
      </div>
      <div class="ab-field">
        <label for="g-notes">Special instructions</label>
        <textarea class="ab-textarea" id="g-notes" name="special_instructions" rows="3">${esc(b.special_instructions || '')}</textarea>
      </div>
      <div id="g-error"></div>
    </form>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
      <button type="submit" form="guest-form" class="ab-btn ab-btn--accent" id="g-save">${icon('check')}<span>Save changes</span></button>`,
    onMount: (h) => {
      $('#guest-form', h.body).addEventListener('submit', async (e) => {
        e.preventDefault();
        const form = e.currentTarget;
        const btn = $('#g-save', h.host);
        const errBox = $('#g-error', form);
        btn.disabled = true;
        $('span', btn).textContent = 'Saving…';
        try {
          await api.updateBooking(b.itinerary_id, {
            guest: {
              email: form.email.value.trim(),
              phone: form.phone.value.trim(),
            },
            special_instructions: form.special_instructions.value.trim(),
          });
          h.close('saved');
          toast('Guest details updated.', 'success');
          navigate(`/bookings/${encodeURIComponent(b.itinerary_id)}`);
        } catch (err) {
          errBox.innerHTML = alertStrip(err.message, 'danger', 'Update rejected');
          btn.disabled = false;
          $('span', btn).textContent = 'Save changes';
        }
      });
    },
  });
}

const CANCEL_REASONS = [
  'Guest request',
  'Duplicate booking',
  'Payment not settled',
  'Property unable to honour the rate',
  'Testing the cancellation flow',
];

function openCancelDialog(ctx, b) {
  openOverlay({
    title: 'Cancel this booking',
    body: `<form id="cx-form" class="ab-stack-4" novalidate>
      ${alertStrip(
        `Itinerary ${b.itinerary_id} at ${b.property_name || b.property_id} will be cancelled. Cancelling an already-cancelled itinerary is a no-op.`,
        'warning',
        'This calls DELETE on the itinerary'
      )}
      <div id="cx-quote">${skeletonLines(2, ['64%', '44%'])}</div>
      <div class="ab-field">
        <label for="cx-reason">Reason</label>
        <select class="ab-select" id="cx-reason" name="reason" data-autofocus>
          ${CANCEL_REASONS.map((r) => `<option value="${esc(r)}">${esc(r)}</option>`).join('')}
          <option value="__other">Other — type a reason</option>
        </select>
      </div>
      <div class="ab-field" id="cx-other-wrap" hidden>
        <label for="cx-other">Custom reason</label>
        <input class="ab-input" id="cx-other" name="other" type="text" maxlength="200" placeholder="Why is this being cancelled?">
      </div>
      <div id="cx-error"></div>
    </form>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Keep the booking</button>
      <button type="submit" form="cx-form" class="ab-btn ab-btn--danger" id="cx-go">${icon('trash')}<span>Cancel booking</span></button>`,
    onMount: async (h) => {
      const sel = $('#cx-reason', h.body);
      const otherWrap = $('#cx-other-wrap', h.body);
      sel.addEventListener('change', () => {
        otherWrap.hidden = sel.value !== '__other';
        if (!otherWrap.hidden) $('#cx-other', h.body).focus();
      });

      try {
        const p = await api.cancelPenalties(b.itinerary_id);
        const free = Boolean(p.is_free_cancellation) || Number(p.penalty_amount || 0) === 0;
        fill(
          $('#cx-quote', h.body),
          `<div class="ab-kv">
            ${kv('Penalty', fmtMoney(p.penalty_amount, p.currency || b.currency))}
            ${kv('Refund', fmtMoney(p.refund_amount, p.currency || b.currency))}
            ${kv('Free cancellation', free ? 'Yes' : 'No')}
            ${p.cancel_deadline && new Date(p.cancel_deadline).getTime() > Date.now() ? kv('Free until', fmtDate(p.cancel_deadline)) : ''}
          </div>`
        );
      } catch (err) {
        fill($('#cx-quote', h.body), alertStrip(err.message, 'warning', 'Penalty quote unavailable'));
      }

      $('#cx-form', h.body).addEventListener('submit', async (e) => {
        e.preventDefault();
        const btn = $('#cx-go', h.host);
        const errBox = $('#cx-error', h.body);
        const reason = sel.value === '__other' ? $('#cx-other', h.body).value.trim() : sel.value;
        if (!reason) {
          errBox.innerHTML = alertStrip('Give a reason so the cancellation is auditable.', 'warning');
          return;
        }
        btn.disabled = true;
        $('span', btn).textContent = 'Cancelling…';
        try {
          const res = await api.cancelBooking(b.itinerary_id, reason);
          h.close('cancelled');
          toast(
            res && res.refund_amount !== undefined
              ? `Cancelled. Refund ${fmtMoney(res.refund_amount, res.currency || b.currency)}.`
              : 'Booking cancelled.',
            'success'
          );
          navigate(`/bookings/${encodeURIComponent(b.itinerary_id)}`);
        } catch (err) {
          errBox.innerHTML = alertStrip(err.message, 'danger', 'Cancellation rejected');
          btn.disabled = false;
          $('span', btn).textContent = 'Cancel booking';
        }
      });
    },
  });
}
