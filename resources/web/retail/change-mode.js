/* Change mode (Phase F4): the search screens carry ?change=<booking_id> while
   the agent picks the new stay for an existing booking. This module draws
   the banner that says so -- with the booking's reference once it is known
   -- and remembers the bookings it looked up, so moving between the results
   and a hotel's details does not ask again.

   A change of an API booking (contract §4.13 "Changing an API booking")
   carries ?change=api:<itinerary_id> instead: the same search, the same
   Book, a different checkout branch (page-change.js) and a banner that leads
   back to /api-bookings/<itinerary_id>. */

import { t } from './i18n.js';
import { api, esc, icon } from './core.js';

/** A change parameter: a retail booking id, or api: and an API itinerary
    (1..64 characters without whitespace, as the server accepts it). */
export const CHANGE_PARAM = /^(?:\d+|api:\S{1,64})$/;

const API_PREFIX = 'api:';

/** The API itinerary a change parameter names, or '' for a retail booking. */
export function apiChangeItinerary(change) {
  const v = String(change || '');
  return v.startsWith(API_PREFIX) ? v.slice(API_PREFIX.length) : '';
}

/** The change parameter of an API booking. */
export function apiChangeParam(itineraryId) { return API_PREFIX + itineraryId; }

/** The screen of the booking a change replaces. */
export function changeBackURL(change) {
  const itin = apiChangeItinerary(change);
  return itin ? `/api-bookings/${encodeURIComponent(itin)}` : `/bookings/${encodeURIComponent(change)}`;
}

/** booking id -> Promise<booking> */
const cache = new Map();

export function changeBooking(id) {
  const key = String(id);
  if (!cache.has(key)) {
    const p = api.booking(key);
    p.catch(() => cache.delete(key));
    cache.set(key, p);
  }
  return cache.get(key);
}

/** Forget a booking after a change made it stale. */
export function forgetChangeBooking(id) { cache.delete(String(id)); }

/** The banner; fillChangeBanner() puts the reference in once it is known
    (an API booking's itinerary is the reference already). */
export function changeBannerHTML(id) {
  if (!id) return '';
  const itin = apiChangeItinerary(id);
  const title = itin ? t('apiChange.banner', { ref: itin }) : t('change.banner', { ref: '#' + id });
  return `<div class="r-alert r-alert--info r-change-banner" role="status" data-change-banner>
    ${icon('refresh')}
    <div><strong data-change-title>${esc(title)}</strong>
      <p class="r-alert-detail">${esc(t('change.bannerHint'))}</p></div>
    <a class="r-btn r-btn--outline r-btn--sm" href="${esc(changeBackURL(id))}" data-link>${icon('x', 'r-i--sm')}<span>${esc(t('change.stop'))}</span></a>
  </div>`;
}

export async function fillChangeBanner(ctx, root, id) {
  if (!id || apiChangeItinerary(id)) return;
  try {
    const b = await changeBooking(id);
    const el = root.querySelector('[data-change-title]');
    if (ctx.alive() && el && b.itinerary_id) el.textContent = t('change.banner', { ref: b.itinerary_id });
  } catch { /* the banner keeps the id; the change checkout reports a missing booking */ }
}
