/* API bookings (contract §4.13 "API bookings"): what the bookings list, the
   API booking page, home and reports share about the linked API client's
   bookings. A principal sees them only when /me carries
   api_bookings.available; for everyone else none of this renders and no API
   bookings request is made.

   API bookings are shown as the API states them: the API price and currency
   (to the cent, fmtMoney2), the API's own cancellation deadline (no retail
   buffer) and no sale, cost, margin or payment. Every value is escaped. */

import { t } from './i18n.js';
import { esc, icon, fmtDateTimeZone, bookingStatusPill } from './core.js';

/** Whether this principal may see API bookings (the server decides; /me
    says so). */
export function apiBookingsAvailable(me) {
  return !!(me && me.api_bookings && me.api_bookings.available);
}

/** Whether the linked client's key is live. A test key persists nothing, so
    its list is always empty -- the screens say why. */
export function apiHasLiveKey(me) {
  return !!(me && me.api_bookings && me.api_bookings.has_live_key);
}

/** The list's URL for a channel: retail is the default and carries no
    parameter, so the retail list keeps its URLs exactly. */
export function channelURL(channel) {
  return channel === 'api' ? '/bookings?channel=api' : '/bookings';
}

/** The Retail | API choice at the top of the bookings list. Real buttons with
    aria-pressed; wireChannelTabs makes a press navigate (a history entry, so
    the back button returns to the other choice). */
export function channelTabsHTML(active) {
  const btn = (channel, ic, key) => `<button type="button" class="r-channel-btn" data-channel="${channel}" aria-pressed="${active === channel}">${
    icon(ic, 'r-i--sm')}<span>${esc(t(key))}</span></button>`;
  return `<div class="r-channel" role="group" aria-label="${esc(t('apiBookings.channelLabel'))}" data-channels>${
    btn('retail', 'calendar-check', 'apiBookings.channelRetail')}${btn('api', 'code', 'apiBookings.channelApi')}</div>`;
}

export function wireChannelTabs(ctx, active) {
  ctx.main.querySelector('[data-channels]')?.addEventListener('click', (e) => {
    const b = e.target.closest('[data-channel]');
    if (!b || b.dataset.channel === active) return;
    ctx.navigate(channelURL(b.dataset.channel));
  });
}

/** The mark every API booking carries on every screen: it was made through
    the API, not on this website. */
export function apiBadgeHTML() {
  return `<span class="r-pill r-pill--api" data-api-badge>${icon('code', 'r-i--sm')}${esc(t('apiBookings.badge'))}</span>`;
}

/** The status pill (the retail vocabulary: confirmed, on_request,
    cancelled) and, once some rooms are cancelled, "Partly cancelled". */
export function apiStatusHTML(b) {
  return `${bookingStatusPill(b.status)}${b.partially_cancelled
    ? ` <span class="r-pill r-pill--warning" data-partly>${esc(t('booking.partlyCancelled'))}</span>` : ''}`;
}

/** The free-cancellation line of an API booking, as the API states it:
    non-refundable, "until <deadline>" (marked once it has passed), or not
    stated. Nothing for a cancelled booking. */
export function apiDeadlineText(b, now = Date.now()) {
  if (b.status === 'cancelled') return '';
  if (b.refundability === 'non_refundable') return t('refund.non_refundable');
  if (!b.cancel_deadline) return b.refundability === 'partially_refundable' ? t('rate.partialNoFree') : t('apiBookings.deadlineNone');
  const when = fmtDateTimeZone(b.cancel_deadline);
  return new Date(b.cancel_deadline).getTime() < now ? t('apiBookings.deadlinePassed', { when }) : when;
}
