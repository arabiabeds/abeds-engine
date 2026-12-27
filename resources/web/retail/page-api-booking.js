/* API booking (/api-bookings/<itinerary_id>): one booking the linked API
   client made with its API key (contract §4.13 "API bookings" and "Acting
   on an API booking"). A screen of its own rather than conditionals in
   page-booking.js: an API booking has no sale, cost, margin, chain, payment,
   proforma, invoice, dispute, e-mail history or retail buffer.

   Shown as the API states it: the API price and currency to the cent, the
   API's own cancellation deadline, refundability and penalties. A 404 (not
   this agency's, or unknown) is the SPA's normal not-found state.

   Acting (can_cancel / can_modify from the server, which decides): cancel the
   whole booking, or -- in the Rooms block, as on the retail booking page --
   some rooms (tick rooms -> the API's terms for them -> confirm); file a soft
   change request; change the dates or rooms by rebooking on the website
   (a change-mode search, then the change checkout's API branch in
   page-change.js). Every figure comes from the terms and cancel answers; the
   refusals are worded by the retail booking page's one map (cancelErrorHTML).
   An unclear supplier outcome is shown as "being checked", and for the rest
   of this page view nothing invites a retry; on a reload the server decides. */

import { t } from './i18n.js';
import {
  api, ApiError, esc, icon, fmtDay, fmtDateTime, fmtDateTimeZone, fmtMoney2, fmtPercent, fmtNumber, apiVoucherURL, errorHTML,
  openDialog, busy, showFormError, clearFormError, localError, loadingHTML,
} from './core.js';
import { adultsText, boardLabel, nightsText, roomGuestsText } from './search-ui.js';
import { cancelTermsHTML, hasChildren, remarksHTML, roomsPartyText } from './fragments.js';
import { taxBreakdownHTML } from './taxes.js';
import { apiBadgeHTML, apiStatusHTML, channelURL } from './api-channel.js';
import { cancelErrorHTML, apiChangeSearchURL } from './page-booking.js';

const PREFIX = '/api-bookings/';

export async function render(ctx) {
  let id = '';
  try { id = decodeURIComponent(location.pathname.slice(PREFIX.length)).trim(); } catch { id = ''; }
  if (!id) { ctx.navigate(channelURL('api'), { replace: true }); return t('nav.bookings'); }
  const b = await api.apiBooking(id);
  if (!ctx.alive()) return t('nav.bookings');
  // This page view's state: a one-time outcome above the booking (flash) and
  // whether an unclear cancel outcome is being checked (checking).
  paint(ctx, b, { flash: '', checking: '' });
  return `${b.itinerary_id} · ${b.hotel_name}`;
}

const href = (itineraryId) => `${PREFIX}${encodeURIComponent(itineraryId)}`;
const roomLabel = (idx) => t('party.roomN', { n: Number(idx) + 1 });
const isGone = (r) => r.status === 'cancelled';

function paint(ctx, b, view) {
  const rooms = b.rooms || [];
  const multi = rooms.length > 1;
  const cancelled = b.status === 'cancelled';
  const partly = !!b.partially_cancelled;
  const guest = [b.guest_first_name, b.guest_last_name].filter(Boolean).join(' ');
  const single = rooms.length === 1 ? rooms[0] : null;

  ctx.main.innerHTML = `<section class="r-page r-page--wide r-booking-page r-api-booking">
    <div><a class="r-link" href="${esc(channelURL('api'))}" data-link>${icon('arrow-left', 'r-i--sm')}${esc(t('apiBookings.back'))}</a></div>
    <header class="r-page-head"><div class="r-booking-head">
      <p class="r-eyebrow">${esc(t('apiBookings.itinerary'))} <span class="r-mono r-break">${esc(b.itinerary_id)}</span></p>
      <h1 class="r-break">${esc(b.hotel_name)}</h1>
      <div class="r-badges">${apiBadgeHTML()}${apiStatusHTML(b)}</div>
    </div>${headActionsHTML(ctx, b, view)}</header>
    <p class="r-note r-api-readonly" data-api-readonly>${icon('info', 'r-i--sm')}<span>${esc(t(readOnly(b) ? 'apiBookings.readOnly' : 'apiBookings.madeViaApi'))}</span></p>
    <div data-flash tabindex="-1">${view.checking}${view.flash}</div>
    ${rebookOK(ctx, b, view) && b.partially_cancelled ? `<p class="r-note" data-change-partly>${icon('info', 'r-i--sm')}<span>${esc(t('change.partlyNote'))}</span></p>` : ''}
    ${b.replaces ? changeLinkHTML('apiBookings.replaces', b.replaces) : ''}
    ${b.replaced_by ? changeLinkHTML('apiBookings.replacedBy', b.replaced_by) : ''}
    ${b.status === 'on_request' ? `<p class="r-alert r-alert--warning">${icon('clock')}<span>${esc(t('booking.onRequestHint'))}</span></p>` : ''}
    ${cancelled ? `<p class="r-alert r-alert--neutral" data-api-cancelled>${icon('x-circle')}<span>${esc(t('booking.cancelledTitle'))}</span></p>` : ''}
    <div class="r-booking-grid">
      <div class="r-stack">
        <section class="r-card r-stack" aria-labelledby="stay-title">
          <h2 class="r-card-title" id="stay-title">${icon('bed')}<span>${esc(t('booking.stayTitle'))}</span></h2>
          <dl class="r-dl">
            ${cancelled ? '' : `<div><dt>${esc(t('booking.hcn'))}</dt><dd class="r-break">${b.hcn
              ? `<strong class="r-num" data-hcn>${esc(b.hcn)}</strong>` : `<span class="r-muted">${esc(t('booking.hcnPending'))}</span>`}</dd></div>`}
            ${multi ? '' : `<div><dt>${esc(t('booking.room'))}</dt><dd class="r-break">${esc((single && single.room_name) || b.room_name || t('search.roomUnnamed'))}</dd></div>
            <div><dt>${esc(t('booking.board'))}</dt><dd>${esc(boardLabel((single && single.board_type) || b.board_type || 'RO'))}</dd></div>`}
            <div><dt>${esc(t('booking.checkin'))}</dt><dd class="r-num">${esc(fmtDay(b.checkin))}</dd></div>
            <div><dt>${esc(t('booking.checkout'))}</dt><dd class="r-num">${esc(fmtDay(b.checkout))}</dd></div>
            <div><dt>${esc(t('booking.stay'))}</dt><dd>${esc(nightsText(b.nights))} · ${esc(multi || hasChildren(rooms) ? roomsPartyText(rooms) : adultsText(b.adults))}</dd></div>
          </dl>
          ${multi ? `<div class="r-brooms" data-rooms>${roomsBlockHTML(b, view, null)}</div>` : ''}
          ${!multi && single && (single.guests || []).length ? guestsLineHTML(single) : ''}
          ${cancelled ? '' : `<div class="r-terms">${cancelTermsHTML(b.refundability, b.cancel_deadline, true)}</div>`}
        </section>
        ${termsCardHTML(b)}
        ${remarksHTML(b.remarks)}
        <section class="r-card r-stack" aria-labelledby="guest-title">
          <h2 class="r-card-title" id="guest-title">${icon('user')}<span>${esc(t('booking.guestTitle'))}</span></h2>
          <dl class="r-dl">
            <div><dt>${esc(t('booking.guestName'))}</dt><dd class="r-break">${esc(guest || '—')}</dd></div>
            <div><dt>${esc(t('checkout.email'))}</dt><dd class="r-break">${b.guest_email ? `<a href="mailto:${esc(b.guest_email)}">${esc(b.guest_email)}</a>` : '—'}</dd></div>
            <div><dt>${esc(t('checkout.phone'))}</dt><dd class="r-break">${esc(b.guest_phone || '—')}</dd></div>
          </dl>
          ${b.special_requests ? `<div><p class="r-label">${esc(t('checkout.special'))}</p><p class="r-prewrap r-break">${esc(b.special_requests)}</p></div>` : ''}
        </section>
        <section class="r-card r-stack" aria-labelledby="cr-title" data-changes hidden>
          <div class="r-card-head"><h2 class="r-card-title" id="cr-title">${icon('edit-2')}<span>${esc(t('apiBookings.crTitle'))}</span></h2>
            ${b.can_modify ? `<button type="button" class="r-btn r-btn--outline r-btn--sm" data-change-open>${icon('edit-2')}<span>${esc(t('apiBookings.crOpen'))}</span></button>` : ''}</div>
          <div data-changes-body></div>
        </section>
        <section class="r-card r-stack" aria-labelledby="meta-title">
          <h2 class="r-card-title" id="meta-title">${icon('file-text')}<span>${esc(t('booking.recordTitle'))}</span></h2>
          <dl class="r-dl">
            <div><dt>${esc(t('apiBookings.channel'))}</dt><dd>${esc(t('apiBookings.channelValue'))}</dd></div>
            <div><dt>${esc(t('apiBookings.itinerary'))}</dt><dd class="r-mono r-break">${esc(b.itinerary_id)}</dd></div>
            <div><dt>${esc(t('apiBookings.clientRef'))}</dt><dd class="r-break">${b.client_reference ? `<span class="r-mono" data-client-ref>${esc(b.client_reference)}</span>` : '<span class="r-muted">—</span>'}</dd></div>
            <div><dt>${esc(t('booking.created'))}</dt><dd class="r-num">${esc(fmtDateTime(b.created_at))}</dd></div>
            <div><dt>${esc(t('booking.updated'))}</dt><dd class="r-num">${esc(fmtDateTime(b.updated_at))}</dd></div>
          </dl>
        </section>
      </div>
      <div class="r-stack">
        <section class="r-card r-stack" aria-labelledby="price-title">
          <h2 class="r-card-title" id="price-title">${icon('receipt')}<span>${esc(t('booking.priceTitle'))}</span></h2>
          ${priceHTML(b, partly)}
        </section>
        ${b.voucher_available ? voucherHTML(b, partly) : ''}
      </div>
    </div>
  </section>`;

  wireVoucher(ctx.main, b);
  ctx.main.querySelector('[data-cancel]')?.addEventListener('click', (e) => openCancel(ctx, b, view, e.currentTarget));
  ctx.main.querySelector('[data-change-open]')?.addEventListener('click', (e) => openChange(ctx, b, view, e.currentTarget));
  wireRooms(ctx, b, view);
  loadChanges(ctx, b);
}

/** "This booking replaces / was replaced by <itinerary>". The other booking
    of a partner's change is booked with the same API key, so it is one of
    this client's API bookings and opens on this same screen (a 404 there if
    it is not, never anything else). */
function changeLinkHTML(key, other) {
  return `<p class="r-alert r-alert--info" data-api-change>${icon('refresh')}<span>${esc(t(key))}
    <a class="r-link r-mono r-break" href="${esc(href(other))}" data-link>${esc(other)}</a></span></p>`;
}

/** The API price, what is still booked once some rooms are cancelled, and
    the taxes as the API booking states them (to the cent). */
function priceHTML(b, partly) {
  return `<div class="r-sum-price r-sum-price--left">
      <span class="r-muted">${esc(t(partly ? 'apiBookings.priceBooked' : 'apiBookings.price'))}</span>
      <span class="r-price r-price--xl r-num" data-api-total>${esc(fmtMoney2(b.total_amount, b.currency))}</span>
    </div>
    ${partly && b.active_total_amount != null ? `<dl class="r-dl" data-active-total><div><dt>${esc(t('apiBookings.priceActive', { n: fmtNumber(b.active_room_count) }))}</dt>
      <dd class="r-num"><strong>${esc(fmtMoney2(b.active_total_amount, b.currency))}</strong></dd></div></dl>` : ''}
    ${taxBreakdownHTML(b.taxes)}
    <p class="r-hint">${esc(t('apiBookings.priceHint'))}</p>`;
}

/** One room of a multi-room API booking: its party and guests, name, board
    and API price; once cancelled, when, and the client's refund and fee.
    sel is null (reading) or the Set of the rooms ticked (choosing rooms to
    cancel): a live room is then a checkbox. */
function roomItemHTML(b, r, stateful, sel) {
  const gone = isGone(r);
  const facts = [r.room_name || t('search.roomUnnamed'), boardLabel(r.board_type || 'RO')];
  if (Number(r.total_amount) > 0) facts.push(fmtMoney2(r.total_amount, b.currency));
  let pill = '';
  if (gone) pill = `<span class="r-pill r-pill--neutral">${esc(t('bookingRooms.statusCancelled'))}</span>`;
  else if (stateful) pill = `<span class="r-pill r-pill--success">${esc(t('bookingRooms.statusLive'))}</span>`;
  const more = gone ? `<dl class="r-dl r-dl--inline">
      ${r.cancelled_at ? `<div><dt>${esc(t('booking.cancelledAt'))}</dt><dd class="r-num">${esc(fmtDateTime(r.cancelled_at))}</dd></div>` : ''}
      ${r.refund_amount != null ? `<div><dt>${esc(t('apiBookings.refund'))}</dt><dd class="r-num">${esc(fmtMoney2(r.refund_amount, b.currency))}</dd></div>` : ''}
      ${r.penalty_amount != null ? `<div><dt>${esc(t('cancel.penalty'))}</dt><dd class="r-num">${esc(fmtMoney2(r.penalty_amount, b.currency))}</dd></div>` : ''}
    </dl>` : '';
  const idx = Number(r.room_index);
  const name = `<span class="r-broom-name"><strong>${esc(roomLabel(idx))}</strong> · ${esc(roomGuestsText(r))}</span>`;
  const head = sel && !gone
    ? `<label class="r-check r-broom-check"><input type="checkbox" name="room" value="${esc(idx)}"${sel.has(idx) ? ' checked' : ''}>${name}</label>`
    : name;
  return `<li class="r-broom${gone ? ' is-cancelled' : ''}" data-room="${esc(idx)}">
    <div class="r-broom-head">${head}${pill}</div>
    <p class="r-broom-facts r-break">${esc(facts.join(' · '))}</p>
    ${(r.guests || []).length ? `<p class="r-broom-facts r-muted r-break">${esc(guestNames(r))}</p>` : ''}${more}
  </li>`;
}

const guestNames = (r) => (r.guests || []).map((g) => [g.first_name, g.last_name].filter(Boolean).join(' ')).filter(Boolean).join(', ');

function guestsLineHTML(r) {
  const names = guestNames(r);
  return names ? `<p class="r-hint r-break" data-room-guests>${esc(t('apiBookings.guests'))}: ${esc(names)}</p>` : '';
}

/** Cancellation terms as the API states them, room by room: refundability,
    the deadline, the policy text and the penalties. No retail buffer. '' when
    no room carries anything beyond what the Stay card already says. */
function termsCardHTML(b) {
  const rooms = (b.rooms || []).filter((r) => !isGone(r));
  const has = (r) => r.cancellation_policy || (r.cancel_penalties || []).length;
  if (!rooms.some(has)) return '';
  const multi = (b.rooms || []).length > 1;
  return `<section class="r-card r-stack" aria-labelledby="terms-title" data-api-terms>
    <h2 class="r-card-title" id="terms-title">${icon('free-cancellation')}<span>${esc(t('apiBookings.termsTitle'))}</span></h2>
    <p class="r-hint">${esc(t('apiBookings.termsHint'))}</p>
    <ul class="r-api-terms">${rooms.map((r) => `<li>
      ${multi ? `<p class="r-api-terms-room"><strong>${esc(roomLabel(r.room_index))}</strong>${r.room_name ? ` · <span class="r-break">${esc(r.room_name)}</span>` : ''}</p>` : ''}
      <div class="r-terms">${cancelTermsHTML(r.refundability || (r.refundable ? 'refundable' : 'non_refundable'), r.cancel_deadline || null, true)}</div>
      ${r.cancellation_policy ? `<p class="r-prewrap r-break r-api-policy">${esc(r.cancellation_policy)}</p>` : ''}
      ${(r.cancel_penalties || []).length ? `<ul class="r-api-penalties">${r.cancel_penalties.map((p) => `<li class="r-num">${esc(penaltyText(p, b.currency))}</li>`).join('')}</ul>` : ''}
    </li>`).join('')}</ul>
  </section>`;
}

/** "From 10.12.2026 14:00 until 12.12.2026 14:00: USD 120.00" -- a penalty's
    window and its charge (an amount, a percentage or a number of nights). */
export function penaltyText(p, currency) {
  let charge;
  if (Number(p.amount) > 0) charge = fmtMoney2(p.amount, p.currency || currency);
  else if (Number(p.percent) > 0) charge = fmtPercent(p.percent);
  else if (Number(p.nights) > 0) charge = nightsText(Number(p.nights));
  else charge = t('apiBookings.penaltyFree');
  const from = p.start ? fmtDateTimeZone(p.start) : '';
  const to = p.end ? fmtDateTimeZone(p.end) : '';
  if (from && to) return t('apiBookings.penaltyBetween', { from, to, charge });
  if (from) return t('apiBookings.penaltyFrom', { from, charge });
  return charge;
}

/** The voucher: language, open and download. It never carries a price (the
    server refuses one), so there is no price option and no e-mail sending
    (that is a retail booking's). */
function voucherHTML(b, partly) {
  return `<section class="r-card r-stack" aria-labelledby="voucher-title" data-voucher>
    <h2 class="r-card-title" id="voucher-title">${icon('printer')}<span>${esc(t('voucher.title'))}</span></h2>
    <p class="r-hint">${esc(t('voucher.intro'))} ${esc(t('apiBookings.voucherNoPrice'))}</p>
    ${partly ? `<p class="r-hint" data-voucher-partly>${esc(t('apiBookings.voucherPartly'))}</p>` : ''}
    <div class="r-field"><label for="v-lang">${esc(t('voucher.language'))}</label>
      <select class="r-input" id="v-lang" name="lang">
        <option value="">${esc(t('lang.agencyDefault'))}</option>
        <option value="tr">${esc(t('lang.tr'))}</option>
        <option value="en">${esc(t('lang.en'))}</option>
      </select></div>
    <div class="r-form-actions r-form-actions--start">
      <a class="r-btn r-btn--primary" data-v-open target="_blank" rel="noopener">${icon('external-link')}<span>${esc(t('voucher.open'))}</span></a>
      <a class="r-btn r-btn--outline" data-v-download target="_blank" rel="noopener">${icon('download')}<span>${esc(t('voucher.download'))}</span></a>
    </div>
    ${b.status === 'on_request' ? `<p class="r-hint">${esc(t('voucher.onRequestHint'))}</p>` : ''}
  </section>`;
}

function wireVoucher(main, b) {
  const box = main.querySelector('[data-voucher]');
  if (!box) return;
  const lang = box.querySelector('[name=lang]');
  const update = () => {
    box.querySelector('[data-v-open]').href = apiVoucherURL(b.itinerary_id, { lang: lang.value });
    box.querySelector('[data-v-download]').href = apiVoucherURL(b.itinerary_id, { lang: lang.value, download: true });
  };
  lang.addEventListener('change', update);
  update();
}

// ---------------------------------------------------------------------------
// Acting on the booking (contract §4.13 "Acting on an API booking")
// ---------------------------------------------------------------------------

const liveRooms = (b) => (b.rooms || []).filter((r) => !isGone(r));
const roomsLabel = (idxs) => idxs.map(roomLabel).join(', ');
const isActive = (b) => b.status === 'confirmed' || b.status === 'on_request';

/** Whether the page offers cancelling: the server's flag, and no unclear
    outcome being checked in this page view. */
const cancelOK = (b, view) => !!b.can_cancel && !view.checking;

/** Whether the page offers changing the dates or rooms (contract §4.13
    "Changing an API booking"): the server's can_modify on a live booking, a
    user who may search, book and pay with credit (the permissions /me
    lists), and no unclear cancel outcome being checked. The change is a
    search in change mode (api:<itinerary_id>) whose Book leads to the API
    branch of the change checkout (page-change.js). */
const rebookOK = (ctx, b, view) => !!b.can_modify && isActive(b) && !view.checking
  && ctx.can('search') && ctx.can('book') && ctx.can('pay_with_credit');

/** The header's actions: change the dates or rooms, cancel. */
function headActionsHTML(ctx, b, view) {
  const rebook = rebookOK(ctx, b, view)
    ? `<a class="r-btn r-btn--outline" href="${esc(apiChangeSearchURL(b))}" data-link data-api-rebook>${icon('calendar')}<span>${esc(t('change.button'))}</span></a>` : '';
  const cancel = cancelOK(b, view)
    ? `<button type="button" class="r-btn r-btn--danger-outline" data-cancel>${icon('x-circle')}<span>${esc(wholeCancelLabel(b))}</span></button>` : '';
  return rebook || cancel ? `<div class="r-head-actions">${rebook}${cancel}</div>` : '';
}

/** A live booking this user can neither cancel nor change: the role lacks
    the permissions (or, for a change, the stay is over). */
const readOnly = (b) => isActive(b) && !b.can_cancel && !b.can_modify;

/** The whole-cancel words: on a partly cancelled booking it cancels the
    rooms that remain (the retail booking page's keys). */
function wholeCancelLabel(b) {
  if (!b.partially_cancelled) return t('booking.cancel');
  const n = liveRooms(b).length;
  return n === 1 ? t('booking.cancelRest1') : t('booking.cancelRestN', { n });
}

/** The one sentence shown before a cancel or a change request is sent: the
    client's own system hears of it only through its webhook. */
function webhookNoteHTML() {
  return `<p class="r-note" data-webhook-note>${icon('info', 'r-i--sm')}<span>${esc(t('apiBookings.webhookNote'))}</span></p>`;
}

/** Whether the Rooms block offers cancelling some rooms: 'on'; the reason it
    is shown disabled with; or '' (not offered). Whether the supplier can
    cancel single rooms is learnt from the terms of a selection. */
function roomCancelGate(b, view) {
  if ((b.rooms || []).length < 2 || !cancelOK(b, view)) return '';
  if (b.status === 'on_request') return 'bookingRooms.offOnRequest';
  return b.status === 'confirmed' && liveRooms(b).length >= 2 ? 'on' : '';
}

/** The Rooms block, as on the retail booking page. */
function roomsBlockHTML(b, view, sel) {
  const gate = roomCancelGate(b, view);
  const label = `${icon('x-circle', 'r-i--sm')}<span>${esc(t('bookingRooms.select'))}</span>`;
  let control = '';
  if (gate === 'on' && !sel) control = `<button type="button" class="r-btn r-btn--danger-outline r-btn--sm" data-rooms-select>${label}</button>`;
  else if (gate && gate !== 'on') control = `<button type="button" class="r-btn r-btn--outline r-btn--sm" disabled aria-describedby="rooms-off">${label}</button>`;
  const stateful = (b.rooms || []).some(isGone);
  const items = (b.rooms || []).map((r) => roomItemHTML(b, r, stateful, sel)).join('');
  return `<div class="r-card-head"><h3 class="r-brooms-title" id="rooms-title">${esc(t('bookingRooms.title'))}</h3>${control}</div>
    ${gate && gate !== 'on' ? `<p class="r-note" id="rooms-off">${icon('info', 'r-i--sm')}<span>${esc(t(gate))}</span></p>` : ''}
    ${sel ? `<p class="r-hint" id="rooms-select-hint">${esc(t('bookingRooms.selectHint'))}</p>
      <ul class="r-broom-list" role="group" aria-labelledby="rooms-select-hint">${items}</ul>
      <div class="r-brooms-bar">
        <p class="r-hint" id="rooms-why" data-rooms-why aria-live="polite"></p>
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-rooms-exit>${esc(t('bookingRooms.exit'))}</button>
          <button type="button" class="r-btn r-btn--danger" data-rooms-go disabled aria-describedby="rooms-why">${icon('x-circle')}<span data-rooms-go-label></span></button>
        </div></div>`
    : `<ul class="r-broom-list" aria-labelledby="rooms-title">${items}</ul>`}`;
}

function updateRoomsBar(box, b, sel) {
  const n = sel.size;
  const all = n > 0 && liveRooms(b).every((r) => sel.has(Number(r.room_index)));
  let why = '';
  if (n === 0) why = t('bookingRooms.selectNone');
  else if (all) why = t(b.partially_cancelled ? 'bookingRooms.selectAllRest' : 'bookingRooms.selectAll');
  box.querySelector('[data-rooms-why]').textContent = why;
  const go = box.querySelector('[data-rooms-go]');
  go.disabled = n === 0;
  go.querySelector('[data-rooms-go-label]').textContent = all ? wholeCancelLabel(b)
    : n === 0 ? t('bookingRooms.cancelSelected0') : t('bookingRooms.cancelSelected', { n });
}

function wireRooms(ctx, b, view) {
  const box = ctx.main.querySelector('[data-rooms]');
  if (!box) return;
  let sel = null;
  const render = (focus) => {
    box.innerHTML = roomsBlockHTML(b, view, sel);
    if (sel) updateRoomsBar(box, b, sel);
    if (focus === 'first') box.querySelector('input[name=room]')?.focus();
    if (focus === 'toggle') box.querySelector('[data-rooms-select]')?.focus();
  };
  box.addEventListener('click', (e) => {
    if (e.target.closest('[data-rooms-select]')) { sel = new Set(); render('first'); return; }
    if (e.target.closest('[data-rooms-exit]')) { sel = null; render('toggle'); return; }
    const go = e.target.closest('[data-rooms-go]');
    if (!go || !sel || !sel.size) return;
    // Every room still booked is the whole cancel: the one flow that exists.
    if (liveRooms(b).every((r) => sel.has(Number(r.room_index)))) openCancel(ctx, b, view, go);
    else openCancel(ctx, b, view, go, [...sel].sort((x, y) => x - y));
  });
  box.addEventListener('change', (e) => {
    const cb = e.target.closest('input[name=room]');
    if (!cb || !sel) return;
    if (cb.checked) sel.add(Number(cb.value)); else sel.delete(Number(cb.value));
    updateRoomsBar(box, b, sel);
  });
}

// The refusals of a room selection after which the whole booking can still
// be cancelled (contract §4.13): the dialog then offers it.
const WHOLE_STILL_OK = ['partial_cancellation_not_supported', 'partial_cancellation_not_allowed', 'booking_pending_confirmation'];

/** An answer the page shows as a calm state rather than a refusal, and
    after which it offers no cancel for the rest of the page view:
    - an unclear supplier outcome, by its detail, whatever the status (the
      first answer is a 500; asking again about the whole booking a 409);
    - cancellation_in_progress (another cancel in flight, or ArabiaBeds
      settling an unclear one: the answer cannot tell which).
    Returns the alert to show, or '' for any other answer. */
function settledElsewhere(err) {
  if (!(err instanceof ApiError)) return '';
  if (err.details?.cancellation_outcome === 'unknown') return checkingHTML(err);
  if (err.details?.reason === 'cancellation_in_progress') {
    return `<div class="r-alert r-alert--info" role="status" data-cancel-checking="in_progress">${icon('clock')}<div>
      <strong>${esc(t('apiBookings.inProgressTitle'))}</strong><p class="r-alert-detail">${esc(t('apiBookings.inProgressBody'))}</p></div></div>`;
  }
  return '';
}

/** Cancel the whole booking (idxs absent) or the rooms idxs: the API's terms
    first, then the cancel on an explicit confirm; the outcome is shown above
    a fresh read. */
function openCancel(ctx, b, view, trigger, idxs = null) {
  const rooms = !!idxs;
  const dlg = openDialog(rooms ? t('roomCancel.title') : b.partially_cancelled ? wholeCancelLabel(b) : t('cancel.title'),
    `<div class="r-stack" data-body><div class="r-loading r-loading--inline"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('cancel.asking'))}</span></div></div>`);
  const body = dlg.querySelector('[data-body]');
  let done = false;
  dlg.addEventListener('close', () => {
    if (done && ctx.alive()) reload(ctx, b.itinerary_id, view);
    else if (trigger && trigger.isConnected && !trigger.disabled) trigger.focus();
  });
  const settleElsewhere = (html) => {
    view.checking = html;
    done = true;
    dlg.close();
  };

  (async () => {
    let terms;
    try {
      terms = await api.apiCancellation(b.itinerary_id, idxs);
    } catch (e) {
      if (!dlg.open) return;
      const calm = settledElsewhere(e);
      if (calm) { settleElsewhere(calm); return; }
      // A 409 means the page is stale (a room already cancelled, the booking
      // no longer active): closing re-reads it.
      if (e.status === 409) done = true;
      const whole = rooms && b.can_cancel && (WHOLE_STILL_OK.includes(e.details?.reason) || e.code === 'not_supported');
      body.innerHTML = `${refusalHTML(e)}
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.close'))}</button>
          ${whole ? `<button type="button" class="r-btn r-btn--danger-outline" data-whole>${icon('x-circle')}<span>${esc(wholeCancelLabel(b))}</span></button>` : ''}
        </div>`;
      body.querySelector('[data-whole]')?.addEventListener('click', () => {
        done = false;
        dlg.close();
        openCancel(ctx, b, view, trigger);
      });
      return;
    }
    if (!dlg.open) return;
    const n = (terms.rooms || []).filter((r) => !r.already_cancelled).length || (idxs || []).length;
    const confirm = rooms ? (n === 1 ? t('roomCancel.confirm1') : t('roomCancel.confirmN', { n }))
      : t(b.partially_cancelled ? 'cancel.confirmRest' : 'cancel.confirm');
    body.innerHTML = `${termsHTML(terms, b, idxs)}
      ${webhookNoteHTML()}
      <form class="r-form" novalidate>
        <div data-error></div>
        <div class="r-field"><label for="x-reason">${esc(t('cancel.reason'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
          <textarea class="r-input r-textarea" id="x-reason" name="reason" rows="2" maxlength="500"></textarea></div>
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t(rooms ? 'roomCancel.keep' : 'cancel.keep'))}</button>
          <button type="submit" class="r-btn r-btn--danger">${icon('x-circle')}<span>${esc(confirm)}</span></button>
        </div></form>`;
    const form = body.querySelector('form');
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      clearFormError(form);
      try {
        const res = await busy(form.querySelector('[type=submit]'), () => api.apiCancel(b.itinerary_id, form.reason.value.trim(), idxs));
        view.flash = outcomeHTML(res, b, idxs);
        done = true;
        dlg.close();
      } catch (err) {
        const calm = settledElsewhere(err);
        if (calm) { settleElsewhere(calm); return; }
        const slot = form.querySelector('[data-error]');
        slot.innerHTML = refusalHTML(err);
        slot.scrollIntoView({ block: 'nearest' });
        if (err.status === 409 || err.status === 0 || err.status >= 500) done = true;
      }
    });
  })();
}

/** A refusal of the terms or the cancel: the retail booking page's one map
    (cancelErrorHTML) words every details.reason; a plain 422 is the supplier
    refusing, with nothing changed. */
function refusalHTML(err) {
  if (err instanceof ApiError && err.status === 422 && !err.details?.reason) {
    return `<div class="r-alert r-alert--warning" role="alert" data-refusal="Refused">${icon('alert-triangle')}
      <div><strong>${esc(t('apiBookings.cancelRefused'))}</strong></div></div>`;
  }
  return cancelErrorHTML(err);
}

/** The API's terms of a cancel: free / a fee / no refund, the figures, room
    by room when the answer is per room, and what stays booked after a room
    selection. Every amount is the answer's own. The change checkout shows
    the same terms for the API booking a change replaces. */
export function termsHTML(c, b, idxs) {
  const cur = c.currency || b.currency;
  const money = (v) => fmtMoney2(Number(v) || 0, cur);
  let tone = 'danger';
  let title = 'cancel.noRefundTitle';
  if (c.is_free_cancellation) { tone = 'success'; title = 'cancel.freeTitle'; }
  else if (Number(c.refund_amount) > 0) { tone = 'warning'; title = 'cancel.partialTitle'; }
  const per = Array.isArray(c.rooms) && c.rooms.length > 0;
  const names = new Map((b.rooms || []).map((r) => [Number(r.room_index), r.room_name]));
  const roomLine = (r) => {
    let pill;
    if (r.already_cancelled) pill = `<span class="r-pill r-pill--neutral">${esc(t('roomCancel.earlier'))}</span>`;
    else if (r.is_free_cancellation) pill = `<span class="r-pill r-pill--success">${esc(t('roomCancel.roomFree'))}</span>`;
    else if (Number(r.refund_amount) > 0) pill = `<span class="r-pill r-pill--warning">${esc(t('roomCancel.roomFee'))}</span>`;
    else pill = `<span class="r-pill r-pill--danger">${esc(t('roomCancel.roomNoRefund'))}</span>`;
    const name = names.get(Number(r.room_index));
    return `<li class="r-broom${r.already_cancelled ? ' is-cancelled' : ''}" data-rc-room="${esc(r.room_index)}">
      <div class="r-broom-head"><span class="r-broom-name"><strong>${esc(roomLabel(r.room_index))}</strong>${
        name ? ` · <span class="r-break">${esc(name)}</span>` : ''}</span>${pill}</div>
      <dl class="r-dl r-dl--inline">
        <div><dt>${esc(t('cancel.penalty'))}</dt><dd class="r-num">${esc(money(r.penalty_amount))}</dd></div>
        <div><dt>${esc(t('cancel.refund'))}</dt><dd class="r-num">${esc(money(r.refund_amount))}</dd></div>
        ${r.cancel_deadline && !r.already_cancelled ? `<div><dt>${esc(t('apiBookings.deadline'))}</dt><dd class="r-num">${esc(fmtDateTimeZone(r.cancel_deadline))}</dd></div>` : ''}
      </dl></li>`;
  };
  const now = per ? c.rooms.filter((r) => !r.already_cancelled) : [];
  const earlier = per ? c.rooms.filter((r) => r.already_cancelled) : [];
  // After a room selection: the live rooms it does not name.
  const covered = new Set((idxs || []).map(Number));
  const stay = idxs ? liveRooms(b).map((r) => Number(r.room_index)).filter((i) => !covered.has(i)) : null;
  return `<div class="r-alert r-alert--${tone}" role="status">${icon(tone === 'success' ? 'check-circle' : 'alert-triangle')}
      <div><strong>${esc(t(title))}</strong></div></div>
    ${now.length ? `<div><p class="r-label">${esc(t('roomCancel.roomsTitle'))}</p><ul class="r-broom-list" data-rc-now>${now.map(roomLine).join('')}</ul></div>` : ''}
    ${earlier.length ? `<div><p class="r-label">${esc(t('roomCancel.earlierTitle'))}</p><ul class="r-broom-list" data-rc-earlier>${earlier.map(roomLine).join('')}</ul></div>` : ''}
    <dl class="r-dl" data-terms>
      <div><dt>${esc(t(per ? 'roomCancel.penaltyTotal' : 'cancel.penalty'))}</dt><dd class="r-num">${esc(money(c.penalty_amount))}</dd></div>
      <div><dt>${esc(t(per ? 'roomCancel.refundTotal' : 'cancel.refund'))}</dt><dd class="r-num"><strong>${esc(money(c.refund_amount))}</strong></dd></div>
      ${c.cancel_deadline ? `<div><dt>${esc(t('apiBookings.deadline'))}</dt><dd class="r-num">${esc(fmtDateTimeZone(c.cancel_deadline))}</dd></div>` : ''}
    </dl>
    ${stay ? `<div class="r-rc-remain" data-rc-remain><p class="r-label">${esc(t('roomCancel.remainTitle'))}</p>${stay.length
      ? `<dl class="r-dl"><div><dt>${esc(t('roomCancel.remainRooms'))}</dt><dd class="r-break">${esc(roomsLabel(stay))}</dd></div></dl>`
      : `<p class="r-hint">${esc(t('roomCancel.remainNone'))}</p>`}</div>` : ''}`;
}

/** The outcome of a cancel, shown above the re-read booking: what the answer
    says was cancelled and refunded. A replay (rooms already cancelled) reads
    as done, not as an error. */
function outcomeHTML(res, b, idxs) {
  const cur = res.currency || b.currency;
  const rooms = res.rooms || [];
  const fresh = rooms.filter((r) => !r.already_cancelled).map((r) => Number(r.room_index));
  let title;
  if (idxs && rooms.length && !fresh.length) title = t('apiBookings.cancelReplay');
  else if (res.status === 'cancelled') title = idxs ? t('roomCancel.doneAll') : t('cancel.done');
  else title = t('roomCancel.done', { rooms: roomsLabel(fresh.length ? fresh : idxs || []) });
  return `<div class="r-alert r-alert--success" role="status" data-cancel-outcome>${icon('check-circle')}<div>
    <strong>${esc(title)}</strong>
    <dl class="r-dl r-dl--inline">
      <div><dt>${esc(t('cancel.refund'))}</dt><dd class="r-num">${esc(fmtMoney2(res.refund_amount, cur))}</dd></div>
      ${res.penalty_amount != null ? `<div><dt>${esc(t('cancel.penalty'))}</dt><dd class="r-num">${esc(fmtMoney2(res.penalty_amount, cur))}</dd></div>` : ''}
    </dl>
    ${res.status !== 'cancelled' && res.active_room_count != null && res.active_total_amount != null
      ? `<p class="r-alert-detail">${esc(t('roomCancel.doneRemain', { n: res.active_room_count, total: fmtMoney2(res.active_total_amount, cur) }))}</p>` : ''}
  </div></div>`;
}

/** An unclear outcome: being checked by ArabiaBeds, nothing to do. */
function checkingHTML(err) {
  const idxs = (err.details?.rooms || []).map((r) => Number(r.room_index)).filter((i) => !isNaN(i));
  return `<div class="r-alert r-alert--info" role="status" data-cancel-checking>${icon('clock')}<div>
    <strong>${esc(t('apiBookings.checkingTitle'))}</strong><p class="r-alert-detail">${esc(t('apiBookings.checkingBody'))}</p>
    ${idxs.length ? `<p class="r-alert-detail">${esc(t('bookingRooms.title'))}: ${esc(roomsLabel(idxs))}</p>` : ''}</div></div>`;
}

async function reload(ctx, id, view) {
  const slot = ctx.main.querySelector('[data-flash]');
  slot?.insertAdjacentHTML('afterbegin', loadingHTML());
  try {
    const nb = await api.apiBooking(id);
    if (!ctx.alive()) return;
    paint(ctx, nb, view);
    view.flash = '';
    ctx.main.querySelector('[data-flash]')?.focus();
  } catch (e) {
    if (ctx.alive() && slot) slot.innerHTML = errorHTML(e);
  }
}

// ---------------------------------------------------------------------------
// Change requests
// ---------------------------------------------------------------------------

// The change request vocabulary (contract §4.5 "Change requests"); the
// apiBookings.crType_* / crStatus_* keys are built from these lists.
export const CR_TYPES = ['guest_name', 'special_request', 'other'];
export const CR_STATUSES = ['in_progress', 'finalized', 'rejected'];
const CR_TONES = { in_progress: 'warning', finalized: 'success', rejected: 'danger' };

/** The booking's change requests, oldest first; the card shows only when
    there are some or this user may file one. */
async function loadChanges(ctx, b) {
  const card = ctx.main.querySelector('[data-changes]');
  let list = [];
  let failed = null;
  try {
    list = (await api.apiChangeRequests(b.itinerary_id)).change_requests || [];
  } catch (e) { failed = e; }
  if (!ctx.alive() || !card.isConnected) return;
  if (!list.length && !b.can_modify) return;
  const bodyEl = card.querySelector('[data-changes-body]');
  if (failed) bodyEl.innerHTML = errorHTML(failed);
  else if (!list.length) bodyEl.innerHTML = `<p class="r-muted">${esc(t('apiBookings.crNone'))}</p>`;
  else bodyEl.innerHTML = `<ul class="r-broom-list" data-cr-list>${list.map((c) => changeItemHTML(c, (b.rooms || []).length > 1)).join('')}</ul>`;
  card.hidden = false;
}

function changeValue(c) {
  if (c.type === 'guest_name' && c.guest) return [c.guest.first_name, c.guest.last_name].filter(Boolean).join(' ');
  if (c.type === 'special_request') return c.special_request || '';
  return c.message || '';
}

function changeItemHTML(c, multi) {
  const value = changeValue(c);
  return `<li class="r-broom" data-cr="${esc(c.change_request_id)}">
    <div class="r-broom-head"><span class="r-broom-name"><strong>${esc(t('apiBookings.crType_' + (CR_TYPES.includes(c.type) ? c.type : 'other')))}</strong>${
      multi && c.room_index != null ? ` · ${esc(roomLabel(c.room_index))}` : ''}</span>
      <span class="r-pill r-pill--${CR_TONES[c.status] || 'neutral'}">${esc(t('apiBookings.crStatus_' + (CR_STATUSES.includes(c.status) ? c.status : 'in_progress')))}</span></div>
    ${value ? `<p class="r-prewrap r-break">${esc(value)}</p>` : ''}
    ${c.type !== 'other' && c.message ? `<p class="r-broom-facts r-prewrap r-break">${esc(c.message)}</p>` : ''}
    <dl class="r-dl r-dl--inline">
      <div><dt>${esc(t('apiBookings.crFiled'))}</dt><dd class="r-num">${esc(fmtDateTime(c.created_at))}</dd></div>
      ${c.resolved_at ? `<div><dt>${esc(t('apiBookings.crResolved'))}</dt><dd class="r-num">${esc(fmtDateTime(c.resolved_at))}</dd></div>` : ''}
    </dl>
    ${c.resolution_note ? `<p class="r-broom-facts r-prewrap r-break">${esc(t('apiBookings.crNote'))}: ${esc(c.resolution_note)}</p>` : ''}
  </li>`;
}

/** The change request form: the type, the room of a multi-room booking, the
    fields that type needs, and an optional message (required for "other"). */
function openChange(ctx, b, view, trigger) {
  const live = liveRooms(b);
  const multi = (b.rooms || []).length > 1;
  const field = (name, label, input) => `<div class="r-field" data-for="${name}"><label for="cr-${name}">${label}</label>${input}</div>`;
  const dlg = openDialog(t('apiBookings.crOpen'), `<form class="r-form" novalidate>
      <div data-error></div>
      ${field('type', esc(t('apiBookings.crTypeLabel')), `<select class="r-input" id="cr-type" name="type">${CR_TYPES.map((k) =>
        `<option value="${k}">${esc(t('apiBookings.crType_' + k))}</option>`).join('')}</select>`)}
      ${multi ? field('room_index', esc(t('booking.room')), `<select class="r-input" id="cr-room_index" name="room_index">${live.map((r) =>
        `<option value="${esc(r.room_index)}">${esc(roomLabel(r.room_index))}${r.room_name ? ` · ${esc(r.room_name)}` : ''}</option>`).join('')}</select>`) : ''}
      <div class="r-grid-2" data-show="guest_name">
        ${field('first_name', esc(t('checkout.firstName')), '<input class="r-input" id="cr-first_name" name="first_name" maxlength="100" autocomplete="off">')}
        ${field('last_name', esc(t('checkout.lastName')), '<input class="r-input" id="cr-last_name" name="last_name" maxlength="100" autocomplete="off">')}
      </div>
      <div data-show="special_request" hidden>${field('special_request', esc(t('checkout.special')),
        '<textarea class="r-input r-textarea" id="cr-special_request" name="special_request" rows="3" maxlength="2000"></textarea>')}
        <p class="r-hint">${esc(t('apiBookings.crSpecialHint'))}</p></div>
      ${field('message', `${esc(t('apiBookings.crMessage'))} <span class="r-optional" data-optional>${esc(t('common.optional'))}</span>`,
        '<textarea class="r-input r-textarea" id="cr-message" name="message" rows="3" maxlength="2000"></textarea>')}
      ${webhookNoteHTML()}
      <div class="r-form-actions">
        <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
        <button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('apiBookings.crSend'))}</span></button>
      </div></form>`);
  let done = false;
  dlg.addEventListener('close', () => {
    if (done && ctx.alive()) reload(ctx, b.itinerary_id, view);
    else if (trigger && trigger.isConnected) trigger.focus();
  });
  const form = dlg.querySelector('form');
  const sync = () => {
    const type = form.elements.type.value;
    form.querySelectorAll('[data-show]').forEach((el) => { el.hidden = el.dataset.show !== type; });
    form.querySelector('[data-optional]').hidden = type === 'other';
  };
  form.elements.type.addEventListener('change', sync);
  sync();
  form.elements.type.focus();
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const v = (n) => (form.elements[n] ? form.elements[n].value.trim() : '');
    const body = changeBody(v('type'), {
      first_name: v('first_name'), last_name: v('last_name'), special_request: v('special_request'), message: v('message'),
      room_index: multi ? v('room_index') : '',
    });
    if (body.type === 'guest_name' && !body.guest.first_name) return showFormError(form, localError('checkout.firstNameRequired', 'first_name'));
    if (body.type === 'guest_name' && !body.guest.last_name) return showFormError(form, localError('checkout.lastNameRequired', 'last_name'));
    if (body.type === 'special_request' && !body.special_request) return showFormError(form, localError('apiBookings.crRequired', 'special_request'));
    if (body.type === 'other' && !body.message) return showFormError(form, localError('apiBookings.crRequired', 'message'));
    try {
      const cr = await busy(form.querySelector('[type=submit]'), () => api.apiRequestChange(b.itinerary_id, body));
      view.flash = `<div class="r-alert r-alert--success" role="status" data-cr-outcome>${icon('check-circle')}<div>
        <strong>${esc(t(cr.status === 'finalized' ? 'apiBookings.crApplied' : 'apiBookings.crSent'))}</strong>
        <p class="r-alert-detail">${esc(t('apiBookings.crType_' + (CR_TYPES.includes(cr.type) ? cr.type : 'other')))}</p></div></div>`;
      done = true;
      dlg.close();
    } catch (err) {
      if (err.status === 400) { showFormError(form, err); return; }
      const slot = form.querySelector('[data-error]');
      slot.innerHTML = changeErrorHTML(err);
      slot.scrollIntoView({ block: 'nearest' });
    }
  });
}

/** The change request body the contract asks for per type: only that type's
    fields, the message when given, the room of a multi-room booking. */
export function changeBody(type, f) {
  const body = { type };
  if (type === 'guest_name') body.guest = { first_name: f.first_name, last_name: f.last_name };
  if (type === 'special_request') body.special_request = f.special_request;
  if (f.message) body.message = f.message;
  if (f.room_index !== '' && f.room_index !== undefined && f.room_index !== null) body.room_index = Number(f.room_index);
  return body;
}

/** A change request refusal in this screen's words (contract §4.13); any
    other error as errorHTML. */
function changeErrorHTML(err) {
  let key = '';
  if (err.status === 409) key = err.details?.reason === 'room_cancelled' ? 'apiBookings.crErrRoomCancelled' : 'apiBookings.crErrNotActive';
  else if (err.status === 422) key = 'apiBookings.crErrEnded';
  if (!key) return errorHTML(err);
  return `<div class="r-alert r-alert--warning" role="alert" data-cr-refusal>${icon('alert-triangle')}<div><strong>${esc(t(key))}</strong></div></div>`;
}
