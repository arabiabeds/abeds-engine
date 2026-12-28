/* ============================================================================
   pages-property.js — property detail, room rows, and the booking dialog
   ----------------------------------------------------------------------------
   Content (images, amenities, room descriptions, policies) comes from
   GET /api/v1/content/properties/{id}; live rates come from POST /api/v1/search
   with property_ids=[id] for the requested dates. The two are merged by room_id
   so a room row can show both its description and its bookable rates.

   The gallery is deliberately capped in height (BRAND §7) so the detail cards
   are on screen without scrolling.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fill, fmtNumber, fmtMoney, moneyParts, fmtDate, fmtDateRange,
  nightsBetween, plural, humanize, sectionHead, skeletonLines, emptyState, errorState,
  alertStrip, stars, amenityStrip, tagChips, toTag, iconOf, dataStrip, openOverlay, openLightbox,
  toast, announce, stripHtml, supplierPriceNote, rateTermsHTML, BED_NOTE, bedTypeKV, refundBadge, statusPill,
} from './core.js';
import { navigate } from './router.js';
import { setActAs, rememberSubject, actAsBannerHTML, subjectPriceNote, bookAttrs, bookNotice, bookBlocked, canBookOnBehalf, onBehalfInfo, bookingBlockedText } from './act-as.js';
import {
  stateFromQuery, queryFromState, searchPayload, validateDates, partySummary, roomGuests,
} from './searchform.js';

/* ==========================================================================
   Page
   ========================================================================== */

/**
 * Back to results is fixed to the viewport rather than sitting at the top of
 * the page: the decision to go back is made after scrolling through the rooms,
 * which is precisely when a control in the document flow is no longer on
 * screen. It lives inside #view so the router's teardown removes it.
 */
function backFab(href) {
  return `<a class="ab-btn ab-btn--brand ab-backfab" href="${esc(href)}">
    ${icon('arrow-left', 'ab-i--md')}<span>Back to results</span>
  </a>`;
}

export async function pageProperty(ctx) {
  const propertyId = ctx.params[0];
  const state = stateFromQuery({ ...ctx.query, pids: propertyId });
  const backHref = `/search${queryFromState({ ...state, pids: [] })}`;
  // The operator's "search as" subject (act-as.js): the page prices as it and keeps Book off.
  setActAs(state.as, null);

  ctx.view.innerHTML = `
    <div class="ab-stack-4">
      ${backFab(backHref)}
      <div class="ab-inline" style="justify-content:flex-end">
        <span class="ab-caption ab-mono">id ${esc(propertyId)}</span>
      </div>
      <div class="ab-sk ab-sk--media" style="height:clamp(168px,44vw,300px)"></div>
      <div class="ab-card ab-card--pad">${skeletonLines(3, ['46%', '78%', '62%'])}</div>
      <div class="ab-card ab-card--pad">${skeletonLines(4)}</div>
    </div>`;

  const dateCheck = validateDates(state);
  const [detailRes, availRes] = await Promise.allSettled([
    api.property(propertyId),
    dateCheck.ok ? api.search(searchPayload({ ...state, pids: [propertyId], sort: 'recommended' }), undefined, state.as) : Promise.resolve(null),
  ]);
  if (ctx.isStale()) return;
  const subjectInfo = availRes.status === 'fulfilled' && availRes.value ? availRes.value.act_as : null;
  setActAs(state.as, subjectInfo);
  rememberSubject(subjectInfo);

  if (detailRes.status === 'rejected') {
    ctx.view.innerHTML = `<div class="ab-stack-4">
      ${backFab(backHref)}
      ${errorState(detailRes.reason, { retryLabel: 'Load the property again' })}
    </div>`;
    $('[data-retry]', ctx.view).addEventListener('click', () => navigate(location.pathname + location.search));
    return;
  }

  const avail =
    availRes.status === 'fulfilled' && availRes.value && (availRes.value.properties || []).length
      ? availRes.value.properties[0]
      : null;
  // A mapped hotel is only how prices are compared: what the page describes
  // is the supplier property that won the price (content_property_id), and
  // every rate is shown and booked with its own supplier property's content
  // (rate.property_id), exactly as that supplier sent it. Without a priced
  // search there is no winner, and the canonical id resolves as the content
  // endpoint resolves it.
  const hotels = await hotelContents(detailRes.value || {}, avail);
  if (ctx.isStale()) return;
  const detail = (avail && hotels.get(String(avail.content_property_id || ''))) || detailRes.value || {};
  const availError = availRes.status === 'rejected' ? availRes.reason : null;
  const currency = (avail && avail.currency) || state.cur;
  const nights = nightsBetween(state.checkin, state.checkout);

  const images = normaliseImages(detail, avail);
  const rooms = mergeRooms(detail.rooms || [], (avail && avail.rooms) || [], hotels);
  const fromPrice = avail ? avail.min_rate_per_night : null;

  document.title = `${detail.name || 'Property'} — arabiabeds`;

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${backFab(backHref)}
      <div class="ab-inline" style="justify-content:flex-end;gap:var(--space-3)">
        <span class="ab-caption ab-mono">property ${esc(propertyId)}${
          detail.catalog_hotel_id ? ` · catalog ${esc(detail.catalog_hotel_id)}` : ''
        }</span>
      </div>

      ${state.as ? `<div id="asbar">${actAsBannerHTML(subjectInfo, state.as)}</div>` : ''}

      <div id="gallery"></div>

      <div class="ab-detail">
        <div class="ab-detail-main">
          <header class="ab-prophead">
            <div class="ab-row-meta">
              ${stars(detail.star_rating)}
              ${detail.category_name ? `<span>${icon('building', 'ab-i--sm')} ${esc(detail.category_name)}</span>` : ''}
              ${detail.chain_name ? `<span>${esc(detail.chain_name)}</span>` : ''}
            </div>
            <h1>${esc(detail.name || 'Property')}</h1>
            <p class="ab-body-sm ab-muted">${icon('map-pin')} ${esc(
              [detail.address, detail.city, detail.state_province, detail.postal_code, detail.country_code]
                .filter(Boolean)
                .join(', ')
            )}</p>
            <div class="ab-wrap">
              ${tagChips((detail.themes || []).slice(0, 6), { tint: true })}
              ${tagChips((detail.property_tags || []).slice(0, 6))}
            </div>
          </header>

          <section>
            ${sectionHead('Rooms and rates', `<div class="ab-wrap" style="gap:var(--space-3)">
              <div class="ab-seg" role="tablist" aria-label="Pricing views">
                <button type="button" role="tab" class="${!state.best ? 'is-active' : ''}" aria-selected="${!state.best}" data-view="all">
                  <span>All prices</span>
                </button>
                <button type="button" role="tab" class="${state.best ? 'is-active' : ''}" aria-selected="${state.best}" data-view="best">
                  <span>Best price</span>
                </button>
              </div>
              <span id="rooms-note">${
              rooms.length ? esc(plural(rooms.length, 'room type')) : ''
            }</span>
            </div>`)}
            <div id="rooms"></div>
          </section>

          <section>
            ${sectionHead('Amenities', (detail.amenities || []).length ? `${fmtNumber((detail.amenities || []).length)} listed` : '')}
            <div id="amenities"></div>
          </section>

          <section>
            ${sectionHead('Property information')}
            <div id="propinfo"></div>
          </section>
        </div>

        <aside class="ab-detail-side" aria-label="Your search">
          <div class="ab-card">
            <div class="ab-card-head"><h2>Your search</h2></div>
            <div class="ab-card-body ab-stack-4">
              ${dataStrip([
                { label: 'Check-in', value: fmtDate(state.checkin) },
                { label: 'Check-out', value: fmtDate(state.checkout) },
                { label: 'Nights', value: String(nights) },
                { label: 'Guests', value: partySummary(state.party) },
              ])}
              ${
                fromPrice
                  ? `<div>
                      <p class="ab-eyebrow">Lowest rate per night${
                        state.party.length > 1 ? ` · ${esc(plural(state.party.length, 'room'))}` : ''
                      }</p>
                      <p class="ab-fromprice"><span class="ab-fromprice-cur">${esc(currency)}</span>${esc(
                      moneyParts(fromPrice, currency).figure
                    )}</p>
                      <p class="ab-caption">Includes taxes and fees. ${esc(plural(nights, 'night'))} total ${esc(
                      fmtMoney(avail.total_amount, currency)
                    )}.</p>
                    </div>`
                  : `<p class="ab-caption">Rates load with the dates above.</p>`
              }
              <a class="ab-btn ab-btn--outline ab-btn--block" href="/search${esc(queryFromState({ ...state, pids: [] }))}">
                ${icon('pencil')}<span>Change dates or guests</span>
              </a>
            </div>
          </div>

          <div class="ab-card">
            <div class="ab-card-head"><h2>Front desk</h2></div>
            <div class="ab-card-body">
              <div class="ab-kv">
                ${kvRow('Check-in', [detail.checkin_begin, detail.checkin_end].filter(Boolean).join(' – ') || '—')}
                ${kvRow('Check-out', detail.checkout_time || '—')}
                ${detail.phone ? kvRow('Phone', detail.phone) : ''}
                ${
                  detail.latitude
                    ? kvRow('Coordinates', `${Number(detail.latitude).toFixed(4)}, ${Number(detail.longitude).toFixed(4)}`)
                    : ''
                }
                ${
                  (detail.spoken_languages || []).length
                    ? kvRow('Languages', (detail.spoken_languages || []).join(', '))
                    : ''
                }
              </div>
            </div>
          </div>
        </aside>
      </div>
    </div>`;

  const asClear = $('[data-as-clear]', ctx.view);
  if (asClear) asClear.addEventListener('click', () => navigate(`/property/${encodeURIComponent(propertyId)}${queryFromState({ ...state, pids: [], as: '' })}`));

  mountGallery($('#gallery', ctx.view), images, detail.name || 'Property');
  renderAmenities($('#amenities', ctx.view), detail);
  renderPropInfo($('#propinfo', ctx.view), detail);
  renderRooms($('#rooms', ctx.view), {
    rooms,
    detail,
    hotels,
    avail,
    availError,
    state,
    currency,
    nights,
    images,
  });
  $$('[data-view]', ctx.view).forEach((btn) => {
    btn.addEventListener('click', () => {
      const isBest = btn.dataset.view === 'best';
      if (Boolean(state.best) !== isBest) {
        const url = new URL(location.href);
        if (isBest) url.searchParams.set('best', '1');
        else url.searchParams.delete('best');
        navigate(url.pathname + url.search);
      }
    });
  });
  announce(`${detail.name || 'Property'} loaded with ${rooms.length} room types.`);
}

/**
 * The content of every supplier property this page shows, by property id: the
 * one the canonical id resolved to, the one that won the hotel's price and the
 * one behind each rate. A property whose content cannot be read is left out;
 * its rates then fall back to the page's hotel for display only.
 */
async function hotelContents(resolved, avail) {
  const hotels = new Map();
  if (resolved && resolved.property_id) hotels.set(String(resolved.property_id), resolved);
  const wanted = new Set();
  if (avail && avail.content_property_id) wanted.add(String(avail.content_property_id));
  ((avail && avail.rooms) || []).forEach((r) =>
    (r.rates || []).forEach((rate) => {
      if (rate.property_id) wanted.add(String(rate.property_id));
    })
  );
  const missing = [...wanted].filter((id) => !hotels.has(id));
  const read = await Promise.allSettled(missing.map((id) => api.property(id)));
  read.forEach((res, i) => {
    if (res.status === 'fulfilled' && res.value) hotels.set(missing[i], res.value);
  });
  return hotels;
}

/** The hotel a rate is sold by: its own supplier property's content. */
function hotelOfRate(rate, hotels, detail) {
  return (rate && rate.property_id && hotels && hotels.get(String(rate.property_id))) || detail;
}

/** The property id a quote or booking of a rate names: the rate's own. */
function propertyIdOfRate(rate, detail) {
  return String((rate && rate.property_id) || detail.property_id);
}

function kvRow(k, v) {
  return `<div class="ab-kv-row"><span class="ab-kv-k">${esc(k)}</span><span class="ab-kv-v">${esc(v)}</span></div>`;
}

/* ==========================================================================
   Gallery — capped height, thumbnails, prev/next, lightbox
   ========================================================================== */

function normaliseImages(detail, avail) {
  const list = [];
  const push = (img) => {
    if (!img) return;
    const url = typeof img === 'string' ? img : img.url;
    if (!url || list.some((x) => x.url === url)) return;
    list.push({ url, caption: (typeof img === 'object' && img.caption) || '' });
  };
  if (detail.hero_image) push({ url: detail.hero_image, caption: detail.name });
  (detail.images || []).forEach(push);
  if (avail) {
    push(avail.image_url);
    (avail.images || []).forEach(push);
  }
  return list;
}

function mountGallery(host, images, name) {
  if (!host) return;
  if (!images.length) {
    host.innerHTML = `<div class="ab-gal-main" style="display:grid;place-items:center;color:var(--text-subtle)">
      ${icon('image', 'ab-i--xxl')}<span class="ab-caption">No photos in content for this property</span>
    </div>`;
    return;
  }
  let index = 0;
  host.innerHTML = `<div class="ab-gallery">
    <div class="ab-gal-main">
      <img data-main alt="" loading="eager" decoding="async">
      ${
        images.length > 1
          ? `<button type="button" class="ab-gal-btn ab-gal-btn--prev" data-prev aria-label="Previous photo">${icon('chevron-left', 'ab-i--md')}</button>
             <button type="button" class="ab-gal-btn ab-gal-btn--next" data-next aria-label="Next photo">${icon('chevron-right', 'ab-i--md')}</button>`
          : ''
      }
      <span class="ab-gal-index" data-index></span>
      <button type="button" class="ab-gal-expand" data-expand>${icon('maximize', 'ab-i--sm')}<span>View all ${fmtNumber(images.length)}</span></button>
    </div>
    ${
      images.length > 1
        ? `<div class="ab-gal-thumbs" role="tablist" aria-label="Photo thumbnails">${images
            .slice(0, 12)
            .map(
              (im, i) =>
                `<button type="button" class="ab-gal-thumb" role="tab" data-thumb="${i}" aria-current="${i === 0}" aria-label="Photo ${
                  i + 1
                }"><img src="${esc(im.url)}" alt="" loading="lazy" decoding="async"></button>`
            )
            .join('')}</div>`
        : ''
    }
  </div>`;

  const main = $('[data-main]', host);
  const idxEl = $('[data-index]', host);

  function paint() {
    main.src = images[index].url;
    main.alt = images[index].caption || `${name} photo ${index + 1}`;
    idxEl.textContent = `${index + 1} / ${images.length}`;
    $$('[data-thumb]', host).forEach((t) => t.setAttribute('aria-current', String(Number(t.dataset.thumb) === index)));
  }
  function move(d) {
    index = (index + d + images.length) % images.length;
    paint();
  }

  host.addEventListener('click', (e) => {
    if (e.target.closest('[data-next]')) move(1);
    else if (e.target.closest('[data-prev]')) move(-1);
    else if (e.target.closest('[data-expand]')) openLightbox(images, index);
    else {
      const thumb = e.target.closest('[data-thumb]');
      if (thumb) {
        index = Number(thumb.dataset.thumb);
        paint();
      } else if (e.target.closest('[data-main]')) openLightbox(images, index);
    }
  });
  paint();
}

/* ==========================================================================
   Amenities & property information — icon + text everywhere
   ========================================================================== */

function renderAmenities(host, detail) {
  if (!host) return;
  const list = (detail.amenities || []).map(toTag).filter((t) => t && t.name);
  if (!list.length) {
    host.innerHTML = emptyState({
      icon: 'sparkles',
      title: 'No amenity content',
      body: 'This property has no amenity list in the content feed yet.',
    });
    return;
  }
  const initial = 18;
  host.innerHTML = `<div class="ab-card ab-card--pad">
    <div class="ab-amgrid" data-amgrid>
      ${list
        .map(
          (t, i) =>
            `<span class="ab-amenity ab-amgrid-item${i >= initial ? ' is-extra' : ''}"${i >= initial ? ' hidden' : ''}>
              ${icon(t.icon, 'ab-i--md')}<span>${esc(t.name)}</span>
            </span>`
        )
        .join('')}
    </div>
    ${
      list.length > initial
        ? `<button type="button" class="ab-fmore" data-amenity-more>${icon('plus', 'ab-i--sm')}<span>Show all ${fmtNumber(
            list.length
          )} amenities</span></button>`
        : ''
    }
  </div>`;
  const btn = $('[data-amenity-more]', host);
  if (btn)
    btn.addEventListener('click', () => {
      $$('.is-extra', host).forEach((el) => {
        el.hidden = false;
        el.classList.remove('is-extra');
      });
      btn.remove();
    });
}

/** A supplier's plain-text items as a bullet list ('' when none). */
function termList(items) {
  const list = (Array.isArray(items) ? items : []).map((x) => String(x == null ? '' : x).trim()).filter(Boolean);
  return list.length ? `<ul class="ab-termlist">${list.map((x) => `<li>${esc(x)}</li>`).join('')}</ul>` : '';
}

function renderPropInfo(host, detail) {
  if (!host) return;
  const blocks = [];
  // Stay terms (§4.2 checkin / checkout, Expedia certification AP3): the
  // structured lists when the answer has them; checkin_instructions (the
  // same instructions as one text) only without them, never both.
  const ci = detail.checkin || {};
  const co = detail.checkout || {};
  const minAge = Number(ci.min_age) > 0 ? String(Number(ci.min_age)) : '';
  const ciList = termList(ci.instructions);
  if (ciList) {
    blocks.push(`<div data-term="checkin-instructions">
      <p class="ab-eyebrow">${icon('front-desk-24h', 'ab-i--sm')} Check-in instructions</p>
      ${ciList}
    </div>`);
  } else if (detail.checkin_instructions) {
    blocks.push(`<div>
      <p class="ab-eyebrow">${icon('front-desk-24h', 'ab-i--sm')} Check-in instructions</p>
      <p class="ab-body-sm ab-prewrap">${esc(stripHtml(detail.checkin_instructions))}</p>
    </div>`);
  }
  const special = termList(ci.special_instructions);
  if (special) {
    blocks.push(`<div data-term="special-instructions">
      <p class="ab-eyebrow">${icon('info', 'ab-i--sm')} Special check-in instructions</p>
      ${special}
    </div>`);
  }
  if (minAge) {
    blocks.push(`<div data-term="min-age">
      <p class="ab-eyebrow">${icon('user', 'ab-i--sm')} Minimum check-in age</p>
      <p class="ab-body-sm">${esc(minAge)}</p>
    </div>`);
  }
  const coList = termList(co.instructions);
  if (coList) {
    blocks.push(`<div data-term="checkout-instructions">
      <p class="ab-eyebrow">${icon('front-desk-24h', 'ab-i--sm')} Check-out instructions</p>
      ${coList}
    </div>`);
  }
  const policyEntries = flattenRecord(detail.policies);
  if (policyEntries.length) {
    blocks.push(`<div>
      <p class="ab-eyebrow">${icon('file-text', 'ab-i--sm')} Policies</p>
      <div class="ab-kv ab-kv--prose">${policyEntries.map(([k, v]) => kvRow(humanize(k), v)).join('')}</div>
    </div>`);
  }
  const feeEntries = flattenRecord(detail.fees);
  if (feeEntries.length) {
    blocks.push(`<div>
      <p class="ab-eyebrow">${icon('receipt', 'ab-i--sm')} Fees</p>
      <div class="ab-kv ab-kv--prose">${feeEntries.map(([k, v]) => kvRow(humanize(k), v)).join('')}</div>
    </div>`);
  }
  if (!blocks.length) {
    host.innerHTML = emptyState({
      icon: 'file-text',
      title: 'No policy content',
      body: 'The content feed has no policies, fees or arrival instructions for this property.',
    });
    return;
  }
  host.innerHTML = `<div class="ab-card ab-card--pad"><div class="ab-stack-6">${blocks.join('')}</div></div>`;
}

/** Turn a nested policies/fees object into flat [label, text] pairs. */
function flattenRecord(obj, prefix = '', out = []) {
  if (!obj || typeof obj !== 'object') return out;
  Object.keys(obj).forEach((k) => {
    const v = obj[k];
    const label = prefix ? `${prefix} — ${k}` : k;
    if (v === null || v === undefined || v === '') return;
    if (typeof v === 'object' && !Array.isArray(v)) flattenRecord(v, label, out);
    else out.push([label, stripHtml(Array.isArray(v) ? v.join('\n') : v)]);
  });
  return out;
}

/* ==========================================================================
   Rooms — one per row, fixed lead image left, everything else right
   ========================================================================== */

function mergeRooms(contentRooms, availRooms, hotels) {
  const byId = new Map();
  contentRooms.forEach((r) => byId.set(String(r.room_id), { ...r }));
  // A priced room is described by its own supplier property's room content,
  // whichever member of the hotel that is; only the presented property's
  // rooms are listed without a rate.
  const roomContent = new Map();
  (hotels || new Map()).forEach((h) => (h.rooms || []).forEach((r) => roomContent.set(String(r.room_id), r)));
  availRooms.forEach((r) => {
    const key = String(r.room_id);
    const existing = byId.get(key) || roomContent.get(key) || {};
    byId.set(key, {
      ...existing,
      ...r,
      // keep the richer content values when availability omits them
      overview: existing.overview || r.overview,
      bed_group: existing.bed_group || r.bed_group,
      area_sq_m: existing.area_sq_m || r.area_sq_m,
      area_sq_ft: existing.area_sq_ft || r.area_sq_ft,
      view_type: existing.view_type || r.view_type,
      bathroom_type: existing.bathroom_type || r.bathroom_type,
      max_adults: existing.max_adults || r.max_adults,
      amenities: (r.amenities && r.amenities.length ? r.amenities : existing.amenities) || [],
      images: (existing.images && existing.images.length ? existing.images : r.images) || [],
      tags: (r.tags && r.tags.length ? r.tags : existing.tags) || [],
      rates: r.rates || existing.rates || [],
    });
  });
  // Rooms with bookable rates first, then deterministic by room_id.
  return Array.from(byId.values()).sort((a, b) => {
    const ar = (a.rates || []).length ? 0 : 1;
    const br = (b.rates || []).length ? 0 : 1;
    if (ar !== br) return ar - br;
    return String(a.room_id).localeCompare(String(b.room_id));
  });
}

function renderRooms(host, opts) {
  const { rooms, detail, hotels, state, currency, nights, images, availError } = opts;
  if (!host) return;

  if (availError) {
    host.innerHTML = errorState(availError, { retryLabel: 'Retry pricing' });
    $('[data-retry]', host).addEventListener('click', () => navigate(location.pathname + location.search));
    return;
  }
  if (!rooms.length) {
    host.innerHTML = emptyState({
      icon: 'bed',
      title: 'No rooms available for these dates',
      body: 'The property has no bookable rates in this date range. Try a different range or a longer stay.',
    });
    return;
  }

  if (state.party.length > 1) {
    renderPartyRooms(host, opts);
    return;
  }

  host.innerHTML = `<div class="ab-rows">${rooms
    .map((room, i) => {
      // A room without photos falls back to its own hotel's photos, never to
      // another supplier's.
      const own = hotelOfRate((room.rates || [])[0], hotels, detail);
      const fallback = own === detail ? images : (own.images || []).filter((im) => im && im.url);
      return roomRow(room, { detail, state, currency, nights, images: fallback, index: i });
    })
    .join('')}</div>`;

  // Rate selection updates that room's price column and Book target.
  host.addEventListener('change', (e) => {
    // A bed pick is remembered and read when the rate is quoted (no repaint).
    const bed = e.target.closest('input[type=radio][data-bed-pick]');
    if (bed) { chooseBed(bed); return; }
    const radio = e.target.closest('input[type=radio][data-rate]');
    if (!radio) return;
    const row = radio.closest('.ab-row');
    const room = rooms[Number(row.dataset.roomIndex)];
    const rate = (room.rates || []).find((r) => String(r.rate_id) === radio.value);
    if (!rate) return;
    $$('.ab-rate', row).forEach((r) => r.classList.toggle('is-selected', r.contains(radio)));
    paintRoomSide(row, room, rate, { currency, nights, state });
  });

  host.addEventListener('click', (e) => {
    const btn = e.target.closest('[data-book]');
    if (!btn || bookBlocked()) return;
    const row = btn.closest('.ab-row');
    const room = rooms[Number(row.dataset.roomIndex)];
    const rateId = btn.dataset.book;
    const rate = (room.rates || []).find((r) => String(r.rate_id) === rateId);
    if (!rate) {
      return;
    }
    if (canBookOnBehalf()) {
      openOnBehalfDialog({ detail: hotelOfRate(rate, hotels, detail), offerIds: [bedHandle(rate)], hasOffers: Boolean(rate.offer_id), state, nights, currency });
      return;
    }
    openBookingDialog({ detail: hotelOfRate(rate, hotels, detail), room, rate, state, nights, currency });
  });
}

function roomRow(room, { detail, state, currency, nights, images, index }) {
  const rates = room.rates || [];
  const selected = rates.find((r) => r.refundable) || rates[0] || null;
  const img =
    (room.images && room.images[0] && room.images[0].url) || (images[0] && images[0].url) || '';
  const meta = [];
  if (room.bed_group || room.bed_summary) meta.push([`king-bed`, room.bed_group || room.bed_summary]);
  if (room.max_occupancy) meta.push(['users', `Sleeps ${room.max_occupancy}`]);
  if (room.area_sq_m) meta.push(['maximize', `${fmtNumber(room.area_sq_m)} m²`]);
  else if (room.area_sq_ft) meta.push(['maximize', `${fmtNumber(room.area_sq_ft)} sq ft`]);
  if (room.view_type) meta.push([iconOf(room.view_type), humanize(room.view_type)]);
  if (room.bathroom_type) meta.push(['shower', humanize(room.bathroom_type)]);
  if (room.suppliers && room.suppliers.length > 1) meta.push(['globe', room.suppliers.map(s => humanize(s)).join(' · ')]);
  else if (room.supplier_code) meta.push(['globe', humanize(room.supplier_code)]);
  return `<article class="ab-row ab-row--room" data-room-index="${index}" data-testid="room-${esc(room.room_id)}">
    <div class="ab-row-media">
      ${
        img
          ? `<img src="${esc(img)}" alt="${esc(room.name || 'Room')}" loading="lazy" decoding="async">`
          : `<div style="display:grid;place-items:center;height:100%;color:var(--text-subtle)">${icon('bed', 'ab-i--xl')}</div>`
      }
      ${
        (room.images || []).length > 1
          ? `<span class="ab-row-media-count">${icon('images', 'ab-i--sm')}${fmtNumber(room.images.length)}</span>`
          : ''
      }
    </div>

    <div class="ab-row-body">
      <h3 class="ab-row-title">${esc(room.name || 'Room')}</h3>
      <div class="ab-row-meta">
        ${meta.map(([ico, text]) => `<span>${icon(ico, 'ab-i--sm')} ${esc(text)}</span>`).join('')}
      </div>
      ${room.tags && room.tags.length ? `<div class="ab-wrap">${tagChips(room.tags.slice(0, 5), { tint: true })}</div>` : ''}
      ${amenityStrip(room.amenities, 5)}
      ${
        rates.length
          ? `<div class="ab-rates" role="radiogroup" aria-label="Rate options for ${esc(room.name || 'room')}">
              ${rates.map((rate, ri) => rateOption(room, rate, ri, { currency, nights, selected })).join('')}
            </div>`
          : `<p class="ab-caption">${icon('info', 'ab-i--sm')} No bookable rate for these dates.</p>`
      }

      <div class="ab-room-foot" data-side>
        ${selected ? roomSideMarkup(room, selected, { currency, nights }) : '<p class="ab-caption">Unavailable for these dates</p>'}
      </div>
    </div>
  </article>`;
}

function rateOption(room, rate, ri, { currency, nights, selected }) {
  const isSel = selected && String(selected.rate_id) === String(rate.rate_id);
  // Three badges at most: the room column is narrow, and refundability plus
  // board are what an agent actually decides on. The rest stays in the note.
  const refund = refundabilityOf(rate);
  const badges = [refundBadge(refund)];
  if (rate.supplier_code) badges.push(`<span class="ab-badge ab-badge--outline">${icon('globe', 'ab-i--sm')}${esc(humanize(rate.supplier_code))}</span>`);
  const board = boardLabel(rate);
  if (board) {
    badges.push(
      rate.includes_breakfast
        ? `<span class="ab-badge ab-badge--brand">${icon('breakfast', 'ab-i--sm')}${esc(board)}</span>`
        : `<span class="ab-badge ab-badge--outline">${icon(iconOf(board), 'ab-i--sm')}${esc(board)}</span>`
    );
  } else if (rate.includes_breakfast) {
    badges.push(`<span class="ab-badge ab-badge--brand">${icon('breakfast', 'ab-i--sm')}Breakfast</span>`);
  }
  if (rate.payment_type && badges.length < 3)
    badges.push(`<span class="ab-badge ab-badge--outline">${icon('credit-card', 'ab-i--sm')}${esc(humanize(rate.payment_type))}</span>`);

  const nightly = moneyParts(rate.nightly_rate, rate.currency || currency);
  const policy = [rate.cancellation_policy || 'Cancellation policy on request']
    // A deadline already passed (HyperGuest states a non-refundable plan as a
    // penalty from 999 days before check-in) is not a free window.
    .concat(
      rate.cancel_deadline && refundabilityOf(rate) !== 'non_refundable' && new Date(rate.cancel_deadline).getTime() > Date.now()
        ? [`free until ${fmtDate(rate.cancel_deadline)}`]
        : []
    )
    .join(' · ');

  return `<label class="ab-rate${isSel ? ' is-selected' : ''}">
    <input type="radio" name="rate-${esc(room.room_id)}" value="${esc(rate.rate_id)}" data-rate${isSel ? ' checked' : ''}>
    <span class="ab-rate-main">
      <span class="ab-rate-top">
        <span class="ab-rate-name ab-clamp-2">${esc(rate.name || 'Room rate')}</span>
        <span class="ab-rate-price">${esc(nightly.code)} ${esc(nightly.figure)}<small>per night</small></span>
      </span>
      <span class="ab-wrap" style="gap:var(--space-1)">${badges.join('')}</span>
      <span class="ab-rate-note ab-clamp-2" title="${esc(policy)}">${icon('clock', 'ab-i--sm')} ${esc(policy)}</span>${bedRateNote(rate)}${subjectPriceNote(rate)}
    </span>
  </label>`;
}

// Normalised board codes (§4.4 board_type) as an agent reads them.
const BOARD_LABELS = {
  RO: 'Room only',
  BB: 'Breakfast',
  HB: 'Half board',
  FB: 'Full board',
  AI: 'All inclusive',
};

/** The board an agent sees: the code's label, else the supplier's own words. */
function boardLabel(rate) {
  return BOARD_LABELS[rate.board_type] || rate.board_name || humanize(rate.board_type || '');
}

/** refundable | non_refundable | partially_refundable, from the boolean when the API predates the field. */
function refundabilityOf(rate) {
  return rate.refundability || (rate.refundable ? 'refundable' : 'non_refundable');
}

/* --------------------------------------------------------------------------
   Bed options (Expedia certification AP1, §4.4 "Bed options")
   ----------------------------------------------------------------------------
   A rate sold with several bed groups carries bed_options [{rate_id,
   description}]: the same rate at the same price, the first the default (its
   rate_id is the rate's offer handle), every further one quoted by its own
   handle. A pick is remembered per rate (property, supplier, the supplier's
   rate code and the options' wording), not per handle, so it survives a
   re-render or a fresh search that re-issues the handles: the same handle,
   else the same description, else the default. Memory only.
   -------------------------------------------------------------------------- */

/** rate key -> {id, description} of a non-default bed pick. */
const bedPicks = new Map();

function bedOptionsOf(rate) {
  return ((rate && rate.bed_options) || []).filter((o) => o && o.rate_id);
}

function bedKey(rate) {
  return [rate.property_id || '', rate.supplier_code || '', String(rate.rate_id || ''), bedOptionsOf(rate).map((o) => o.description).join('/')].join('|');
}

/** The bed option a rate stands for now: the remembered pick when still offered, else the first; null without options. */
function bedPicked(rate) {
  const opts = bedOptionsOf(rate);
  if (!opts.length) return null;
  const key = bedKey(rate);
  const want = bedPicks.get(key);
  const o = (want && (opts.find((x) => x.rate_id === want.id) || opts.find((x) => x.description === want.description))) || opts[0];
  if (o === opts[0]) bedPicks.delete(key);
  else bedPicks.set(key, { id: o.rate_id, description: o.description });
  return o;
}

/** The offer handle to quote for a rate: its picked bed option's, else its own. */
function bedHandle(rate) {
  const o = bedPicked(rate);
  return o && o !== bedOptionsOf(rate)[0] ? o.rate_id : rate.offer_id;
}

/** The bed wording a rate stands for (the pick, else bed_type); '' without one. */
function bedText(rate) {
  const o = bedPicked(rate);
  return String((o && o.description) || (rate && rate.bed_type) || '').trim();
}

/** Records a bed radio's pick (data-bed-key, data-bed-default). */
function chooseBed(radio) {
  const key = radio.dataset.bedKey;
  if (radio.dataset.bedDefault === '1') bedPicks.delete(key);
  else bedPicks.set(key, { id: radio.value, description: radio.nextElementSibling ? radio.nextElementSibling.textContent : '' });
}

/** A rate's bed: a radio group of its options (2+, the pick checked), else its
    one wording as text; with the request note. '' for a rate without beds.
    `name` names the radio group (unique on the page). */
function bedHTML(rate, name) {
  const opts = bedOptionsOf(rate);
  const text = String((opts[0] && opts[0].description) || rate.bed_type || '').trim();
  if (!text) return '';
  const note = `<span class="ab-bed-note">${esc(BED_NOTE)}</span>`;
  if (opts.length < 2) {
    return `<p class="ab-bed" data-bed>${icon('king-bed', 'ab-i--sm')}<span class="ab-bed-text">${esc(text)}</span>${note}</p>`;
  }
  const key = bedKey(rate);
  const cur = bedPicked(rate);
  return `<fieldset class="ab-bed ab-bed--pick" data-bed><legend class="ab-visually-hidden">Bed type</legend>${icon('king-bed', 'ab-i--sm')}${opts
    .map((o, i) => `<label class="ab-bed-opt"><input type="radio" name="${esc(name)}" value="${esc(o.rate_id)}" data-bed-pick data-bed-key="${esc(key)}" data-bed-default="${i ? 0 : 1}"${
      o === cur ? ' checked' : ''}><span>${esc(o.description)}</span></label>`)
    .join('')}${note}</fieldset>`;
}

/** The bed line inside a rate option (a label: no controls): its one wording, or how many it offers. */
function bedRateNote(rate) {
  const opts = bedOptionsOf(rate);
  const text = opts.length > 1 ? `Choice of ${opts.length} bed types` : String((opts[0] && opts[0].description) || rate.bed_type || '').trim();
  return text ? `<span class="ab-rate-note" data-rate-bed>${icon('king-bed', 'ab-i--sm')} ${esc(text)}</span>` : '';
}

const REFUNDABILITY_LABELS = {
  refundable: 'Refundable',
  non_refundable: 'Non-refundable',
  partially_refundable: 'Partially refundable',
};

// The price and the Book button sit under the rate options they price, laid out
// across the card rather than down a narrow column.
function roomSideMarkup(room, rate, { currency, nights }) {
  // The headline is what booking charges (total_rate). Taxes a supplier
  // itemises as payable at the property are not in it, so they are named
  // beside it rather than folded into the figure (§4.4 due_at_property).
  const total = moneyParts(rate.total_rate, rate.currency || currency);
  // One caption line, not two: the stay length and the tax note are the same
  // sentence about the same figure, and a room card carries this block per room.
  const due = Number(rate.due_at_property) || 0;
  const note = due > 0
    ? `${plural(nights, 'night')} total · + ${fmtMoney(due, rate.currency || currency)} payable at the property`
    : `${plural(nights, 'night')} total · incl. taxes and fees`;
  return `${bedHTML(rate, `bed-${room.room_id}`)}<div class="ab-room-foot-price">
      <p class="ab-row-price"><span class="ab-row-price-cur">${esc(total.code)}</span>${esc(total.figure)}</p>${supplierPriceNote(rate)}${subjectPriceNote(rate)}
      <p class="ab-caption">${esc(note)}</p>
    </div>
    <div class="ab-room-foot-cta">
      <p class="ab-caption">${
        // Free cancellation only while a stated free window is still open (or
        // none is stated); a partially refundable rate keeps its own icon.
        refundabilityOf(rate) === 'refundable' && !(rate.cancel_deadline && new Date(rate.cancel_deadline).getTime() <= Date.now())
          ? `${icon('free-cancellation', 'ab-i--sm')} Free cancellation`
          : refundabilityOf(rate) === 'partially_refundable'
            ? `${icon('partially-refundable', 'ab-i--sm')} Partially refundable`
            : `${icon('alert-triangle', 'ab-i--sm')} ${esc(REFUNDABILITY_LABELS[refundabilityOf(rate)] || 'Non-refundable')}`
      }</p>
      <button type="button" class="ab-btn ab-btn--brand" data-book="${esc(rate.rate_id)}"${bookAttrs()}>
        ${icon('check')}<span>Book</span>
      </button>${bookNotice()}
    </div>`;
}

function paintRoomSide(row, room, rate, { currency, nights }) {
  const side = $('[data-side]', row);
  if (side) side.innerHTML = roomSideMarkup(room, rate, { currency, nights });
}

/* ==========================================================================
   Multi-room — one rate picker per requested room (§4.4 occupancies)
   ----------------------------------------------------------------------------
   A rate whose room_indexes is [i] prices requested room i alone (HyperGuest);
   one without room_indexes prices every room together (Expedia, Juniper) and
   is booked on its own. A booking is one supplier, so a selection is one rate
   per requested room from one supplier, or one all-rooms rate.
   ========================================================================== */

/** The rates of a multi-room search, per requested room and for all rooms, cheapest first. */
function partyRates(rooms, partySize) {
  const perRoom = Array.from({ length: partySize }, () => []);
  const allRooms = [];
  rooms.forEach((room) =>
    (room.rates || []).forEach((rate) => {
      const idx = rate.room_indexes || [];
      if (!idx.length) allRooms.push({ room, rate });
      else if (idx.length === 1 && idx[0] >= 0 && idx[0] < partySize) perRoom[idx[0]].push({ room, rate });
    })
  );
  const byTotal = (a, b) => Number(a.rate.total_rate) - Number(b.rate.total_rate);
  perRoom.forEach((list) => list.sort(byTotal));
  allRooms.sort(byTotal);
  return { perRoom, allRooms };
}

/** One rate option of a multi-room picker: the room type is the headline, the rate below it. */
function partyRateOption(entry, { name, value, checked, currency, nights, bookable = false, bedName = '' }) {
  const { room, rate } = entry;
  const refund = refundabilityOf(rate);
  const badges = [refundBadge(refund)];
  const board = boardLabel(rate);
  if (board) badges.push(`<span class="ab-badge ab-badge--outline">${icon(iconOf(board), 'ab-i--sm')}${esc(board)}</span>`);
  if (rate.supplier_code) badges.push(`<span class="ab-badge ab-badge--outline">${icon('globe', 'ab-i--sm')}${esc(humanize(rate.supplier_code))}</span>`);
  const total = moneyParts(rate.total_rate, rate.currency || currency);
  // A supplier that names a rate after its room says nothing new the second time.
  const rateName = rate.name && rate.name.trim().toLowerCase() !== String(room.name || '').trim().toLowerCase() ? rate.name : '';
  const note = [rateName, rate.cancellation_policy].filter(Boolean).join(' · ');
  const main = `<span class="ab-rate-main">
      <span class="ab-rate-top">
        <span class="ab-rate-name ab-clamp-2">${esc(room.name || 'Room')}</span>
        <span class="ab-rate-price">${esc(total.code)} ${esc(total.figure)}<small>${esc(plural(nights, 'night'))}</small></span>
      </span>
      <span class="ab-wrap" style="gap:var(--space-1)">${badges.join('')}</span>
      ${note ? `<span class="ab-rate-note ab-clamp-2" title="${esc(note)}">${icon('clock', 'ab-i--sm')} ${esc(note)}</span>` : ''}${bookable ? '' : bedRateNote(rate)}${subjectPriceNote(rate)}
    </span>`;
  if (bookable) {
    return `<div class="ab-rate ab-rate--all">
      ${main}
      <span class="ab-rate-side">
        <button type="button" class="ab-btn ab-btn--brand ab-btn--sm" data-book-all="${esc(value)}"${bookAttrs()}>${icon('check', 'ab-i--sm')}<span>Book</span></button>
      </span>${bedHTML(rate, bedName)}
    </div>`;
  }
  const label = `<label class="ab-rate${checked ? ' is-selected' : ''}">
    <input type="radio" name="${esc(name)}" value="${esc(value)}" data-party-rate${checked ? ' checked' : ''}>
    ${main}
  </label>`;
  // A label holds no other control: a rate with bed options carries its radios under it.
  return bedOptionsOf(rate).length > 1 ? `<div class="ab-rate-group">${label}${bedHTML(rate, bedName)}</div>` : label;
}

/** The running selection: each requested room, what prices it, the total and the Book button. */
function partySelectionHTML(party, selection, { currency, nights }) {
  const chosen = selection.filter(Boolean);
  const complete = chosen.length === party.length;
  const suppliers = new Set(chosen.map((e) => e.rate.supplier_code).filter(Boolean));
  const mixed = suppliers.size > 1;
  const cur = (chosen[0] && chosen[0].rate.currency) || currency;
  const total = chosen.reduce((n, e) => n + Number(e.rate.total_rate || 0), 0);
  return `<div class="ab-kv">
      ${party
        .map((room, i) => {
          const e = selection[i];
          return `<div class="ab-kv-row">
            <span class="ab-kv-k">Room ${i + 1}<span class="ab-caption ab-muted"> · ${esc(roomGuests(room))}</span></span>
            <span class="ab-kv-v">${
              e ? `${esc(e.room.name || 'Room')} · ${esc(fmtMoney(e.rate.total_rate, e.rate.currency || currency))}` : '<span class="ab-muted">Choose a rate</span>'
            }</span>
          </div>`;
        })
        .join('')}
      <div class="ab-kv-row ab-kv-row--total">
        <span class="ab-kv-k">Total · ${esc(plural(nights, 'night'))}</span>
        <span class="ab-kv-v ab-num">${chosen.length ? esc(fmtMoney(total, cur)) : '—'}</span>
      </div>
    </div>
    ${
      mixed
        ? alertStrip('The rooms of one booking must come from one supplier. Pick rates of the same supplier for every room.', 'warning')
        : ''
    }
    <div class="ab-partysel-foot">
      <p class="ab-caption">${
        complete ? 'Every room has a rate.' : `${esc(plural(party.length - chosen.length, 'room'))} still without a rate.`
      }</p>
      <button type="button" class="ab-btn ab-btn--accent" data-book-party${complete && !mixed && !bookBlocked() ? '' : ' disabled'}${bookBlocked() ? ` title="${esc(bookingBlockedText())}"` : ''}>
        ${icon('check')}<span>Book ${esc(plural(party.length, 'room'))}</span>
      </button>${bookNotice()}
    </div>`;
}

function renderPartyRooms(host, { rooms, detail, hotels, state, currency, nights }) {
  const party = state.party;
  const { perRoom, allRooms } = partyRates(rooms, party.length);
  if (!perRoom.some((l) => l.length) && !allRooms.length) {
    host.innerHTML = emptyState({
      icon: 'bed',
      title: 'No rates for these rooms',
      body: 'No supplier priced this party for these dates. Try fewer rooms or different dates.',
    });
    return;
  }
  // The cheapest rate of each room, when one supplier prices every room.
  const selection = perRoom.map((list) => list[0] || null);
  const firstSupplier = selection[0] && selection[0].rate.supplier_code;
  if (selection.some((e) => !e) || selection.some((e) => e.rate.supplier_code !== firstSupplier)) selection.fill(null);

  host.innerHTML = `<div class="ab-stack-4">
      <div class="ab-card ab-partysel">
        <div class="ab-card-head"><h3>Your ${esc(plural(party.length, 'room'))}</h3></div>
        <div class="ab-card-body" data-party-selection>${partySelectionHTML(party, selection, { currency, nights })}</div>
      </div>
      ${party
        .map(
          (room, i) => `<section class="ab-card ab-card--pad ab-stack-3" data-party-room="${i}">
            <h3 class="ab-row-title">Room ${i + 1} <span class="ab-caption ab-muted">— ${esc(roomGuests(room))}</span></h3>
            ${
              perRoom[i].length
                ? `<div class="ab-rates" role="radiogroup" aria-label="Rates for room ${i + 1}">${perRoom[i]
                    .map((e, j) =>
                      partyRateOption(e, { name: `party-room-${i}`, value: String(j), checked: selection[i] === e, currency, nights, bedName: `bed-room-${i}-${j}` })
                    )
                    .join('')}</div>`
                : `<p class="ab-caption">${icon('info', 'ab-i--sm')} No rate prices this room on its own${
                    allRooms.length ? ' — book one of the rates for all rooms below' : ''
                  }.</p>`
            }
          </section>`
        )
        .join('')}
      ${
        allRooms.length
          ? `<section class="ab-card ab-card--pad ab-stack-3">
              <div>
                <h3 class="ab-row-title">For all ${esc(plural(party.length, 'room'))}</h3>
                <p class="ab-caption">One rate that prices every room together, booked on its own.</p>
              </div>
              <div class="ab-rates">${allRooms
                .map((e, j) => partyRateOption(e, { value: String(j), currency, nights, bookable: true, bedName: `bed-all-${j}` }))
                .join('')}</div>
            </section>`
          : ''
      }
    </div>`;

  const paint = () => {
    fill($('[data-party-selection]', host), partySelectionHTML(party, selection, { currency, nights }));
  };
  host.addEventListener('change', (e) => {
    const bed = e.target.closest('input[type=radio][data-bed-pick]');
    if (bed) { chooseBed(bed); return; }
    const radio = e.target.closest('input[type=radio][data-party-rate]');
    if (!radio) return;
    const section = radio.closest('[data-party-room]');
    const i = Number(section.dataset.partyRoom);
    selection[i] = perRoom[i][Number(radio.value)];
    $$('.ab-rate', section).forEach((r) => r.classList.toggle('is-selected', r.contains(radio)));
    paint();
  });
  host.addEventListener('click', (e) => {
    const all = e.target.closest('[data-book-all]');
    if (bookBlocked()) return; // booking is off while the subject cannot book (act-as.js)
    if (all) {
      const entry = allRooms[Number(all.dataset.bookAll)];
      if (canBookOnBehalf()) {
        openOnBehalfDialog({ detail: hotelOfRate(entry.rate, hotels, detail), offerIds: [bedHandle(entry.rate)], hasOffers: Boolean(entry.rate.offer_id), state, nights, currency });
        return;
      }
      openSelectionDialog({ detail: hotelOfRate(entry.rate, hotels, detail), lines: party.map(() => entry), entries: [entry], state, nights, currency });
      return;
    }
    if (e.target.closest('[data-book-party]') && selection.every(Boolean)) {
      if (canBookOnBehalf()) {
        // One offer per requested room, in room order (each by its picked bed option's handle).
        openOnBehalfDialog({
          detail: hotelOfRate(selection[0].rate, hotels, detail), offerIds: selection.map((e) => bedHandle(e.rate)),
          hasOffers: selection.every((e) => e.rate.offer_id), state, nights, currency,
        });
        return;
      }
      openSelectionDialog({ detail: hotelOfRate(selection[0].rate, hotels, detail), lines: selection.slice(), entries: selection.slice(), state, nights, currency });
    }
  });
}

/* ==========================================================================
   Booking dialog — quote, then create
   ========================================================================== */

/** The booking form: the guest (fixed to Test Test), email, phone and special instructions. */
function guestFormHTML() {
  return `<form id="bk-form" class="ab-stack-4" novalidate>
        ${sectionHead('Guest', 'fixed name')}
        <div class="ab-searchgrid">
          <div class="ab-field">
            <span class="ab-field-label">First name</span>
            <span class="ab-locked">${icon('lock')}<span>Test</span></span>
          </div>
          <div class="ab-field">
            <span class="ab-field-label">Last name</span>
            <span class="ab-locked">${icon('lock')}<span>Test</span></span>
          </div>
        </div>
        <p class="ab-hint">${icon('alert-triangle')} This creates a live supplier booking under the guest name
          <span class="ab-mono">Test Test</span>. Cancel it after testing.</p>

        <div class="ab-searchgrid">
          <div class="ab-field">
            <label for="bk-email">Email</label>
            <input class="ab-input" id="bk-email" name="email" type="email" required
              autocomplete="off" value="test@arabiabeds.com" data-autofocus>
          </div>
          <div class="ab-field">
            <label for="bk-phone">Phone</label>
            <input class="ab-input" id="bk-phone" name="phone" type="tel" autocomplete="off" value="+971500000000">
          </div>
        </div>
        <div class="ab-field">
          <label for="bk-notes">Special instructions</label>
          <textarea class="ab-textarea" id="bk-notes" name="special_instructions" rows="2"
            placeholder="Late arrival, high floor, airport transfer…"></textarea>
        </div>
        <div id="bk-error"></div>
      </form>`;
}

/** The booking dialog's body: the stay summary, the quote slot and the guest form. */
function bookingFormHTML(detail, room, rate, state, nights, currency) {
  return `<div class="ab-stack-4">
      <div class="ab-panel">
        <p class="ab-label">${esc(detail.name || 'Property')}</p>
        <p class="ab-caption">${esc(room.name || 'Room')} · ${esc(rate.name || 'Rate')}</p>
      </div>
      <div id="bk-quote">${skeletonLines(2, ['70%', '48%'])}</div>
      <div id="bk-terms">${rateTermsHTML(rate, rate.currency || currency)}</div>

      ${guestFormHTML()}

      ${sectionHead('Price')}
      <div class="ab-card ab-card--pad">
        <div class="ab-kv">
          ${kvRow('Stay', `${fmtDateRange(state.checkin, state.checkout)} · ${plural(nights, 'night')}`)}
          ${kvRow('Guests', partySummary(state.party))}
          ${bedTypeKV(bedText(rate))}
          ${kvRow('Rate per night', fmtMoney(rate.nightly_rate, rate.currency || currency))}
          ${supplierPriceNote(rate) ? kvRow('Supplier price', fmtMoney(rate.supplier_total_rate, rate.supplier_currency)) : ''}
          ${rate.taxes_and_fees ? kvRow('Taxes and fees', fmtMoney(rate.taxes_and_fees, rate.currency || currency)) : ''}
          ${kvRow('Cancellation', REFUNDABILITY_LABELS[refundabilityOf(rate)] || 'Non-refundable')}
          ${Number(rate.due_at_property) > 0 ? kvRow('Payable at the property', fmtMoney(rate.due_at_property, rate.currency || currency)) : ''}
          <div class="ab-kv-row ab-kv-row--total">
            <span class="ab-kv-k">Total charged now</span>
            <span class="ab-kv-v">${esc(fmtMoney(rate.total_rate, rate.currency || currency))}</span>
          </div>
        </div>
      </div>
    </div>`;
}

/** The quote's price-hold notice; the countdown fills [data-hold-timer]. */
function priceHeldHTML(quote, currency, holdToken) {
  return `<div class="ab-alert ab-alert--success" role="status">
          ${icon('lock', 'ab-i--md')}
          <span><strong class="ab-alert-title">Price held</strong>
            ${esc(fmtMoney(quote.display_total_rate ?? quote.total_rate, quote.display_currency || quote.currency || currency))} for this stay${
          quote.display_currency && quote.currency && quote.display_currency !== quote.currency
            ? ` (${esc(fmtMoney(quote.total_rate, quote.currency))} supplier)`
            : ''
        }${
          holdToken ? ` · hold <span class="ab-mono">${esc(holdToken)}</span>` : ''
        }<span data-hold-timer></span></span>
        </div>`;
}

/** The bed type the price check confirmed, in the dialog's Price card (replacing the searched one). */
function showQuotedBed(body, quote) {
  if (!quote || !String(quote.bed_type || '').trim()) return;
  const row = $('[data-bed-type]', body);
  if (row) row.outerHTML = bedTypeKV(quote.bed_type);
  else ($('.ab-kv-row--total', body) || $('[data-rate-total]', body))?.insertAdjacentHTML('beforebegin', bedTypeKV(quote.bed_type));
}

export function openBookingDialog({ detail, room, rate, state, nights, currency }) {
  let holdToken = null;
  let countdown = null;

  const overlay = openOverlay({
    title: 'Confirm booking',
    wide: true,
    body: `<div id="bk-body">${skeletonLines(4)}</div>`,
    footer: `
      <span class="ab-dialog-foot-note" id="bk-note"></span>
      <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
      <button type="submit" form="bk-form" class="ab-btn ab-btn--accent" id="bk-submit" disabled>
        ${icon('check')}<span>Confirm booking</span>
      </button>`,
    onMount: (h) => {
      renderBookingForm(h);
    },
    onClose: () => {
      if (countdown) clearInterval(countdown);
    },
  });

  async function renderBookingForm(h) {
    const body = $('#bk-body', h.body);
    const submit = $('#bk-submit', h.host);
    const note = $('#bk-note', h.host);

    body.innerHTML = bookingFormHTML(detail, room, rate, state, nights, currency);

    // A rate carries no offer_id when it came from a search response the
    // client held onto past its 15-minute live-offer window (§4.4); quoting
    // it without one is a guaranteed 400 in live mode, so refuse it here
    // and say that nothing was sent.
    if (!rate.offer_id) {
      fill(
        $('#bk-quote', h.body),
        alertStrip(
          'This rate came from a search that has since expired. Re-run the search to book it.',
          'warning',
          'Offer expired'
        )
      );
      note.textContent = 'Nothing was sent to the API.';
      return;
    }
    // Price-lock first, so the operator sees the hold before committing.
    try {
      const quote = await api.quote({
        // A picked bed option is quoted by its own handle (§4.4 "Bed options").
        offer_id: bedHandle(rate),
        property_id: propertyIdOfRate(rate, detail),
        room_id: String(room.room_id),
        rate_id: String(rate.rate_id),
        checkin: state.checkin,
        checkout: state.checkout,
        occupancy: Number(state.party[0].adults),
        currency: rate.currency || currency,
      });
      holdToken = quote.hold_token || null;
      const expiresAt = quote.expires_at ? new Date(quote.expires_at).getTime() : Date.now() + (quote.expires_in_sec || 0) * 1000;
      fill(
        $('#bk-quote', h.body),
        priceHeldHTML(quote, currency, holdToken)
      );
      showQuotedBed(h.body, quote);
      // The price check restates the supplier's taxes and remarks; show
      // those rather than the search's.
      if ((quote.tax_lines && quote.tax_lines.length) || (quote.remarks && quote.remarks.length)) {
        fill($('#bk-terms', h.body), rateTermsHTML(quote, quote.currency || currency));
      }
      submit.disabled = false;
      if (expiresAt) {
        const timer = $('[data-hold-timer]', h.body);
        const tick = () => {
          const left = Math.max(0, Math.round((expiresAt - Date.now()) / 1000));
          if (timer) timer.innerHTML = ` · expires in <span class="ab-num">${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}</span>`;
          if (left <= 0) {
            clearInterval(countdown);
            submit.disabled = true;
            fill($('#bk-quote', h.body), alertStrip('The price hold expired. Close this dialog and pick the rate again.', 'warning', 'Hold expired'));
          }
        };
        tick();
        countdown = setInterval(tick, 1000);
      }
    } catch (err) {
      fill($('#bk-quote', h.body), alertStrip(err.message, err.code === 'rule_violation' ? 'warning' : 'danger', 'Could not hold this rate'));
      submit.disabled = true;
      return;
    }

    $('#bk-form', h.body).addEventListener('submit', async (e) => {
      e.preventDefault();
      const form = e.currentTarget;
      const errBox = $('#bk-error', form);
      const email = form.email.value.trim();
      if (!email || !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) {
        errBox.innerHTML = alertStrip('Enter a valid email address for the itinerary.', 'warning');
        form.email.focus();
        return;
      }
      errBox.innerHTML = '';
      submit.disabled = true;
      $('span', submit).textContent = 'Booking…';
      try {
        const res = await api.createBooking({
          property_id: propertyIdOfRate(rate, detail),
          room_id: String(room.room_id),
          rate_id: String(rate.rate_id),
          checkin: state.checkin,
          checkout: state.checkout,
          occupancy: Number(state.party[0].adults),
          currency: rate.currency || currency,
          hold_token: holdToken || undefined,
          // Guest name is fixed by business rule 5; the UI never sends anything else.
          guest: { first_name: 'Test', last_name: 'Test', email, phone: form.phone.value.trim() },
          rooms: portalRoomGuests(state.party),
          special_instructions: form.special_instructions.value.trim() || undefined,
        });
        overlay.close('booked');
        toast(`Booking ${res.itinerary_id} ${humanize(res.status || 'confirmed')}.`, 'success');
        navigate(`/bookings/${encodeURIComponent(res.itinerary_id)}`);
      } catch (err) {
        // A create whose supplier answer is unknown is being confirmed
        // (Expedia TR7): no second attempt, point at the booking instead.
        if (isConfirmingAnswer(err)) {
          errBox.innerHTML = confirmingHTML(err.details.itinerary_id);
          $('span', submit).textContent = 'Being confirmed';
          return;
        }
        errBox.innerHTML = alertStrip(err.message, err.code === 'rule_violation' ? 'warning' : 'danger', 'Booking rejected');
        submit.disabled = false;
        $('span', submit).textContent = 'Confirm booking';
      }
    });
  }

  return overlay;
}

/* --------------------------------------------------------------------------
   Multi-room booking dialog — one quote (rate_ids) for the whole selection
   -------------------------------------------------------------------------- */

/** Each requested room of a selection or a quote: room, board, terms and price. */
function selectionRoomsHTML(party, lines, quote, currency) {
  const quoted = (quote && quote.rooms) || [];
  const cur = (quote && quote.currency) || currency;
  let beds = false;
  const rows = party
    .map((room, i) => {
      const q = quoted.find((r) => Number(r.room_index) === i);
      const line = lines[i];
      const rate = q || line.rate;
      const name = (q && q.room_name) || line.room.name || 'Room';
      const refund = refundabilityOf(rate);
      const price = Number(rate.total_rate) > 0 ? fmtMoney(rate.total_rate, q ? cur : rate.currency || currency) : 'priced with the other rooms';
      const facts = [name, boardLabel(rate), REFUNDABILITY_LABELS[refund] || 'Non-refundable', price].filter(Boolean);
      // The bed this room is booked with: the quote's, else the picked option's.
      const bed = String((q && q.bed_type) || (line && line.rate ? bedText(line.rate) : '') || '').trim();
      if (bed) beds = true;
      return `<div class="ab-kv-row">
        <span class="ab-kv-k">Room ${i + 1}<span class="ab-caption ab-muted"> · ${esc(roomGuests(room))}</span></span>
        <span class="ab-kv-v">${esc(facts.join(' · '))}${bed ? `<span class="ab-bed-line" data-room-bed>Bed type: ${esc(bed)}</span>` : ''}</span>
      </div>`;
    })
    .join('');
  return `<div class="ab-card ab-card--pad"><div class="ab-kv" data-selection-rooms>${rows}</div>${
    beds ? `<p class="ab-bed-note" data-bed-note>${esc(BED_NOTE)}</p>` : ''}</div>`;
}

function selectionFormHTML(detail, lines, entries, state, nights, currency) {
  const cur = entries[0].rate.currency || currency;
  const total = entries.reduce((n, e) => n + Number(e.rate.total_rate || 0), 0);
  return `<div class="ab-stack-4">
      <div class="ab-panel">
        <p class="ab-label">${esc(detail.name || 'Property')}</p>
        <p class="ab-caption">${esc(plural(state.party.length, 'room'))} · ${esc(fmtDateRange(state.checkin, state.checkout))}</p>
      </div>
      <div id="bk-quote">${skeletonLines(2, ['70%', '48%'])}</div>
      ${sectionHead('Rooms')}
      <div id="bk-rooms">${selectionRoomsHTML(state.party, lines, null, currency)}</div>
      <div id="bk-terms"></div>
      ${guestFormHTML()}
      ${sectionHead('Price')}
      <div class="ab-card ab-card--pad">
        <div class="ab-kv">
          ${kvRow('Stay', `${fmtDateRange(state.checkin, state.checkout)} · ${plural(nights, 'night')}`)}
          ${kvRow('Guests', partySummary(state.party))}
          ${entries.length === 1 ? bedTypeKV(bedText(entries[0].rate)) : ''}
          <div class="ab-kv-row ab-kv-row--total">
            <span class="ab-kv-k">Total charged now</span>
            <span class="ab-kv-v" data-selection-total>${esc(fmtMoney(total, cur))}</span>
          </div>
        </div>
      </div>
    </div>`;
}

/**
 * Quote and book a multi-room selection: `lines` is the entry pricing each
 * requested room, `entries` the distinct rates quoted (one per room, or the
 * one all-rooms rate) — sent as rate_ids, the offer handles a search returned.
 */
export function openSelectionDialog({ detail, lines, entries, state, nights, currency }) {
  let holdToken = null;
  let countdown = null;

  const overlay = openOverlay({
    title: `Confirm ${plural(state.party.length, 'room')}`,
    wide: true,
    body: `<div id="bk-body">${skeletonLines(4)}</div>`,
    footer: `
      <span class="ab-dialog-foot-note" id="bk-note"></span>
      <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
      <button type="submit" form="bk-form" class="ab-btn ab-btn--accent" id="bk-submit" disabled>
        ${icon('check')}<span>Confirm booking</span>
      </button>`,
    onMount: (h) => {
      render(h);
    },
    onClose: () => {
      if (countdown) clearInterval(countdown);
    },
  });

  async function render(h) {
    const body = $('#bk-body', h.body);
    const submit = $('#bk-submit', h.host);
    const note = $('#bk-note', h.host);
    body.innerHTML = selectionFormHTML(detail, lines, entries, state, nights, currency);

    if (entries.some((e) => !e.rate.offer_id)) {
      fill($('#bk-quote', h.body), alertStrip('These rates came from a search that has since expired. Re-run the search to book them.', 'warning', 'Offer expired'));
      note.textContent = 'Nothing was sent to the API.';
      return;
    }
    try {
      const quote = await api.quoteSelection(
        // Each rate by its picked bed option's handle, else its own.
        entries.map((e) => bedHandle(e.rate)),
        entries[0].rate.currency || currency
      );
      holdToken = quote.hold_token || null;
      fill($('#bk-quote', h.body), priceHeldHTML(quote, currency, holdToken));
      fill($('#bk-rooms', h.body), selectionRoomsHTML(state.party, lines, quote, currency));
      fill($('#bk-terms', h.body), rateTermsHTML(quote, quote.currency || currency));
      if (entries.length === 1) showQuotedBed(h.body, quote);
      const totalEl = $('[data-selection-total]', h.body);
      if (totalEl) totalEl.textContent = fmtMoney(quote.total_rate, quote.currency || currency);
      submit.disabled = false;
      const expiresAt = quote.expires_at ? new Date(quote.expires_at).getTime() : Date.now() + (quote.expires_in_sec || 0) * 1000;
      const timer = $('[data-hold-timer]', h.body);
      const tick = () => {
        const left = Math.max(0, Math.round((expiresAt - Date.now()) / 1000));
        if (timer) timer.innerHTML = ` · expires in <span class="ab-num">${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}</span>`;
        if (left <= 0) {
          clearInterval(countdown);
          submit.disabled = true;
          fill($('#bk-quote', h.body), alertStrip('The price hold expired. Close this dialog and pick the rates again.', 'warning', 'Hold expired'));
        }
      };
      tick();
      countdown = setInterval(tick, 1000);
    } catch (err) {
      fill($('#bk-quote', h.body), alertStrip(err.message, err.code === 'rule_violation' || err.code === 'conflict' ? 'warning' : 'danger', 'Could not hold these rates'));
      submit.disabled = true;
      return;
    }

    $('#bk-form', h.body).addEventListener('submit', async (e) => {
      e.preventDefault();
      const form = e.currentTarget;
      const errBox = $('#bk-error', form);
      const email = form.email.value.trim();
      if (!email || !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) {
        errBox.innerHTML = alertStrip('Enter a valid email address for the itinerary.', 'warning');
        form.email.focus();
        return;
      }
      errBox.innerHTML = '';
      submit.disabled = true;
      $('span', submit).textContent = 'Booking…';
      try {
        // The hold is the authority on the stay and every room (§4.5).
        const res = await api.createBooking({
          property_id: propertyIdOfRate(entries[0].rate, detail),
          currency: entries[0].rate.currency || currency,
          hold_token: holdToken || undefined,
          guest: { first_name: 'Test', last_name: 'Test', email, phone: form.phone.value.trim() },
          rooms: portalRoomGuests(state.party),
          special_instructions: form.special_instructions.value.trim() || undefined,
        });
        overlay.close('booked');
        toast(`Booking ${res.itinerary_id} ${humanize(res.status || 'confirmed')}.`, 'success');
        navigate(`/bookings/${encodeURIComponent(res.itinerary_id)}`);
      } catch (err) {
        // A create whose supplier answer is unknown is being confirmed
        // (Expedia TR7): no second attempt, point at the booking instead.
        if (isConfirmingAnswer(err)) {
          errBox.innerHTML = confirmingHTML(err.details.itinerary_id);
          $('span', submit).textContent = 'Being confirmed';
          return;
        }
        errBox.innerHTML = alertStrip(err.message, err.code === 'rule_violation' ? 'warning' : 'danger', 'Booking rejected');
        submit.disabled = false;
        $('span', submit).textContent = 'Confirm booking';
      }
    });
  }

  return overlay;
}

/** The one sentence a booking being confirmed shows (portal and on-behalf). */
const CONFIRMING_TEXT = 'The supplier did not answer in time. We are confirming this booking with them and it settles within a few minutes; do not book this stay again.';

/** A create answered 409 booking_in_progress for a followed-up row: the
    server names the booking being confirmed (details.confirming). An ordinary
    in-flight 409 carries no itinerary and is shown as before. */
export function isConfirmingAnswer(err) {
  const d = (err && err.details) || {};
  return err && err.status === 409 && d.reason === 'booking_in_progress' && d.confirming === true && !!d.itinerary_id;
}

/** The "being confirmed" state of the portal booking dialogs: a link to the
    booking and to the list, and no button to try again. */
export function confirmingHTML(itineraryId) {
  const id = String(itineraryId || '');
  return `<div class="ab-stack-2" data-booking-confirming>
    ${alertStrip(CONFIRMING_TEXT, 'warning', 'Being confirmed with the supplier')}
    <p class="ab-caption">Booking <span class="ab-mono" data-confirming-itinerary>${esc(id)}</span>:
      <a href="/bookings/${encodeURIComponent(id)}" data-link>open the booking</a> or
      <a href="/bookings" data-link>see all bookings</a>.</p>
  </div>`;
}

/** Every occupant of every requested room, named as business rule 5 names a
    portal booking's guests ("Test Test"), so the supplier receives a name for
    each passenger and the booking shows one per passenger. */
function portalRoomGuests(party) {
  return (party || []).map((r, i) => ({
    room_index: i,
    guests: Array.from({ length: Number(r.adults || 0) + (r.ages || []).length }, () => ({ first_name: 'Test', last_name: 'Test' })),
  }));
}

/* ==========================================================================
   On-behalf dialog: an operator books for the retail agency being searched as
   ----------------------------------------------------------------------------
   (contract §4.10 "Booking on behalf"). Opened only while act-as.js says the
   agency subject can book (canBookOnBehalf). Step 1 quotes the OFFER ids of the
   agency's own search (a bed option is its own offer id); step 2 is the guest;
   step 3 the result. Payment is the agency's credit only: the credit levels are
   shown, and the server refuses a booking any level cannot carry.
   ========================================================================== */

const INTL_PHONE = /^\+[1-9][0-9]{6,14}$/;
const ON_BEHALF_BOOKED_STATUS_WARN = new Set(['failed', 'cancelled']);

/** The phone as typed with its separators removed: '+' and digits only. */
function normalisePhone(v) {
  return String(v || '').replace(/[\s().-]/g, '');
}

/** Agency name with its path ("Root › Sub"), as text for esc(). */
function agencyLabel(a) {
  const path = a && a.path && a.path.length > 1 ? a.path.join(' › ') : '';
  return path || (a && (a.agency_name || a.name)) || '';
}

function onBehalfHeadHTML(agency) {
  return `<div class="ab-asbar" data-testid="on-behalf-head">
    <div class="ab-asbar-main"><span class="ab-chip"><b>Booking on behalf of</b> ${esc(agency.name)}</span>
      ${agency.path && agency.path.length > 1 ? `<span class="ab-caption ab-muted">${esc(agency.path.join(' › '))}</span>` : ''}</div>
    <p class="ab-caption ab-muted">${icon('info', 'ab-i--sm')} Paid on the agency's credit only. The agency receives the normal confirmation e-mail and voucher.</p>
  </div>`;
}

function creditLevelsHTML(levels) {
  const short = levels.filter((l) => !l.sufficient);
  const rows = levels
    .map((l) => `<tr data-credit-level="${esc(String(l.agency_id))}"${l.sufficient ? '' : ' class="ab-danger"'}>
      <td>${esc(l.agency_name || `Agency ${l.agency_id}`)}</td>
      <td class="ab-num">${esc(fmtMoney(l.needed, l.currency))}</td>
      <td class="ab-num">${l.unlimited ? 'No limit' : esc(fmtMoney(l.available, l.currency))}</td>
      <td>${l.sufficient
        ? `<span class="ab-badge ab-badge--success">${icon('check', 'ab-i--xs')} Sufficient</span>`
        : `<span class="ab-badge ab-badge--danger">${icon('alert-triangle', 'ab-i--xs')} Insufficient</span>`}</td>
    </tr>`)
    .join('');
  return `${short.length
    ? alertStrip(`The booking will be refused: ${short.map((l) => l.agency_name || `agency ${l.agency_id}`).join(', ')} ${short.length === 1 ? 'has' : 'have'} too little credit. There is no override.`, 'danger', 'Credit is short')
    : ''}
    <div class="ab-tablewrap"><table class="ab-table" style="min-width:0" data-credit-levels>
      <thead><tr><th scope="col">Agency (root first)</th><th scope="col">Needed</th><th scope="col">Available</th><th scope="col">Credit</th></tr></thead>
      <tbody>${rows}</tbody>
    </table></div>`;
}

function onBehalfTaxesHTML(q) {
  const t = q.taxes;
  if (!t) return '';
  const lines = (t.at_property || [])
    .map((i) => `<li>${esc(i.description || i.name)}: ${esc(fmtMoney(i.amount, i.currency))}${i.local_amount ? ` (${esc(fmtMoney(i.local_amount, i.local_currency))})` : ''}</li>`)
    .join('');
  return `${Number(t.included_total) > 0 ? kvRow('Taxes and fees (included)', fmtMoney(t.included_total, t.currency || q.currency)) : ''}${
    lines ? `<div class="ab-kv-row"><span class="ab-kv-k">Payable at the property</span><span class="ab-kv-v"><ul class="ab-remarks">${lines}</ul></span></div>` : ''}`;
}

// QuoteView embeds retail's Price without a key, so net_total sits at the top of the quote; a nested
// price object is read too in case the answer ever groups it.
function onBehalfQuoteHTML(res) {
  const q = res.quote || {};
  const cur = q.currency;
  const rooms = (q.rooms || []).length > 1 ? plural(q.rooms.length, 'room') : '';
  const remarks = (q.remarks || []).filter((r) => String(r).trim() !== '');
  const deadline = q.cancel_deadline && q.deadline_known !== false ? `, free until ${fmtDate(q.cancel_deadline)}` : '';
  return `<div class="ab-stack-4" data-ob-quote>
    <div class="ab-panel">
      <p class="ab-label">${esc(q.hotel_name || 'Hotel')}</p>
      <p class="ab-caption">${esc([q.room_name, q.board_name].filter(Boolean).join(' · '))}${rooms ? ` · ${esc(rooms)}` : ''}</p>
    </div>
    ${q.price_changed ? alertStrip('The supplier changed the price when it was re-checked. The agency price below is the current one.', 'warning', 'Price changed') : ''}
    <div class="ab-card ab-card--pad"><div class="ab-kv">
      ${kvRow('Stay', `${fmtDateRange(q.checkin, q.checkout)} · ${plural(q.nights || 0, 'night')}`)}
      ${kvRow('Cancellation', `${REFUNDABILITY_LABELS[q.refundability] || humanize(q.refundability || 'unknown')}${deadline}`)}
      ${onBehalfTaxesHTML(q)}
      ${kvRow('Supplier total (operator only)', fmtMoney(res.supplier_total, res.supplier_currency))}
      <div class="ab-kv-row ab-kv-row--total">
        <span class="ab-kv-k">Agency price</span>
        <span class="ab-kv-v ab-num" data-ob-price>${esc(fmtMoney(q.net_total ?? (q.price && q.price.net_total), cur))}</span>
      </div>
    </div></div>
    ${remarks.length ? `<div class="ab-alert" role="note">${icon('info', 'ab-i--md')}<span><strong class="ab-alert-title">Important information from the hotel</strong><ul class="ab-remarks">${remarks.map((r) => `<li>${esc(r)}</li>`).join('')}</ul></span></div>` : ''}
    ${sectionHead('Agency credit')}
    ${creditLevelsHTML(res.credit_levels || [])}
    <p class="ab-caption" data-ob-owner>${icon('user', 'ab-i--sm')} Attached to ${esc((res.owner && res.owner.full_name) || 'the agency\'s first admin')}; the agency sees "ArabiaBeds" as the booker.</p>
    <span data-hold-timer class="ab-caption ab-muted"></span>
  </div>`;
}

function onBehalfGuestFormHTML() {
  return `<form id="ob-form" class="ab-stack-4" style="margin-top:var(--space-5)" novalidate>
    ${sectionHead('Guest')}
    <div class="ab-searchgrid">
      <div class="ab-field"><label for="ob-first">First name</label><input class="ab-input" id="ob-first" name="first_name" type="text" required autocomplete="off" maxlength="100" data-autofocus></div>
      <div class="ab-field"><label for="ob-last">Last name</label><input class="ab-input" id="ob-last" name="last_name" type="text" required autocomplete="off" maxlength="100"></div>
    </div>
    <div class="ab-searchgrid">
      <div class="ab-field"><label for="ob-email">E-mail</label><input class="ab-input" id="ob-email" name="email" type="email" required autocomplete="off"></div>
      <div class="ab-field"><label for="ob-phone">Phone</label><input class="ab-input" id="ob-phone" name="phone" type="tel" required autocomplete="off" placeholder="+971501234567">
        <p class="ab-hint">International form, required: + and the country code, then the number.</p></div>
    </div>
    <div class="ab-field"><label for="ob-notes">Special requests</label>
      <textarea class="ab-textarea" id="ob-notes" name="special_requests" rows="2" maxlength="1000"></textarea></div>
    <div id="ob-error"></div>
  </form>`;
}

function onBehalfResultHTML(res, agency) {
  const b = res.booking || {};
  const bf = res.booked_for || agency;
  const status = String(b.status || '').toLowerCase();
  return `<div class="ab-stack-4" data-ob-result>
    ${b.confirming
      ? `<div data-ob-confirming>${alertStrip(CONFIRMING_TEXT, 'warning', 'Being confirmed with the supplier')}</div>`
      : ON_BEHALF_BOOKED_STATUS_WARN.has(status)
      ? alertStrip(`The booking ended ${humanize(status)}. Check it in the back-office before trying again.`, 'danger', 'Not booked')
      : alertStrip(`Booked for ${agencyLabel(bf) || agency.name}.`, 'success', status === 'confirmed' ? 'Booking confirmed' : `Booking ${humanize(status || 'created')}`)}
    <div class="ab-card ab-card--pad"><div class="ab-kv">
      <div class="ab-kv-row"><span class="ab-kv-k">Status</span><span class="ab-kv-v">${b.confirming ? statusPill('CONFIRMING') : statusPill(b.status)}</span></div>
      ${kvRow('Itinerary', b.itinerary_id || '')}
      ${kvRow('Retail booking', String(b.id || ''))}
      ${kvRow('Hotel', b.hotel_name || '')}
      ${b.checkin ? kvRow('Stay', fmtDateRange(b.checkin, b.checkout)) : ''}
      ${b.net_total != null ? kvRow('Agency price', fmtMoney(b.net_total, b.currency)) : ''}
      ${res.operator ? kvRow('Booked by operator', res.operator) : ''}
    </div></div>
    ${b.itinerary_id ? `<p class="ab-caption"><a href="/admin/backoffice?tab=bookings&itinerary=${encodeURIComponent(b.itinerary_id)}" data-link>Open in the back-office</a></p>` : ''}
  </div>`;
}

/**
 * Quote and book `offerIds` (one for a single rate, one per room for a party
 * selection) for the agency act-as.js is searching as.
 */
export function openOnBehalfDialog({ detail, offerIds, hasOffers = true, state, nights, currency }) {
  const agency = onBehalfInfo();
  if (!agency) return null;
  let quoteRes = null;
  let countdown = null;
  let booking = false;

  const overlay = openOverlay({
    title: 'Book on behalf of an agency',
    wide: true,
    body: `<div class="ab-stack-4">${onBehalfHeadHTML(agency)}<div id="ob-body">${skeletonLines(4)}</div></div>`,
    footer: `
      <span class="ab-dialog-foot-note" id="ob-note"></span>
      <button type="button" class="ab-btn ab-btn--outline" data-close>Close</button>
      <button type="submit" form="ob-form" class="ab-btn ab-btn--accent" id="ob-submit" disabled>
        ${icon('check')}<span>Book for the agency</span>
      </button>`,
    onMount: (h) => {
      run(h);
    },
    onClose: () => {
      if (countdown) clearInterval(countdown);
    },
  });

  async function run(h) {
    const body = $('#ob-body', h.body);
    const submit = $('#ob-submit', h.host);
    const note = $('#ob-note', h.host);
    if (!hasOffers || !offerIds.every(Boolean)) {
      body.innerHTML = alertStrip('This rate came from a search that has since expired. Re-run the search to book it.', 'warning', 'Offer expired');
      note.textContent = 'Nothing was sent to the API.';
      return;
    }
    try {
      quoteRes = await api.onBehalfQuote({ agency_id: agency.agencyId, search_id: agency.searchId, offer_ids: offerIds });
    } catch (err) {
      body.innerHTML = alertStrip(err.message, err.code === 'rule_violation' || err.status === 404 || err.status === 409 ? 'warning' : 'danger', 'Could not quote this rate');
      return;
    }
    const q = quoteRes.quote || {};
    body.innerHTML = `${onBehalfQuoteHTML(quoteRes)}${onBehalfGuestFormHTML()}`;
    submit.disabled = false;
    const expiresAt = q.expires_at ? new Date(q.expires_at).getTime() : 0;
    if (expiresAt) {
      const timer = $('[data-hold-timer]', h.body);
      const tick = () => {
        const left = Math.max(0, Math.round((expiresAt - Date.now()) / 1000));
        if (timer) timer.textContent = ` Quote expires in ${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}`;
        if (left <= 0 && !booking) {
          clearInterval(countdown);
          submit.disabled = true;
          $('#ob-error', h.body).innerHTML = alertStrip('The quote expired. Close this dialog and quote the rate again.', 'warning', 'Quote expired');
        }
      };
      tick();
      countdown = setInterval(tick, 1000);
    }

    $('#ob-form', h.body).addEventListener('submit', async (e) => {
      e.preventDefault();
      const form = e.currentTarget;
      const errBox = $('#ob-error', form);
      const first = form.first_name.value.trim();
      const last = form.last_name.value.trim();
      const email = form.email.value.trim();
      const phone = normalisePhone(form.phone.value);
      const warn = (msg, field) => {
        errBox.innerHTML = alertStrip(msg, 'warning');
        if (field) field.focus();
      };
      if (!first) return warn('Enter the guest\'s first name.', form.first_name);
      if (!last) return warn('Enter the guest\'s last name.', form.last_name);
      if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) return warn('Enter a valid e-mail address for the guest.', form.email);
      if (!INTL_PHONE.test(phone)) return warn('Enter the phone in international form: + and the country code, then the number, for example +971501234567.', form.phone);
      errBox.innerHTML = '';
      booking = true;
      submit.disabled = true;
      $('span', submit).textContent = 'Booking…';
      try {
        const res = await api.onBehalfBook({
          agency_id: agency.agencyId,
          quote_id: q.quote_id,
          guest: { first_name: first, last_name: last, email, phone },
          special_requests: form.special_requests.value.trim() || undefined,
        });
        if (countdown) clearInterval(countdown);
        body.innerHTML = onBehalfResultHTML(res, agency);
        submit.remove();
        note.textContent = '';
        announce('Booking created.');
      } catch (err) {
        booking = false;
        if (err.code === 'network' || !err.status || err.status >= 500) {
          // The booking may have been made: a retried book is refused as "quote expired or already used".
          errBox.innerHTML = alertStrip(
            `${err.message} The booking may still have been created. Check the agency's bookings in the back-office before quoting again; do not book twice.`,
            'danger',
            'Result unknown'
          );
          submit.remove();
          return;
        }
        errBox.innerHTML = alertStrip(
          err.status === 404 ? `${err.message} Close this dialog and quote the rate again.` : err.message,
          err.code === 'rule_violation' || err.status === 404 || err.status === 409 ? 'warning' : 'danger',
          'Booking rejected'
        );
        submit.disabled = false;
        $('span', submit).textContent = 'Book for the agency';
      }
    });
  }

  return overlay;
}
