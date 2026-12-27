/* Booking detail (/bookings/<id>): the stay, the guest (editable while the
   booking is live), the prices as the viewer's agency sees them, the voucher
   and cancellation. can_cancel / can_modify come from the server, which also
   enforces them; this screen only decides what to offer. A card booking
   (Phase F3) also shows each card the customer paid with: brand, last four
   digits, what was held, charged and refunded.

   Phase F4: a credit-paid booking of the agent's own agency can be changed
   (new dates or another room) -- the button opens the search for the same
   hotel in change mode (?change=<id>), whose Book leads to the change
   checkout (page-change.js). A booking made by a change links the one it
   replaced, and every booking lists the e-mails sent about it.

   Partial cancellation: a multi-room booking lists its rooms in the Stay
   card, each live, cancelled (date, the agency's refund and fee) or under
   review. Where the server's facts allow it (can_cancel, confirmed, two or
   more live rooms) the Rooms block offers "Cancel rooms": tick rooms ->
   terms for those rooms -> confirm -> cancel -> the outcome above a fresh
   read. Ticking every live room is the whole cancel (openCancel). The
   server decides everything; this screen only decides what to offer. */

import { t } from './i18n.js';
import {
  api, ApiError, esc, icon, fmtDay, fmtDateTime, fmtDateTimeZone, fmtMoney, fmtMoney2, fmtMoneyExact, fmtPercent, errorHTML, bookingStatusPill, voucherURL, proformaURL, invoiceURL,
  paymentPartPill,
  openDialog, showFormError, clearFormError, localError, busy, toast, loadingHTML,
} from './core.js';
import { adultsText, boardLabel, nightsText, roomGuestsText } from './search-ui.js';
import { cancelTermsHTML, hasChildren, notificationHTML, remarksHTML, roomsPartyText } from './fragments.js';
import { taxBreakdownHTML } from './taxes.js';
import { subtree } from './agency-cache.js';
import { openDisputeDialog } from './page-disputes.js';
import { toQuery, parseParams } from './search-ui.js';
import { apiChangeParam } from './change-mode.js';

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

// A message for the next render of one booking (a change hands the new
// booking's screen its outcome): booking id -> {html}. Read once.
const flashes = new Map();

/** Shows html at the top of booking id's screen the next time it renders. */
export function flashBooking(id, html) { flashes.set(String(id), html); }

export async function render(ctx) {
  const id = decodeURIComponent(location.pathname.slice('/bookings/'.length)).trim();
  if (!/^\d+$/.test(id)) { ctx.navigate('/bookings', { replace: true }); return t('nav.bookings'); }
  const [b, agencies] = await Promise.all([api.booking(id), subtree(ctx).catch(() => [])]);
  if (!ctx.alive()) return t('nav.bookings');
  paint(ctx, b, agencies);
  return b.itinerary_id ? `${b.itinerary_id} · ${b.hotel_name}` : b.hotel_name;
}

function paint(ctx, b, agencies) {
  const guest = [b.guest_first_name, b.guest_last_name].filter(Boolean).join(' ');
  const voucherOK = !!b.itinerary_id && b.status !== 'failed' && b.status !== 'pending';
  // A booking parked because some of its rooms are under review is not
  // cancelled: its other rooms stay booked (roomReviewHTML says so).
  const roomReview = hasRoomReview(b);
  const cancelled = b.status === 'cancelled' || b.status === 'cancelling' || (b.status === 'cancel_review' && !roomReview);
  const multi = (b.rooms || []).length > 1;
  // A one-room booking's bed option (rooms[0].bed_type, the supplier's wording).
  const singleBed = multi ? '' : ((b.rooms || [])[0] || {}).bed_type || '';

  const flash = flashes.get(String(b.id)) || '';
  flashes.delete(String(b.id));

  ctx.main.innerHTML = `<section class="r-page r-page--wide r-booking-page">
    <div><a class="r-link" href="/bookings" data-link>${icon('arrow-left', 'r-i--sm')}${esc(t('booking.back'))}</a></div>
    <header class="r-page-head"><div class="r-booking-head">
      <p class="r-eyebrow">${esc(t('booking.reference'))} <span class="r-mono">${esc(b.itinerary_id || '—')}</span></p>
      <h1 class="r-break">${esc(b.hotel_name)}</h1>
      <div class="r-badges">${bookingStatusPill(b.status, b.confirming)}${b.partially_cancelled ? partlyPill() : ''}${b.own_agency ? '' : `<span class="r-badge-soft">${esc(b.agency_name)}</span>`}</div>
    </div>
    ${headActionsHTML(ctx, b)}
    </header>
    <div data-flash tabindex="-1">${flash}</div>
    ${changeNoteHTML(ctx, b)}
    ${b.replaces_booking_id ? `<p class="r-alert r-alert--info">${icon('refresh')}<span>${esc(t('booking.replaces'))}
      <a class="r-link" href="/bookings/${esc(b.replaces_booking_id)}" data-link>#${esc(b.replaces_booking_id)}</a></span></p>` : ''}
    ${b.status === 'failed' && b.error ? `<div class="r-alert r-alert--danger" role="alert">${icon('alert-triangle')}
      <div><strong>${esc(t('booking.failedTitle'))}</strong><p class="r-alert-detail">${esc(b.error)}</p></div></div>` : ''}
    ${b.status === 'on_request' ? `<p class="r-alert r-alert--warning">${icon('clock')}<span>${esc(t('booking.onRequestHint'))}</span></p>` : ''}
    ${b.confirming ? `<p class="r-alert r-alert--info" data-confirming-hint>${icon('clock')}<span>${esc(t('booking.confirmingHint'))}</span></p>` : ''}
    ${cancelled ? cancelledHTML(b) : ''}
    ${roomReview ? roomReviewHTML(b) : ''}
    <div class="r-booking-grid">
      <div class="r-stack">
        <section class="r-card r-stack" aria-labelledby="stay-title">
          <h2 class="r-card-title" id="stay-title">${icon('bed')}<span>${esc(t('booking.stayTitle'))}</span></h2>
          <dl class="r-dl">
            ${b.itinerary_id && !cancelled ? `<div><dt>${esc(t('booking.hcn'))}</dt><dd class="r-break">${b.hcn
              ? `<strong class="r-num" data-hcn>${esc(b.hcn)}</strong>` : `<span class="r-muted">${esc(t('booking.hcnPending'))}</span>`}</dd></div>` : ''}
            ${multi ? '' : `<div><dt>${esc(t('booking.room'))}</dt><dd class="r-break">${esc(b.room_name || t('search.roomUnnamed'))}</dd></div>
            <div><dt>${esc(t('booking.board'))}</dt><dd>${esc(boardLabel(b.board_type))}${
              b.board_name && b.board_name.toLowerCase() !== boardLabel(b.board_type).toLowerCase() ? ` <small class="r-muted">(${esc(b.board_name)})</small>` : ''}</dd></div>
            ${singleBed ? `<div data-bed-type><dt>${esc(t('bed.label'))}</dt><dd class="r-break">${esc(singleBed)}</dd></div>` : ''}`}
            <div><dt>${esc(t('booking.checkin'))}</dt><dd class="r-num">${esc(fmtDay(b.checkin))}</dd></div>
            <div><dt>${esc(t('booking.checkout'))}</dt><dd class="r-num">${esc(fmtDay(b.checkout))}</dd></div>
            <div><dt>${esc(t('booking.stay'))}</dt><dd>${esc(nightsText(b.nights))} · ${esc(multi || hasChildren(b.rooms) ? roomsPartyText(b.rooms) : adultsText(b.adults))}</dd></div>
          </dl>
          ${multi ? `<div class="r-brooms" data-rooms aria-labelledby="rooms-title">${roomsBlockHTML(ctx, b, null)}</div>` : ''}
          <div class="r-terms">${cancelTermsHTML(b.refundability, cancelled ? null : b.cancel_deadline, true, cancelled ? null : b.cancel_schedule,
            { currency: b.currency, net: true, netKey: 'sched.yourCost', nowKey: 'sched.fromNow' })}</div>
        </section>
        ${remarksHTML(b.remarks)}
        <section class="r-card r-stack" aria-labelledby="guest-title" data-guest>${guestHTML(b, guest)}</section>
        <section class="r-card r-stack" aria-labelledby="meta-title">
          <h2 class="r-card-title" id="meta-title">${icon('file-text')}<span>${esc(t('booking.recordTitle'))}</span></h2>
          <dl class="r-dl">
            <div><dt>${esc(t('booking.bookedBy'))}</dt><dd class="r-break">${esc(b.user_name || '—')}</dd></div>
            <div><dt>${esc(t('booking.agency'))}</dt><dd class="r-break">${esc(b.agency_name)}</dd></div>
            <div><dt>${esc(t('booking.created'))}</dt><dd class="r-num">${esc(fmtDateTime(b.created_at))}</dd></div>
            <div><dt>${esc(t('booking.updated'))}</dt><dd class="r-num">${esc(fmtDateTime(b.updated_at))}</dd></div>
          </dl>
        </section>
      </div>
      <div class="r-stack">
        <section class="r-card r-stack" aria-labelledby="price-title">
          <h2 class="r-card-title" id="price-title">${icon('receipt')}<span>${esc(t('booking.priceTitle'))}</span></h2>
          ${priceHTML(ctx, b, agencies)}
        </section>
        ${paymentHTML(b)}
        ${voucherOK ? documentsHTML(b) : ''}
        ${voucherOK ? voucherHTML(ctx, b) : ''}
        <section class="r-card r-stack" aria-labelledby="notif-title" data-notifs>
          <h2 class="r-card-title" id="notif-title">${icon('mail')}<span>${esc(t('notifs.title'))}</span></h2>
          <div data-notifs-body><div class="r-loading r-loading--inline"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('common.loading'))}</span></div></div>
        </section>
      </div>
    </div>
  </section>`;

  const main = ctx.main;
  main.querySelector('[data-cancel]')?.addEventListener('click', (e) => openCancel(ctx, b, e.currentTarget));
  main.querySelector('[data-dispute]')?.addEventListener('click', () => openDisputeDialog(ctx, b));
  wireRooms(ctx, b);
  wireGuest(ctx, b, agencies);
  wireVoucher(ctx, main, b);
  pollOnRequest(ctx, b);
  pollConfirming(ctx, b);
  loadNotifications(ctx, b);
}

/** An on-request booking is confirmed by the hotel later; the page used to
    keep showing "on request" until the agent reloaded it. While the booking
    waits, ask again every minute (only while this screen is open) and repaint
    once the status moves. */
const ON_REQUEST_POLL_MS = 60000;
function pollOnRequest(ctx, b) {
  if (b.status !== 'on_request') return;
  setTimeout(async () => {
    if (!ctx.alive() || !ctx.main.querySelector('[data-voucher]')) return;
    try {
      const [nb, agencies] = await Promise.all([api.booking(b.id), subtree(ctx).catch(() => [])]);
      if (!ctx.alive()) return;
      if (nb.status !== 'on_request') {
        paint(ctx, nb, agencies);
        return;
      }
    } catch { /* try again next time */ }
    pollOnRequest(ctx, b);
  }, ON_REQUEST_POLL_MS);
}

/** A booking being confirmed with the supplier settles within minutes (the
    read itself settles it on the server): ask again every 20 s while this
    screen is open and repaint once it is no longer confirming. */
const CONFIRMING_POLL_MS = 20000;
function pollConfirming(ctx, b) {
  if (!b.confirming) return;
  setTimeout(async () => {
    if (!ctx.alive() || !ctx.main.querySelector('[data-confirming-hint]')) return;
    try {
      const [nb, agencies] = await Promise.all([api.booking(b.id), subtree(ctx).catch(() => [])]);
      if (!ctx.alive()) return;
      if (!nb.confirming) {
        paint(ctx, nb, agencies);
        return;
      }
    } catch { /* try again next time */ }
    pollConfirming(ctx, b);
  }, CONFIRMING_POLL_MS);
}

/** Whether the change button is offered, and in which state: 'on' (a
    credit-paid booking of the agent's own agency), 'card' (shown disabled
    with the reason), or '' (not offered). The server checks the same. */
function changeState(ctx, b) {
  // A room under review parks the booking (cancel_review): the server refuses
  // a change then, and can_modify is already false; the check is explicit.
  if (!b.can_modify || !b.own_agency || !ctx.can('search') || !ctx.can('book') || hasRoomReview(b)) return '';
  return b.payment_method === 'credit' ? 'on' : 'card';
}

/** The search for the same hotel, the same party and the current dates, in
    change mode. */
export function changeSearchURL(b) {
  const p = parseParams('');
  return `/search?${toQuery({
    ...p, d: b.hotel_name, pid: b.property_id, rid: '', ci: b.checkin, co: b.checkout, change: String(b.id),
    party: changeParty(b),
  })}`;
}

/** The party a change searches for: every room of a multi-room booking that
    is still booked, in room order (a cancelled room is not replaced -- the
    change cancels only the rooms that remain), else the booking's adults in
    one room. The new quote numbers its rooms from 0 in this order; nothing
    the change sends names an old room index. */
export function changeParty(b) {
  const rooms = b.rooms || [];
  if (rooms.length > 1) {
    return rooms.filter((r) => r.status !== 'cancelled')
      .map((r) => ({ adults: r.adults, ages: (r.children_ages || []).slice() }));
  }
  return [{ adults: Number(b.adults) || 2, ages: [] }];
}

/** The change-mode search of an API booking (contract §4.13 "Changing an
    API booking"): the same hotel, its dates and the party of its live rooms;
    Book then leads to the API branch of the change checkout. */
export function apiChangeSearchURL(b) {
  const p = parseParams('');
  return `/search?${toQuery({
    ...p, d: b.hotel_name, pid: b.property_id, rid: '', ci: b.checkin, co: b.checkout,
    change: apiChangeParam(b.itinerary_id), party: apiChangeParty(b),
  })}`;
}

/** An API booking's party: every room still booked, in room order, with its
    children (an API room carries its own adults and ages); else the
    booking's adults in one room. */
export function apiChangeParty(b) {
  const live = (b.rooms || []).filter((r) => r.status !== 'cancelled');
  if (live.length) return live.map((r) => ({ adults: Number(r.adults) || 1, ages: (r.children_ages || []).slice() }));
  return [{ adults: Number(b.adults) || 2, ages: [] }];
}

function headActionsHTML(ctx, b) {
  const st = changeState(ctx, b);
  const change = st === 'on'
    ? `<a class="r-btn r-btn--outline" href="${esc(changeSearchURL(b))}" data-link data-change>${icon('calendar')}<span>${esc(t('change.button'))}</span></a>`
    : st === 'card'
      ? `<button type="button" class="r-btn r-btn--outline" disabled aria-describedby="change-card-note">${icon('calendar')}<span>${esc(t('change.button'))}</span></button>`
      : '';
  const cancel = b.can_cancel ? `<button type="button" class="r-btn r-btn--danger-outline" data-cancel>${icon('x-circle')}<span>${esc(wholeCancelLabel(b))}</span></button>` : '';
  const dispute = disputeOK(ctx, b)
    ? `<button type="button" class="r-btn r-btn--outline" data-dispute>${icon('flag')}<span>${esc(t('dispute.report'))}</span></button>` : '';
  const disputes = b.status !== 'failed' && b.status !== 'pending'
    ? `<a class="r-btn r-btn--ghost" href="/disputes?booking_id=${esc(b.id)}" data-link>${esc(t('dispute.seeAll'))}</a>` : '';
  return change || cancel || dispute ? `<div class="r-head-actions">${change}${cancel}${dispute}${disputes}</div>` : '';
}

/** Reporting a problem needs the dispute permission and a booking that was made. */
function disputeOK(ctx, b) {
  return ctx.can('dispute') && b.status !== 'failed' && b.status !== 'pending';
}

function changeNoteHTML(ctx, b) {
  const st = changeState(ctx, b);
  // A change after a partial cancel replaces only the rooms that remain.
  const partly = st && b.partially_cancelled
    ? `<p class="r-note" data-change-partly>${icon('info', 'r-i--sm')}<span>${esc(t('change.partlyNote'))}</span></p>` : '';
  if (st !== 'card') return partly;
  return `<p class="r-note" id="change-card-note">${icon('info', 'r-i--sm')}<span>${esc(t('change.cardPaid'))}</span></p>${partly}`;
}

/** The e-mails sent about the booking, oldest first. Loaded after the page
    paints: the record is useful, not urgent. */
async function loadNotifications(ctx, b) {
  const body = ctx.main.querySelector('[data-notifs-body]');
  let list;
  try {
    list = (await api.bookingNotifications(b.id)).notifications || [];
  } catch (e) {
    if (ctx.alive() && body.isConnected) body.innerHTML = errorHTML(e);
    return;
  }
  if (!ctx.alive() || !body.isConnected) return;
  if (!list.length) {
    body.innerHTML = `<p class="r-muted">${esc(t('notifs.none'))}</p>`;
    return;
  }
  body.innerHTML = `<ul class="r-notifs">${list.map(notificationHTML).join('')}</ul>`;
}

function cancelledHTML(b) {
  const refund = b.agency_refund;
  return `<div class="r-alert r-alert--neutral">${icon('x-circle')}<div>
    <strong>${esc(t(b.status === 'cancelling' ? 'booking.cancellingTitle' : b.status === 'cancel_review' ? 'booking.cancelReviewTitle' : 'booking.cancelledTitle'))}</strong>
    <dl class="r-dl r-dl--inline">
      ${b.cancelled_at ? `<div><dt>${esc(t('booking.cancelledAt'))}</dt><dd class="r-num">${esc(fmtDateTime(b.cancelled_at))}</dd></div>` : ''}
      ${b.cancelled_by ? `<div><dt>${esc(t('booking.cancelledBy'))}</dt><dd class="r-break">${esc(b.cancelled_by)}</dd></div>` : ''}
      ${refund !== null && refund !== undefined ? `<div><dt>${esc(t('booking.agencyRefund'))}</dt><dd class="r-num">${esc(fmtMoney(refund, b.currency))}</dd></div>` : ''}
      ${isCard(b) ? `<div><dt>${esc(t('booking.cardRefundedTotal'))}</dt><dd class="r-num">${esc(fmtMoneyExact(cardRefunded(b), b.currency))}</dd></div>` : ''}
    </dl></div></div>`;
}

const isCard = (b) => b.payment_method === 'card';

/** What went back to the customer's cards so far, booking currency. */
function cardRefunded(b) {
  const parts = (b.payment && b.payment.parts) || [];
  return Math.round(parts.reduce((sum, p) => sum + (Number(p.refunded_amount) || 0), 0) * 100) / 100;
}

const BRANDS = {
  visa: 'Visa', mastercard: 'Mastercard', amex: 'American Express', discover: 'Discover', diners: 'Diners Club',
  jcb: 'JCB', unionpay: 'UnionPay', troy: 'Troy',
};

/** How the booking was paid: agency credit, or the customer's card(s). */
function paymentHTML(b) {
  const head = (ic) => `<h2 class="r-card-title" id="payment-title">${icon(ic)}<span>${esc(t('booking.payment'))}</span></h2>`;
  if (!isCard(b)) {
    return `<section class="r-card r-stack" aria-labelledby="payment-title">${head('wallet')}
      <dl class="r-dl"><div><dt>${esc(t('booking.paymentMethod'))}</dt><dd>${esc(t('booking.paidCredit'))}</dd></div></dl>
      <p class="r-hint">${esc(t('booking.creditPaidHint'))}</p></section>`;
  }
  const p = b.payment || {};
  const parts = p.parts || [];
  const cur = p.currency || b.currency;
  return `<section class="r-card r-stack" aria-labelledby="payment-title">${head('credit-card')}
    <dl class="r-dl">
      <div><dt>${esc(t('booking.paymentMethod'))}</dt><dd>${esc(parts.length > 1 ? t('booking.paidSplit', { n: parts.length }) : t('booking.paidCard'))}</dd></div>
      ${p.total !== undefined ? `<div><dt>${esc(t('booking.cardTotal'))}</dt><dd class="r-num">${esc(fmtMoneyExact(p.total, cur))}</dd></div>` : ''}
    </dl>
    ${p.status === 'capture_failed' ? `<p class="r-alert r-alert--warning" role="status">${icon('alert-triangle')}<span>${esc(t('booking.captureFailed'))}</span></p>` : ''}
    ${parts.length ? `<ul class="r-cardparts">${parts.map((part) => cardPartHTML(part, cur)).join('')}</ul>` : ''}
    <p class="r-hint">${esc(t('booking.cardPaidHint'))}</p>
  </section>`;
}

function cardPartHTML(part, cur) {
  const c = part.currency || cur;
  const brand = BRANDS[String(part.card_brand || '').toLowerCase()] || part.card_brand || t('booking.cardN', { n: part.seq });
  const captured = Number(part.captured_amount) || 0;
  const refunded = Number(part.refunded_amount) || 0;
  const pill = captured > 0 && refunded >= captured
    ? `<span class="r-pill r-pill--neutral">${esc(t('booking.cardRefundedPill'))}</span>`
    : paymentPartPill(part.status);
  return `<li class="r-cardpart">
    <div class="r-cardpart-head">
      <span class="r-cardpart-card">${icon('credit-card', 'r-i--sm')}<strong class="r-break">${esc(brand)}</strong>${
        part.card_last4 ? `<span class="r-mono" aria-label="${esc(t('booking.cardEnding', { last4: part.card_last4 }))}">•••• ${esc(part.card_last4)}</span>` : ''}</span>
      ${pill}
    </div>
    <dl class="r-dl r-dl--inline">
      <div><dt>${esc(t('booking.cardAmount'))}</dt><dd class="r-num">${esc(fmtMoneyExact(part.amount, c))}</dd></div>
      <div><dt>${esc(t('booking.cardCaptured'))}</dt><dd class="r-num">${esc(fmtMoneyExact(captured, c))}</dd></div>
      ${refunded > 0 ? `<div><dt>${esc(t('booking.cardRefunded'))}</dt><dd class="r-num">${esc(fmtMoneyExact(refunded, c))}</dd></div>` : ''}
    </dl>
  </li>`;
}

function guestHTML(b, guest) {
  return `<div class="r-card-head">
      <h2 class="r-card-title" id="guest-title">${icon('user')}<span>${esc(t('booking.guestTitle'))}</span></h2>
      ${b.can_modify ? `<button type="button" class="r-btn r-btn--outline r-btn--sm" data-edit-guest>${icon('edit-2')}<span>${esc(t('booking.editGuest'))}</span></button>` : ''}
    </div>
    <dl class="r-dl">
      <div><dt>${esc(t('booking.guestName'))}</dt><dd class="r-break">${esc(guest || '—')}</dd></div>
      <div><dt>${esc(t('checkout.email'))}</dt><dd class="r-break">${b.guest_email ? `<a href="mailto:${esc(b.guest_email)}">${esc(b.guest_email)}</a>` : '—'}</dd></div>
      <div><dt>${esc(t('checkout.phone'))}</dt><dd class="r-break">${esc(b.guest_phone || '—')}</dd></div>
    </dl>
    ${b.special_requests ? `<div><p class="r-label">${esc(t('checkout.special'))}</p><p class="r-prewrap">${esc(b.special_requests)}</p></div>` : ''}`;
}

/** Inline guest editor: the card itself becomes the form. */
function wireGuest(ctx, b, agencies) {
  const card = ctx.main.querySelector('[data-guest]');
  card.addEventListener('click', (e) => {
    if (e.target.closest('[data-edit-guest]')) openGuestForm();
    if (e.target.closest('[data-guest-cancel]')) card.innerHTML = guestHTML(b, [b.guest_first_name, b.guest_last_name].filter(Boolean).join(' '));
  });
  function openGuestForm() {
    const f = (name, label, type, value, req) => `<div class="r-field"><label for="g-${name}">${esc(label)}${
      req ? '' : ` <span class="r-optional">${esc(t('common.optional'))}</span>`}</label>
      <input class="r-input" id="g-${name}" name="${name}" type="${type}" value="${esc(value)}" maxlength="${name === 'phone' ? 40 : 100}" autocomplete="off"></div>`;
    card.innerHTML = `<h2 class="r-card-title" id="guest-title">${icon('user')}<span>${esc(t('booking.editGuest'))}</span></h2>
      <form class="r-form" novalidate>
        <div data-error></div>
        <p class="r-hint">${esc(t('booking.editGuestHint'))}</p>
        <div class="r-grid-2">
          ${f('first_name', t('checkout.firstName'), 'text', b.guest_first_name, true)}
          ${f('last_name', t('checkout.lastName'), 'text', b.guest_last_name, true)}
          ${f('email', t('checkout.email'), 'email', b.guest_email, true)}
          ${f('phone', t('checkout.phone'), 'tel', b.guest_phone, false)}
        </div>
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-guest-cancel>${esc(t('common.cancel'))}</button>
          <button type="submit" class="r-btn r-btn--primary">${icon('save')}<span>${esc(t('common.save'))}</span></button>
        </div></form>`;
    const form = card.querySelector('form');
    form.first_name.focus();
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      clearFormError(form);
      const g = {
        first_name: form.first_name.value.trim(), last_name: form.last_name.value.trim(),
        email: form.email.value.trim(), phone: form.phone.value.trim(),
      };
      if (!g.first_name) return showFormError(form, localError('checkout.firstNameRequired', 'first_name'));
      if (!g.last_name) return showFormError(form, localError('checkout.lastNameRequired', 'last_name'));
      if (!EMAIL.test(g.email)) return showFormError(form, localError('checkout.emailInvalid', 'email'));
      try {
        const next = await busy(form.querySelector('[type=submit]'), () => api.updateGuest(b.id, g));
        if (!ctx.alive()) return;
        toast(t('booking.guestSaved'));
        paint(ctx, next, agencies);
      } catch (err) { showFormError(form, err); }
    });
  }
}

/** The sale total, what the viewer's agency pays, and -- for finance -- each
    level of the chain below the viewer. */
function priceHTML(ctx, b, agencies) {
  const names = new Map((agencies || []).map((a) => [a.id, a.name]));
  names.set(ctx.me.agency.id, ctx.me.agency.name);
  names.set(b.agency_id, b.agency_name);
  const chain = ctx.can('view_finance') && Array.isArray(b.chain) && b.chain.length > 1 ? b.chain : null;
  const partly = !!b.partially_cancelled;
  return `<div class="r-sum-price r-sum-price--left">
      <span class="r-muted">${esc(t(partly ? 'booking.saleTotalBooked' : 'booking.saleTotal'))}</span>
      <span class="r-price r-price--xl r-num">${esc(partly ? fmtMoney2(b.sale_total, b.currency) : fmtMoney(b.sale_total, b.currency))}</span>
      ${Number(b.markup_percent) > 0 ? `<span class="r-muted">${esc(t('booking.markup', { pct: fmtPercent(b.markup_percent) }))}</span>` : ''}
    </div>
    ${partly ? remainingPriceHTML(b) : ''}
    ${taxBreakdownHTML(b.taxes)}
    <dl class="r-dl">
      <div><dt>${esc(t(partly ? 'booking.yourCostBooked' : 'booking.yourCost'))}</dt><dd class="r-num"><strong>${esc(partly ? fmtMoney2(b.my_cost, b.currency) : fmtMoney(b.my_cost, b.currency))}</strong></dd></div>
      ${partly ? '' : b.own_agency && Number(b.sale_total) > Number(b.my_cost) ? `<div><dt>${esc(t('booking.yourMargin'))}</dt>
        <dd class="r-num">${esc(fmtMoney(Number(b.sale_total) - Number(b.my_cost), b.currency))}</dd></div>` : ''}
      ${partly && b.active_my_cost != null ? `<div data-active-cost><dt>${esc(t('booking.yourCostRemaining'))}</dt>
        <dd class="r-num"><strong>${esc(fmtMoney2(b.active_my_cost, b.currency))}</strong></dd></div>` : ''}
      ${partly && b.own_agency && b.active_my_cost != null && Number(b.active_sale_total) > Number(b.active_my_cost)
        ? `<div><dt>${esc(t('booking.yourMarginRemaining'))}</dt>
        <dd class="r-num">${esc(fmtMoney2(Number(b.active_sale_total) - Number(b.active_my_cost), b.currency))}</dd></div>` : ''}
    </dl>
    ${chain ? `<details class="r-chain"><summary>${icon('layers', 'r-i--sm')}<span>${esc(t('booking.chainTitle'))}</span></summary>
      <p class="r-hint">${esc(t('booking.chainHint'))}</p>
      <ul class="r-chain-list">${chain.map((c) => `<li>
        <span class="r-break">${esc(names.get(c.agency_id) || t('booking.agencyN', { id: c.agency_id }))}</span>
        <span class="r-num"><strong>${esc(fmtMoney(c.net_total, b.currency))}</strong>${
          c.credit_currency && c.credit_currency !== b.currency ? ` <small class="r-muted">(${esc(fmtMoney(c.credit_amount, c.credit_currency))})</small>` : ''}</span>
      </li>`).join('')}</ul></details>` : ''}`;
}

/** Documents: the proforma (generated by the platform at once, for every
    booking the supplier accepted) and the invoice (issued by finance after
    check-out and uploaded by ArabiaBeds). Plain links, like the voucher. */
function documentsHTML(b) {
  const inv = b.invoice;
  const proforma = `<li class="r-doc">
      <div><strong>${esc(t('docs.proforma'))}</strong><p class="r-hint">${esc(t('docs.proformaHint'))}</p>${
        b.partially_cancelled ? `<p class="r-hint" data-proforma-partly>${esc(t('docs.proformaPartlyHint'))}</p>` : ''}</div>
      <div class="r-form-actions r-form-actions--start">
        <a class="r-btn r-btn--outline r-btn--sm" href="${esc(proformaURL(b.id))}" target="_blank" rel="noopener">${icon('external-link', 'r-i--sm')}<span>${esc(t('docs.open'))}</span></a>
        <a class="r-btn r-btn--outline r-btn--sm" href="${esc(proformaURL(b.id, { download: true }))}" target="_blank" rel="noopener">${icon('download', 'r-i--sm')}<span>${esc(t('docs.download'))}</span></a>
      </div></li>`;
  const invoice = inv && inv.has_file
    ? `<li class="r-doc">
      <div><strong>${esc(t('docs.invoice'))}</strong>
        <p class="r-hint">${esc(t('docs.invoiceDetails', { number: inv.invoice_number, date: fmtDay(inv.invoice_date), amount: fmtMoneyExact(inv.amount, inv.currency) }))}</p></div>
      <div class="r-form-actions r-form-actions--start">
        <a class="r-btn r-btn--primary r-btn--sm" data-doc-invoice href="${esc(invoiceURL(b.id))}" target="_blank" rel="noopener">${icon('external-link', 'r-i--sm')}<span>${esc(t('docs.open'))}</span></a>
        <a class="r-btn r-btn--outline r-btn--sm" href="${esc(invoiceURL(b.id, { download: true }))}" target="_blank" rel="noopener">${icon('download', 'r-i--sm')}<span>${esc(t('docs.download'))}</span></a>
      </div></li>`
    : `<li class="r-doc">
      <div><strong>${esc(t('docs.invoice'))}</strong><p class="r-hint" data-doc-invoice-pending>${esc(t('docs.invoicePending'))}</p></div></li>`;
  return `<section class="r-card r-stack" aria-labelledby="docs-title" data-documents>
    <h2 class="r-card-title" id="docs-title">${icon('file-text')}<span>${esc(t('docs.title'))}</span></h2>
    <ul class="r-doc-list">${proforma}${invoice}</ul>
  </section>`;
}

function voucherHTML(ctx, b) {
  return `<section class="r-card r-stack" aria-labelledby="voucher-title" data-voucher>
    <h2 class="r-card-title" id="voucher-title">${icon('printer')}<span>${esc(t('voucher.title'))}</span></h2>
    <p class="r-hint">${esc(t('voucher.intro'))}</p>
    ${b.partially_cancelled ? `<p class="r-hint" data-voucher-partly>${esc(t('voucher.partlyHint'))}</p>` : ''}
    <div class="r-field"><label for="v-lang">${esc(t('voucher.language'))}</label>
      <select class="r-input" id="v-lang" name="lang">
        <option value="">${esc(t('lang.agencyDefault'))}</option>
        <option value="tr">${esc(t('lang.tr'))}</option>
        <option value="en">${esc(t('lang.en'))}</option>
      </select></div>
    <label class="r-check"><input type="checkbox" name="price"><span>${esc(t('voucher.showPrice'))}</span></label>
    <div class="r-form-actions r-form-actions--start">
      <a class="r-btn r-btn--primary" data-v-open target="_blank" rel="noopener">${icon('external-link')}<span>${esc(t('voucher.open'))}</span></a>
      <a class="r-btn r-btn--outline" data-v-download target="_blank" rel="noopener">${icon('download')}<span>${esc(t('voucher.download'))}</span></a>
    </div>
    ${b.status === 'on_request' ? `<p class="r-hint">${esc(t('voucher.onRequestHint'))}</p>` : ''}
    <form class="r-form" data-v-share novalidate>
      <div data-v-share-msg role="status"></div>
      <div class="r-field"><label for="v-email">${esc(t('voucher.shareEmail'))}</label>
        <input class="r-input" id="v-email" name="email" type="email" autocomplete="off" maxlength="254" value="${esc(b.guest_email || '')}">
        <p class="r-hint">${esc(t('voucher.shareHint'))}</p></div>
      <div class="r-form-actions r-form-actions--start">
        <button type="submit" class="r-btn r-btn--outline">${icon('send')}<span>${esc(t('voucher.send'))}</span></button>
      </div>
    </form>
  </section>`;
}

function wireVoucher(ctx, main, b) {
  const box = main.querySelector('[data-voucher]');
  if (!box) return;
  const lang = box.querySelector('[name=lang]');
  const price = box.querySelector('[name=price]');
  const update = () => {
    const opts = { lang: lang.value, price: price.checked };
    box.querySelector('[data-v-open]').href = voucherURL(b.id, opts);
    box.querySelector('[data-v-download]').href = voucherURL(b.id, { ...opts, download: true });
  };
  box.addEventListener('change', update);
  update();

  // Send the voucher to the customer: the same language and price options as
  // the download; the mail is queued server-side and recorded under E-mails.
  const form = box.querySelector('[data-v-share]');
  const msg = box.querySelector('[data-v-share-msg]');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const email = form.elements.email.value.trim();
    if (!email) { msg.innerHTML = errorHTML(localError('voucher.shareEmailRequired', 'email')); return; }
    try {
      await busy(form.querySelector('[type=submit]'), () => api.shareVoucher(b.id, { email, lang: lang.value, show_price: price.checked }));
      msg.innerHTML = `<p class="r-alert r-alert--success">${icon('check')}<span>${esc(t('voucher.shareQueued', { email }))}</span></p>`;
      // The e-mail history now has a row for it.
      setTimeout(() => { if (ctx.alive()) loadNotifications(ctx, b); }, 4000);
    } catch (err) { msg.innerHTML = errorHTML(err); }
  });
}

/** Cancel: ask the supplier what it costs now, explain it in the agency's
    terms, then cancel on an explicit second click. On a partly cancelled
    booking the same flow cancels the rooms that remain (the server answers
    its room-path terms, which termsHTML lists room by room). */
function openCancel(ctx, b, trigger) {
  const rest = !!b.partially_cancelled;
  const dlg = openDialog(rest ? wholeCancelLabel(b) : t('cancel.title'), `<div class="r-stack" data-body>
    <div class="r-loading r-loading--inline"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('cancel.asking'))}</span></div></div>`);
  const body = dlg.querySelector('[data-body]');
  let done = false;
  dlg.addEventListener('close', () => {
    if (done && ctx.alive()) reload(ctx, b.id, true);
    else refocus(trigger);
  });

  (async () => {
    let terms;
    try {
      terms = await api.cancellation(b.id);
    } catch (e) {
      if (!dlg.open) return;
      if (e.status === 409) done = true;
      body.innerHTML = `${cancelErrorHTML(e)}<div class="r-form-actions"><button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.close'))}</button></div>`;
      return;
    }
    if (!dlg.open) return;
    body.innerHTML = `${termsHTML(terms, b)}
      <form class="r-form" novalidate>
        <div data-error></div>
        <div class="r-field"><label for="x-reason">${esc(t('cancel.reason'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
          <textarea class="r-input r-textarea" id="x-reason" name="reason" rows="2" maxlength="500"></textarea></div>
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('cancel.keep'))}</button>
          <button type="submit" class="r-btn r-btn--danger">${icon('x-circle')}<span>${esc(t(rest ? 'cancel.confirmRest' : 'cancel.confirm'))}</span></button>
        </div></form>`;
    const form = body.querySelector('form');
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      clearFormError(form);
      try {
        const res = await busy(form.querySelector('[type=submit]'), () => api.cancelBooking(b.id, form.reason.value.trim()));
        done = true;
        toast(t(res.status === 'cancelling' ? 'cancel.requested' : 'cancel.done'));
        dlg.close();
      } catch (err) {
        if (await underReview(b, err)) { done = true; dlg.close(); return; }
        showCancelError(form, err);
        // Already cancelled elsewhere: the page is stale either way.
        if (err.status === 409) done = true;
      }
    });
  })();
}

export function termsHTML(c, b) {
  // The room path (some rooms, or what remains of a partly cancelled
  // booking) answers per-room lines; an untouched booking's whole cancel
  // renders exactly as it always did.
  if (Array.isArray(c.rooms) && c.rooms.length) return roomTermsHTML(c, b);
  const cur = c.currency;
  let tone = 'info';
  let title;
  let line;
  if (c.in_buffer) {
    tone = 'danger';
    title = t('cancel.bufferTitle');
    line = t('cancel.buffer');
  } else if (c.free) {
    tone = 'success';
    title = t('cancel.freeTitle');
    line = t('cancel.free', { refund: fmtMoney(c.refund, cur) });
  } else if (Number(c.refund) > 0) {
    tone = 'warning';
    title = t('cancel.partialTitle');
    line = t('cancel.partial', { penalty: fmtMoney(c.penalty, cur), refund: fmtMoney(c.refund, cur) });
  } else {
    tone = 'danger';
    title = t('cancel.noRefundTitle');
    line = t('cancel.noRefund');
  }
  return `<div class="r-alert r-alert--${tone}" role="status">${icon(tone === 'success' ? 'check-circle' : 'alert-triangle')}
      <div><strong>${esc(title)}</strong><p class="r-alert-detail">${esc(line)}</p></div></div>
    <dl class="r-dl">
      <div><dt>${esc(t('cancel.penalty'))}</dt><dd class="r-num">${esc(fmtMoney(c.penalty, cur))}</dd></div>
      <div><dt>${esc(t('cancel.refund'))}</dt><dd class="r-num"><strong>${esc(fmtMoney(c.refund, cur))}</strong></dd></div>
      ${c.cancel_deadline ? `<div><dt>${esc(t('cancel.deadline'))}</dt><dd class="r-num">${esc(fmtDateTimeZone(c.cancel_deadline))}</dd></div>` : ''}
    </dl>
    ${isCard(b) ? `<div class="r-cardrefund">
      <dl class="r-dl"><div><dt>${icon('credit-card', 'r-i--sm')}${esc(t('cancel.cardRefund'))}</dt>
        <dd class="r-num"><strong>${esc(fmtMoneyExact(Number(c.card_refund) || 0, cur))}</strong></dd></div></dl>
      <p class="r-hint">${esc(Number(c.card_refund) > 0 ? t('cancel.cardRefundHint') : t('cancel.cardNoRefund'))}</p></div>` : ''}`;
}

async function reload(ctx, id, focusTop) {
  ctx.main.querySelector('[data-flash]')?.insertAdjacentHTML('afterbegin', loadingHTML());
  try {
    const [b, agencies] = await Promise.all([api.booking(id), subtree(ctx).catch(() => [])]);
    if (!ctx.alive()) return;
    paint(ctx, b, agencies);
    // The dialog's trigger is gone with the repaint: the outcome (or the
    // top of the page) takes the focus instead.
    if (focusTop) ctx.main.querySelector('[data-flash]')?.focus();
  } catch (e) {
    if (ctx.alive()) ctx.main.querySelector('[data-flash]').innerHTML = errorHTML(e);
  }
}

function refocus(el) {
  if (el && el.isConnected && !el.disabled) el.focus();
}

// ---------------------------------------------------------------------------
// Rooms of a multi-room booking, and cancelling some of them
// ---------------------------------------------------------------------------

const isRoomCancelled = (r) => r.status === 'cancelled';
const isRoomReview = (r) => r.status === 'cancel_review';
const hasRoomReview = (b) => (b.rooms || []).some(isRoomReview);
const liveRooms = (b) => (b.rooms || []).filter((r) => !isRoomCancelled(r));
const roomLabel = (idx) => t('party.roomN', { n: Number(idx) + 1 });
const roomsLabel = (idxs) => idxs.map(roomLabel).join(', ');

function partlyPill() {
  return `<span class="r-pill r-pill--warning" data-partly>${esc(t('booking.partlyCancelled'))}</span>`;
}

/** The whole-cancel button's words: on a partly cancelled booking it
    cancels the rooms that remain. */
function wholeCancelLabel(b) {
  if (!b.partially_cancelled) return t('booking.cancel');
  const n = liveRooms(b).length;
  return n === 1 ? t('booking.cancelRest1') : t('booking.cancelRestN', { n });
}

/** Whether the Rooms block offers cancelling some rooms: 'on'; the i18n key
    of the reason it is shown disabled with; or '' (not offered). Mirrors the
    contract: can_cancel + status confirmed + at least two live rooms. A
    supplier that cannot cancel rooms is only known from the terms call. */
function roomCancelGate(ctx, b) {
  if ((b.rooms || []).length < 2 || !ctx.can('cancel')) return '';
  if (hasRoomReview(b)) return 'bookingRooms.offReview';
  if (!b.can_cancel) return '';
  if (b.status === 'on_request') return 'bookingRooms.offOnRequest';
  if (b.status !== 'confirmed' || liveRooms(b).length < 2) return '';
  return 'on';
}

/** The Rooms block of the Stay card. sel is null (reading) or the Set of
    the room indexes ticked (choosing rooms to cancel). */
function roomsBlockHTML(ctx, b, sel) {
  const gate = roomCancelGate(ctx, b);
  const stateful = (b.rooms || []).some((r) => r.status);
  const label = `${icon('x-circle', 'r-i--sm')}<span>${esc(t('bookingRooms.select'))}</span>`;
  let control = '';
  if (gate === 'on' && !sel) control = `<button type="button" class="r-btn r-btn--danger-outline r-btn--sm" data-rooms-select>${label}</button>`;
  else if (gate && gate !== 'on') control = `<button type="button" class="r-btn r-btn--outline r-btn--sm" disabled aria-describedby="rooms-off" data-rooms-select-off>${label}</button>`;
  const off = gate && gate !== 'on'
    ? `<p class="r-note" id="rooms-off" data-rooms-off>${icon('info', 'r-i--sm')}<span>${esc(t(gate))}</span></p>` : '';
  const items = (b.rooms || []).map((r) => roomItemHTML(b, r, sel, stateful)).join('');
  return `<div class="r-card-head"><h3 class="r-brooms-title" id="rooms-title">${esc(t('bookingRooms.title'))}</h3>${control}</div>
    ${off}
    ${sel ? `<p class="r-hint" id="rooms-select-hint">${esc(t('bookingRooms.selectHint'))}</p>
      <ul class="r-broom-list" role="group" aria-labelledby="rooms-select-hint">${items}</ul>
      <div class="r-brooms-bar">
        <p class="r-hint" id="rooms-why" data-rooms-why aria-live="polite"></p>
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-rooms-exit>${esc(t('bookingRooms.exit'))}</button>
          <button type="button" class="r-btn r-btn--danger" data-rooms-go disabled aria-describedby="rooms-why">${icon('x-circle')}<span data-rooms-go-label></span></button>
        </div></div>`
    : `<ul class="r-broom-list">${items}</ul>`}`;
}

function roomItemHTML(b, r, sel, stateful) {
  const idx = Number(r.room_index);
  const gone = isRoomCancelled(r);
  const review = isRoomReview(r);
  const facts = [r.room_name || t('search.roomUnnamed'), boardLabel(r.board_type || 'RO')];
  if (Number(r.sale_total) > 0) facts.push(fmtMoney2(r.sale_total, b.currency));
  let pill = '';
  if (gone) pill = `<span class="r-pill r-pill--neutral">${esc(t('bookingRooms.statusCancelled'))}</span>`;
  else if (review) pill = `<span class="r-pill r-pill--warning">${esc(t('bookingRooms.statusReview'))}</span>`;
  else if (stateful) pill = `<span class="r-pill r-pill--success">${esc(t('bookingRooms.statusLive'))}</span>`;
  const name = `<span class="r-broom-name"><strong>${esc(roomLabel(idx))}</strong> · ${esc(roomGuestsText(r))}</span>`;
  const head = sel && !gone
    ? `<label class="r-check r-broom-check"><input type="checkbox" name="room" value="${esc(idx)}"${sel.has(idx) ? ' checked' : ''}>${name}</label>`
    : name;
  // The room's bed option shares the room's one inline <dl> with its
  // cancellation or review facts.
  const bed = r.bed_type
    ? `<div data-bed-type><dt>${esc(t('bed.label'))}</dt><dd class="r-break">${esc(r.bed_type)}</dd></div>` : '';
  let more = bed ? `<dl class="r-dl r-dl--inline">${bed}</dl>` : '';
  if (gone) {
    more = `<dl class="r-dl r-dl--inline">${bed}
      ${r.cancelled_at ? `<div><dt>${esc(t('booking.cancelledAt'))}</dt><dd class="r-num">${esc(fmtDateTime(r.cancelled_at))}</dd></div>` : ''}
      ${r.agency_refund != null ? `<div><dt>${esc(t('booking.agencyRefund'))}</dt><dd class="r-num">${esc(fmtMoney2(r.agency_refund, b.currency))}</dd></div>` : ''}
      ${r.agency_penalty != null ? `<div><dt>${esc(t('cancel.penalty'))}</dt><dd class="r-num">${esc(fmtMoney2(r.agency_penalty, b.currency))}</dd></div>` : ''}
    </dl>`;
  } else if (review && r.review_requested_at) {
    more = `<dl class="r-dl r-dl--inline">${bed}<div><dt>${esc(t('bookingRooms.reviewSince'))}</dt><dd class="r-num">${esc(fmtDateTime(r.review_requested_at))}</dd></div></dl>`;
  }
  return `<li class="r-broom${gone ? ' is-cancelled' : ''}${review ? ' is-review' : ''}" data-room="${esc(idx)}">
    <div class="r-broom-head">${head}${pill}</div>
    <p class="r-broom-facts r-break">${esc(facts.join(' · '))}</p>${more}
  </li>`;
}

/** The selection bar's words and state, updated in place so the focus stays
    on the checkbox the user just ticked. */
function updateRoomsBar(box, b, sel) {
  const live = liveRooms(b).map((r) => Number(r.room_index));
  const n = sel.size;
  const all = n > 0 && live.every((i) => sel.has(i));
  let why = '';
  if (n === 0) why = t('bookingRooms.selectNone');
  else if (all) why = t(b.partially_cancelled ? 'bookingRooms.selectAllRest' : 'bookingRooms.selectAll');
  box.querySelector('[data-rooms-why]').textContent = why;
  const go = box.querySelector('[data-rooms-go]');
  go.disabled = n === 0;
  go.querySelector('[data-rooms-go-label]').textContent = all ? wholeCancelLabel(b)
    : n === 0 ? t('bookingRooms.cancelSelected0') : t('bookingRooms.cancelSelected', { n });
}

function wireRooms(ctx, b) {
  const box = ctx.main.querySelector('[data-rooms]');
  if (!box) return;
  let sel = null;
  const render = (focus) => {
    box.innerHTML = roomsBlockHTML(ctx, b, sel);
    if (sel) updateRoomsBar(box, b, sel);
    if (focus === 'first') box.querySelector('input[name=room]')?.focus();
    if (focus === 'toggle') box.querySelector('[data-rooms-select]')?.focus();
  };
  box.addEventListener('click', (e) => {
    if (e.target.closest('[data-rooms-select]')) { sel = new Set(); render('first'); return; }
    if (e.target.closest('[data-rooms-exit]')) { sel = null; render('toggle'); return; }
    const go = e.target.closest('[data-rooms-go]');
    if (!go || !sel || !sel.size) return;
    const live = liveRooms(b).map((r) => Number(r.room_index));
    // Every room still booked is the whole cancel (or, on a partly cancelled
    // booking, cancelling what remains): the one flow that already exists.
    if (live.every((i) => sel.has(i))) openCancel(ctx, b, go);
    else openRoomCancel(ctx, b, [...sel].sort((x, y) => x - y), go);
  });
  box.addEventListener('change', (e) => {
    const cb = e.target.closest('input[name=room]');
    if (!cb || !sel) return;
    if (cb.checked) sel.add(Number(cb.value)); else sel.delete(Number(cb.value));
    updateRoomsBar(box, b, sel);
  });
}

/** Cancel the rooms idxs: their terms first, then the cancellation on an
    explicit confirm; the outcome is shown above a fresh read. */
function openRoomCancel(ctx, b, idxs, trigger) {
  const dlg = openDialog(t('roomCancel.title'), `<div class="r-stack" data-body>
    <div class="r-loading r-loading--inline"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('cancel.asking'))}</span></div></div>`);
  const body = dlg.querySelector('[data-body]');
  let done = false;
  dlg.addEventListener('close', () => {
    if (done && ctx.alive()) reload(ctx, b.id, true);
    else refocus(trigger);
  });

  (async () => {
    let terms;
    try {
      terms = await api.cancellation(b.id, idxs);
    } catch (e) {
      if (!dlg.open) return;
      // A refusal that means the page is stale (a room already cancelled,
      // the booking no longer active): close re-reads it.
      if (e.status === 409) done = true;
      const whole = refusalOf(e) === 'NotSupported' || refusalOf(e) === 'NotAllowed' || refusalOf(e) === 'Pending';
      body.innerHTML = `${cancelErrorHTML(e)}
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.close'))}</button>
          ${whole && b.can_cancel ? `<button type="button" class="r-btn r-btn--danger-outline" data-whole>${icon('x-circle')}<span>${esc(wholeCancelLabel(b))}</span></button>` : ''}
        </div>`;
      body.querySelector('[data-whole]')?.addEventListener('click', () => {
        done = false;
        dlg.close();
        openCancel(ctx, b, trigger);
      });
      return;
    }
    if (!dlg.open) return;
    const n = (terms.rooms || []).filter((r) => !r.already_cancelled).length || idxs.length;
    body.innerHTML = `${termsHTML(terms, b)}
      <form class="r-form" novalidate>
        <div data-error></div>
        <div class="r-field"><label for="xr-reason">${esc(t('cancel.reason'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
          <textarea class="r-input r-textarea" id="xr-reason" name="reason" rows="2" maxlength="500"></textarea></div>
        <div class="r-form-actions">
          <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('roomCancel.keep'))}</button>
          <button type="submit" class="r-btn r-btn--danger">${icon('x-circle')}<span>${esc(n === 1 ? t('roomCancel.confirm1') : t('roomCancel.confirmN', { n }))}</span></button>
        </div></form>`;
    const form = body.querySelector('form');
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      clearFormError(form);
      try {
        const res = await busy(form.querySelector('[type=submit]'), () => api.cancelBooking(b.id, form.reason.value.trim(), idxs));
        done = true;
        flashBooking(b.id, roomOutcomeHTML(res, b, idxs));
        toast(t(res.status === 'cancelled' ? 'cancel.done' : 'roomCancel.doneToast'));
        dlg.close();
      } catch (err) {
        if (await underReview(b, err)) { done = true; dlg.close(); return; }
        showCancelError(form, err);
        if (err.status === 409) done = true;
      }
    });
  })();
}

/** The room path's terms: one line per room the request covers, the totals
    of this request, the card refund, and what stays booked. Amounts are
    room shares of booking figures, so they keep their cents. */
function roomTermsHTML(c, b) {
  const cur = c.currency || b.currency;
  const now = c.rooms.filter((r) => !r.already_cancelled);
  const earlier = c.rooms.filter((r) => r.already_cancelled);
  const money = (v) => fmtMoney2(Number(v) || 0, cur);
  let tone;
  let title;
  let line;
  if (c.in_buffer) {
    tone = 'danger';
    title = t('cancel.bufferTitle');
    line = t('roomCancel.buffer');
  } else if (c.free) {
    tone = 'success';
    title = t('cancel.freeTitle');
    line = t('roomCancel.free', { refund: money(c.refund) });
  } else if (Number(c.refund) > 0) {
    tone = 'warning';
    title = t('cancel.partialTitle');
    line = t('roomCancel.partial', { penalty: money(c.penalty), refund: money(c.refund) });
  } else {
    tone = 'danger';
    title = t('cancel.noRefundTitle');
    line = t('roomCancel.noRefund');
  }
  const roomLine = (r) => {
    let pill;
    if (r.already_cancelled) pill = `<span class="r-pill r-pill--neutral">${esc(t('roomCancel.earlier'))}</span>`;
    else if (r.free) pill = `<span class="r-pill r-pill--success">${esc(t('roomCancel.roomFree'))}</span>`;
    else if (Number(r.refund) > 0) pill = `<span class="r-pill r-pill--warning">${esc(t('roomCancel.roomFee'))}</span>`;
    else pill = `<span class="r-pill r-pill--danger">${esc(t('roomCancel.roomNoRefund'))}</span>`;
    return `<li class="r-broom${r.already_cancelled ? ' is-cancelled' : ''}" data-rc-room="${esc(r.room_index)}">
      <div class="r-broom-head"><span class="r-broom-name"><strong>${esc(roomLabel(r.room_index))}</strong>${
        r.room_name ? ` · <span class="r-break">${esc(r.room_name)}</span>` : ''}</span>${pill}</div>
      <dl class="r-dl r-dl--inline">
        <div><dt>${esc(t('cancel.penalty'))}</dt><dd class="r-num">${esc(money(r.penalty))}</dd></div>
        <div><dt>${esc(t('cancel.refund'))}</dt><dd class="r-num">${esc(money(r.refund))}</dd></div>
        ${isCard(b) && !r.already_cancelled && Number(r.card_refund) > 0
          ? `<div><dt>${esc(t('cancel.cardRefund'))}</dt><dd class="r-num">${esc(money(r.card_refund))}</dd></div>` : ''}
      </dl></li>`;
  };
  const stay = remainingOf(c, b);
  return `<div class="r-alert r-alert--${tone}" role="status">${icon(tone === 'success' ? 'check-circle' : 'alert-triangle')}
      <div><strong>${esc(title)}</strong><p class="r-alert-detail">${esc(line)}</p></div></div>
    ${now.length ? `<div><p class="r-label">${esc(t('roomCancel.roomsTitle'))}</p><ul class="r-broom-list" data-rc-now>${now.map(roomLine).join('')}</ul></div>` : ''}
    ${earlier.length ? `<div><p class="r-label">${esc(t('roomCancel.earlierTitle'))}</p><ul class="r-broom-list" data-rc-earlier>${earlier.map(roomLine).join('')}</ul></div>` : ''}
    <dl class="r-dl">
      <div><dt>${esc(t('roomCancel.penaltyTotal'))}</dt><dd class="r-num">${esc(money(c.penalty))}</dd></div>
      <div><dt>${esc(t('roomCancel.refundTotal'))}</dt><dd class="r-num"><strong>${esc(money(c.refund))}</strong></dd></div>
      ${c.cancel_deadline ? `<div><dt>${esc(t('cancel.deadline'))}</dt><dd class="r-num">${esc(fmtDateTimeZone(c.cancel_deadline))}</dd></div>` : ''}
    </dl>
    ${isCard(b) ? `<div class="r-cardrefund">
      <dl class="r-dl"><div><dt>${icon('credit-card', 'r-i--sm')}${esc(t('cancel.cardRefund'))}</dt>
        <dd class="r-num"><strong>${esc(money(c.card_refund))}</strong></dd></div></dl>
      <p class="r-hint">${esc(Number(c.card_refund) > 0 ? t('cancel.cardRefundHint') : t('cancel.cardNoRefund'))}</p></div>` : ''}
    <div class="r-rc-remain" data-rc-remain>
      <p class="r-label">${esc(t('roomCancel.remainTitle'))}</p>
      ${stay.rooms.length ? `<dl class="r-dl">
        <div><dt>${esc(t('roomCancel.remainRooms'))}</dt><dd class="r-break">${esc(roomsLabel(stay.rooms))}</dd></div>
        ${stay.sale != null ? `<div><dt>${esc(t('roomCancel.remainTotal'))}</dt><dd class="r-num"><strong>${esc(fmtMoney2(stay.sale, cur))}</strong></dd></div>` : ''}
        ${stay.my != null ? `<div><dt>${esc(t('booking.yourCostRemaining'))}</dt><dd class="r-num">${esc(fmtMoney2(stay.my, cur))}</dd></div>` : ''}
      </dl>` : `<p class="r-hint">${esc(t('roomCancel.remainNone'))}</p>`}
    </div>`;
}

/** What stays booked once a room-path request is applied, as the server
    states it in the terms answer (remaining_*): the room indexes, the sale
    total and -- when the viewer's agency is a level of the chain -- its own
    cost; the same figures the booking page shows as active_sale_total and
    active_my_cost. Nothing is computed here: without the fields (a replay,
    an older server) the rooms are the booking's live rooms outside the
    request and the totals are null, so no figure is shown. */
export function remainingOf(c, b) {
  const num = (v) => (v === null || v === undefined || v === '' || isNaN(Number(v)) ? null : Number(v));
  if (Array.isArray(c.remaining_room_indexes)) {
    return { rooms: c.remaining_room_indexes.map(Number), sale: num(c.remaining_sale_total), my: num(c.remaining_my_cost) };
  }
  const covered = new Set((Array.isArray(c.room_indexes) && c.room_indexes.length ? c.room_indexes
    : (c.rooms || []).map((r) => r.room_index)).map(Number));
  const rooms = (b.rooms || []).filter((r) => r.status !== 'cancelled' && !covered.has(Number(r.room_index)))
    .map((r) => Number(r.room_index));
  return { rooms, sale: null, my: null };
}

/** The outcome of a room cancel, shown above the re-read booking. */
function roomOutcomeHTML(res, b, idxs) {
  const cur = res.currency || b.currency;
  const now = (res.rooms || []).filter((r) => !r.already_cancelled).map((r) => Number(r.room_index));
  const lines = [];
  lines.push(Number(res.refund) > 0 ? t('roomCancel.doneRefund', { refund: fmtMoney2(res.refund, cur) }) : t('roomCancel.doneNoRefund'));
  if (Number(res.card_refund) > 0) lines.push(t('roomCancel.doneCard', { amount: fmtMoney2(res.card_refund, cur) }));
  if (res.status !== 'cancelled' && res.active_room_count != null) {
    lines.push(t('roomCancel.doneRemain', { n: res.active_room_count, total: fmtMoney2(res.active_sale_total, cur) }));
  }
  const title = res.status === 'cancelled' ? t('roomCancel.doneAll') : t('roomCancel.done', { rooms: roomsLabel(now.length ? now : idxs) });
  return `<div class="r-alert r-alert--success" role="status" data-room-outcome>${icon('check-circle')}<div>
    <strong>${esc(title)}</strong>${lines.map((l) => `<p class="r-alert-detail">${esc(l)}</p>`).join('')}</div></div>`;
}

/** A failed cancel whose outcome may be unknown (a 500, or no answer at
    all): the server parks such a booking in review. Re-read it; when it is
    in review, the next paint says so instead of a bare error. */
async function underReview(b, err) {
  if (!(err instanceof ApiError) || (err.status !== 0 && err.status < 500)) return false;
  try {
    const nb = await api.booking(b.id);
    if (nb.status !== 'cancel_review') return false;
  } catch { return false; }
  flashBooking(b.id, `<div class="r-alert r-alert--warning" role="alert" data-review-outcome>${icon('clock')}<div>
    <strong>${esc(t('roomCancel.reviewTitle'))}</strong><p class="r-alert-detail">${esc(t('roomCancel.reviewBody'))}</p></div></div>`);
  return true;
}

function roomReviewHTML(b) {
  const idxs = (b.rooms || []).filter(isRoomReview).map((r) => Number(r.room_index));
  return `<div class="r-alert r-alert--warning" role="status" data-room-review>${icon('clock')}<div>
    <strong>${esc(t('booking.roomReviewTitle', { rooms: roomsLabel(idxs) }))}</strong>
    <p class="r-alert-detail">${esc(t('booking.roomReviewHint'))}</p></div></div>`;
}

function remainingPriceHTML(b) {
  return `<dl class="r-dl" data-active-total><div><dt>${esc(t('booking.remainingTotal', { n: b.active_room_count }))}</dt>
    <dd class="r-num"><strong>${esc(fmtMoney2(b.active_sale_total, b.currency))}</strong></dd></div></dl>`;
}

// The documented refusals of a cancel (contract §4.13 "Cancelling some
// rooms"), by details.reason, to the wording of this screen: [title, text].
// Never the supplier's name: the texts are ours.
const CANCEL_REFUSALS = {
  partial_cancellation_not_supported: 'NotSupported',
  multiple_supplier_lines: 'NotSupported',
  retail_booking_room_cancellation_not_supported: 'NotSupported',
  booking_pending_confirmation: 'Pending',
  already_cancelled: 'Already',
  cancellation_in_progress: 'InProgress',
  change_in_progress: 'Change',
  partial_cancellation_not_allowed: 'NotAllowed',
  booking_not_active: 'NotActive',
};
const REFUSAL_TEXT = {
  NotSupported: ['roomCancel.errNotSupportedTitle', 'roomCancel.errNotSupported'],
  Pending: ['roomCancel.errPendingTitle', 'roomCancel.errPending'],
  Already: ['roomCancel.errAlreadyTitle', 'roomCancel.errAlready'],
  InProgress: ['roomCancel.errInProgressTitle', 'roomCancel.errInProgress'],
  Change: ['roomCancel.errChangeTitle', 'roomCancel.errChange'],
  NotAllowed: ['roomCancel.errNotAllowedTitle', 'roomCancel.errNotAllowed'],
  NotActive: ['roomCancel.errNotActiveTitle', 'roomCancel.errNotActive'],
};

function refusalOf(err) {
  const reason = err && err.details && err.details.reason;
  if (reason && CANCEL_REFUSALS[reason]) return CANCEL_REFUSALS[reason];
  if (err && err.code === 'not_supported') return 'NotSupported';
  // A cancel's 409 without a reason: the booking is being cancelled already
  // or is no longer active.
  if (err && err.status === 409 && err.code === 'conflict') return 'NotActive';
  return '';
}

/** A cancel refusal in this screen's words; anything else as errorHTML. */
export function cancelErrorHTML(err) {
  const k = refusalOf(err);
  if (!k) return errorHTML(err);
  const [title, text] = REFUSAL_TEXT[k];
  const rooms = k === 'Already' && Array.isArray(err.details.room_indexes) ? roomsLabel(err.details.room_indexes) : '';
  return `<div class="r-alert r-alert--warning" role="alert" data-refusal="${esc(k)}">${icon('alert-triangle')}
    <div><strong>${esc(t(title))}</strong><p class="r-alert-detail">${esc(t(text, { rooms }))}</p></div></div>`;
}

function showCancelError(form, err) {
  const slot = form.querySelector('[data-error]');
  if (!slot) return;
  slot.innerHTML = cancelErrorHTML(err);
  slot.scrollIntoView({ block: 'nearest' });
}
