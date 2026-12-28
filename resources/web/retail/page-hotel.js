/* Hotel detail (/hotels/<property_id>): the hotel's content, and its rooms
   and prices from the search the agent came from -- read from memory
   (search-run.js), never searched again. A cold load (a reload, a shared
   link) has no search in memory, so it shows the content and a form that
   searches dates for this one hotel. */

import { t } from './i18n.js';
import { api, esc, icon, errorHTML, fmtNumber } from './core.js';
import { ensureLeaflet } from './map.js';
import { ensureRun, runById, currentRun, runKey, subscribe, syncProgressBar, hideProgressBar } from './search-run.js';
import {
  parseParams, hasTarget, toQuery, requestBody, summaryText, searchFormHTML, wireSearchForm, starsHTML, roomsHTML,
  showNet, setShowNet, setCanBook, pickRate, boardLabel, roomThumbHTML, roomThumbEmptyHTML,
} from './search-ui.js';
import { startQuote } from './quote-store.js';
import { chooseBed } from './bed-choice.js';
import { addToOffer, setCanOffer } from './offer-store.js';
import { changeBannerHTML, fillChangeBanner } from './change-mode.js';
import { hotelPoliciesHTML } from './fragments.js';

const AMENITIES_SHOWN = 18;

export async function render(ctx) {
  const pid = decodeURIComponent(location.pathname.slice('/hotels/'.length)).trim();
  if (!pid) { ctx.navigate('/search', { replace: true }); return t('nav.search'); }
  const query = new URLSearchParams(location.search);
  const params = parseParams(location.search);
  window.scrollTo(0, 0);

  // The content of the supplier that won this hotel's price in the search
  // (sid), so the page describes the hotel the rates below are sold by. A
  // later revision may hand the price to another supplier: then the content
  // is read again and repainted in place (followContent below).
  let info = await api.hotel(pid, query.get('sid'));
  if (!ctx.alive()) return t('nav.search');

  // The search this page shows rooms from: the one named by sid, or the
  // current one if it is the same search (sid not yet known).
  let run = runById(query.get('sid'));
  if (!run) {
    const cur = currentRun();
    if (cur && hasTarget(params) && cur.key === runKey(params)) run = cur;
  }
  const fromList = run && !run.params.pid;
  const back = fromList
    ? `<a class="r-link" href="/search?${esc(toQuery({ ...run.params, change: params.change }))}" data-link>${icon('arrow-left', 'r-i--sm')}${esc(t('hotel.back'))}</a>`
    : `<a class="r-link" href="/search" data-link>${icon('arrow-left', 'r-i--sm')}${esc(t('hotel.newSearch'))}</a>`;

  // Everything drawn from `info` lives in these slots (the header and three
  // display:contents wrappers), so a new winner's content replaces exactly
  // them; the rooms card, the change banner and the scroll stay as they are.
  ctx.main.innerHTML = `<section class="r-page r-page--wide r-hotel-page">
    <div>${back}</div>
    ${changeBannerHTML(params.change)}
    <header class="r-hotel-head" data-info-head></header>
    <div class="r-contents" data-info-gallery></div>
    <section class="r-card r-rooms-card" aria-labelledby="rooms-title">
      <div class="r-rooms-head">
        <h2 class="r-card-title" id="rooms-title">${icon('bed')}<span>${esc(t('hotel.rooms'))}</span></h2>
        <div data-rooms-tools></div>
      </div>
      <div data-rooms></div>
    </section>
    <div class="r-contents" data-info-location></div>
    <div class="r-contents" data-info-more></div>
  </section>`;

  const main = ctx.main;
  setCanOffer(ctx.can('search'));
  fillChangeBanner(ctx, main, params.change);

  const slots = {
    head: main.querySelector('[data-info-head]'),
    gallery: main.querySelector('[data-info-gallery]'),
    location: main.querySelector('[data-info-location]'),
    more: main.querySelector('[data-info-more]'),
  };
  const drawn = {};
  let dropMap = null;
  ctx.onLeave(() => dropMap?.());

  /** Paints the blocks drawn from `next` into their slots. A slot whose markup
      did not change is left alone (its loaded photos, an expanded amenity
      list, a live map); a changed one is replaced and wired again. */
  function paintInfo(next) {
    info = next;
    const set = (k, html) => {
      if (drawn[k] === html) return false;
      drawn[k] = html;
      slots[k].innerHTML = html;
      return true;
    };
    set('head', headHTML(info));
    if (set('gallery', galleryHTML(info))) wireGallery(slots.gallery, info.images || [], info.name);
    if (set('location', locationHTML(info))) {
      dropMap?.();
      dropMap = wireMap(ctx, slots.location, info);
    }
    if (set('more', moreHTML(info))) {
      slots.more.querySelector('[data-more-amen]')?.addEventListener('click', (e) => {
        slots.more.querySelectorAll('.r-amenities li[hidden]').forEach((li) => { li.hidden = false; });
        e.currentTarget.remove();
      });
    }
  }
  paintInfo(info);

  // The content key of what the page shows is the one the hotel route
  // answered with (never the revision's). A revision whose key for this hotel
  // differs means another supplier now wins its price: read the content again
  // with the run's search id. Only the newest request may paint (requests
  // can overlap and answer out of order); a failed one leaves the page as it
  // is and the next differing update asks again.
  let shownKey = info.content_key || '';
  let askedKey = '';
  let askSeq = 0;
  function followContent(r) {
    const hotel = r.searchId && r.result && (r.result.hotels || []).find((h) => h.property_id === pid);
    const key = hotel && hotel.content_key;
    if (!key || key === shownKey || key === askedKey) return;
    askedKey = key;
    const seq = ++askSeq;
    api.hotel(pid, r.searchId).then((next) => {
      if (!ctx.alive() || seq !== askSeq) return;
      askedKey = '';
      shownKey = next.content_key || '';
      paintInfo(next);
      document.title = `${next.name || t('nav.search')} · ${t('app.title')}`;
    }).catch(() => {
      if (seq === askSeq) askedKey = '';
    });
  }

  const roomsEl = main.querySelector('[data-rooms]');
  const tools = main.querySelector('[data-rooms-tools]');
  tools.addEventListener('change', (e) => {
    if (e.target.name === 'shownet') { setShowNet(e.target.checked); paintRooms(); }
  });

  // A multi-room pick: remember it and repaint, keeping focus on it.
  roomsEl.addEventListener('change', (e) => {
    // A bed option: remembered, applied when the row's offer is used (no repaint).
    const bed = e.target.closest('input[data-bed-pick]');
    if (bed) { if (run) chooseBed(run.searchId, bed); return; }
    const radio = e.target.closest('input[data-pick]');
    const hotel = run && run.result && (run.result.hotels || []).find((h) => h.property_id === pid);
    if (!radio || !hotel) return;
    pickRate(run.searchId, hotel, run.result.occupancies.length, Number(radio.dataset.pick), radio.value);
    paintRooms();
    roomsEl.querySelector(`input[data-pick="${radio.dataset.pick}"][value="${CSS.escape(radio.value)}"]`)?.focus();
  });

  roomsEl.addEventListener('click', (e) => {
    const chip = e.target.closest('[data-room-board], [data-room-refundable]');
    if (chip) {
      if (chip.hasAttribute('data-room-refundable')) roomFilter.refundable = !roomFilter.refundable;
      else roomFilter.board = chip.dataset.roomBoard;
      paintRooms();
      return;
    }
    const thumb = e.target.closest('[data-room-photos]');
    if (thumb) {
      let urls = [];
      try { urls = JSON.parse(thumb.dataset.roomPhotos); } catch { urls = []; }
      if (urls.length > 1) {
        const i = (Number(thumb.dataset.i) + 1) % urls.length;
        thumb.dataset.i = String(i);
        thumb.querySelector('img').src = urls[i];
        const n = thumb.querySelector('.r-room-thumb-n');
        if (n) n.textContent = `${i + 1}/${urls.length}`;
      }
      return;
    }
    const add = e.target.closest('[data-offer-add]');
    if (add && run) { addToOffer(ctx, add, run.searchId); return; }
    const book = e.target.closest('[data-book]');
    // The URL, not the run: the change id rides on whatever this page shows.
    if (book && run) startQuote(ctx, book, run.searchId, parseParams(location.search).change);
  });

  // A broken room picture becomes the placeholder (error does not bubble:
  // listen in the capture phase).
  roomsEl.addEventListener('error', (e) => {
    const img = e.target;
    if (!(img instanceof HTMLImageElement)) return;
    const holder = img.closest('.r-room-thumb');
    if (holder) holder.outerHTML = roomThumbEmptyHTML();
  }, true);

  let unsubscribe = null;

  const formFor = (p, lead) => `${lead ? `<p class="r-muted">${esc(lead)}</p>` : ''}
    ${searchFormHTML({ ...p, pid, rid: '', d: info.name }, { property: { id: pid, name: info.name }, compact: true })}`;

  function wireForm() {
    const form = roomsEl.querySelector('[data-search-form]');
    if (!form) return;
    wireSearchForm(form, (p) => {
      const next = { ...p, pid, rid: '', d: info.name };
      attach(ensureRun(next, requestBody(next), { force: true }));
      history.replaceState(null, '', `/hotels/${encodeURIComponent(pid)}?${toQuery(next)}`);
    });
  }

  // The photos of the room types this search offered (each its own supplier's)
  // and the room types it found no rate for, and each offer's supplier taxes
  // (keyed by offer_id; a results-list run carries none on its rates) -- read once per search and
  // search state (the unavailable room types only once it is complete), then
  // painted into the rooms.
  let media = { rooms: new Map(), unavailable: [], taxes: {} };
  let mediaKey = '';
  const roomFilter = { board: '', refundable: false };

  function loadMedia() {
    if (!run || !run.searchId) return;
    const key = `${run.searchId}|${run.done ? 1 : 0}`;
    if (key === mediaKey) return;
    mediaKey = key;
    api.hotelRooms(pid, run.searchId).then((m) => {
      if (!ctx.alive() || key !== mediaKey) return;
      media = {
        rooms: new Map((m.rooms || []).map((r) => [r.room_id, r.images || []])),
        unavailable: m.done ? (m.unavailable || []) : [],
        taxes: (m.taxes && typeof m.taxes === 'object') ? m.taxes : {},
      };
      paintRooms();
    }).catch(() => { /* photos are a nicety: the rooms still show */ });
  }

  // A rate's taxes: its own (a single-hotel run), else the rooms answer's by offer id.
  const rateTaxes = (rate) => rate.taxes ?? media.taxes[rate.offer_id];

  // The rate filter of the room controls (meal plan, free cancellation).
  const rateOK = (rate) => (!roomFilter.board || rate.board_type === roomFilter.board)
    && (!roomFilter.refundable || rate.refundability === 'refundable');

  function filterBarHTML(hotel) {
    const rooms = hotel.rooms || [];
    const rates = rooms.reduce((n, r) => n + (r.rates || []).length, 0);
    if (rooms.length <= 3 && rates <= 6) return '';
    const boards = [...new Set(rooms.flatMap((r) => (r.rates || []).map((x) => x.board_type)))].filter(Boolean);
    const chip = (board, label) => `<button type="button" class="r-chip" data-room-board="${esc(board)}" aria-pressed="${roomFilter.board === board}">${esc(label)}</button>`;
    return `<div class="r-room-filters" role="group" aria-label="${esc(t('rooms.filterLabel'))}">
      ${boards.length > 1 ? chip('', t('rooms.filterAll')) + boards.map((b) => chip(b, boardLabel(b))).join('') : ''}
      <button type="button" class="r-chip" data-room-refundable aria-pressed="${roomFilter.refundable}">${esc(t('rooms.filterRefundable'))}</button>
    </div>`;
  }

  function unavailableHTML() {
    const list = media.unavailable;
    if (!list.length) return '';
    return `<details class="r-unavail"><summary>${esc(t('hotel.unavailable', { n: list.length }))}</summary>
      <p class="r-hint">${esc(t('hotel.unavailableHint'))}</p>
      <ul class="r-unavail-list">${list.map((u) => `<li>${u.images && u.images.length
    ? `<span class="r-room-thumb"><img src="${esc(u.images[0])}" alt="" loading="lazy" referrerpolicy="no-referrer"></span>` : roomThumbEmptyHTML()}<span>${esc(u.name)}</span></li>`).join('')}</ul>
    </details>`;
  }

  // What paintRooms draws from the run: this hotel (replaced whole by every
  // revision that changes it), whether the search is over, the progress.
  let lastSig = null;
  const paintSig = (r) => [r.result?.hotels?.find((h) => h.property_id === pid) ?? null, r.done, r.error,
    r.failure, r.progress?.answered, r.progress?.total];
  const sameSig = (a, b) => !!a && !!b && a.length === b.length && a.every((v, i) => v === b[i]);

  function paintRooms() {
    if (run) lastSig = paintSig(run);
    tools.innerHTML = '';
    if (!run) {
      roomsEl.innerHTML = formFor(params, t('hotel.searchDates'));
      wireForm();
      return;
    }
    const res = run.result;
    const p = run.progress;
    const progressLine = p && p.total > 0 ? t('search.progress') : t('search.progressStart');
    const progress = `<div class="r-progress" role="status"><span class="r-spinner" aria-hidden="true"></span>
      <span>${esc(progressLine)}</span></div>`;
    // A running search shows on the window's top edge; nothing above the
    // rooms appears or disappears with it, so the rooms never move.
    syncProgressBar(run, progressLine);
    const stay = `<p class="r-rooms-stay r-num">${icon('calendar', 'r-i--sm')}<span>${esc(summaryText(run.params))}</span></p>`;
    if (run.error) {
      roomsEl.innerHTML = `${errorHTML(run.error)}${formFor({ ...run.params, change: params.change }, '')}`;
      wireForm();
      return;
    }
    const hotel = res && (res.hotels || []).find((h) => h.property_id === pid);
    if (!hotel) {
      if (!run.done) { roomsEl.innerHTML = stay + progress; return; }
      const why = run.failure && !res ? errorHTML(run.failure) : '';
      roomsEl.innerHTML = `${stay}${why}<p class="r-alert r-alert--info">${icon('info')}<span>${esc(t('hotel.noRooms'))}</span></p>
        ${formFor({ ...run.params, change: params.change }, t('hotel.tryOtherDates'))}`;
      wireForm();
      return;
    }
    setCanBook(ctx.can('book'));
    if (Number(res.markup_percent) > 0) {
      tools.innerHTML = `<label class="r-switch"><input type="checkbox" name="shownet"${showNet() ? ' checked' : ''}><span>${esc(t('price.showNet'))}</span></label>`;
    }
    roomsEl.innerHTML = `${stay}
      ${run.done && res.partial ? `<p class="r-note">${icon('alert-circle', 'r-i--sm')}${esc(t('search.partial'))}</p>` : ''}
      ${filterBarHTML(hotel)}
      ${roomsHTML(hotel, res, showNet(), rateOK, run.searchId, { photos: media.rooms, taxes: rateTaxes })}
      ${run.done ? unavailableHTML() : ''}`;
    loadMedia();
  }

  function attach(r) {
    unsubscribe?.();
    run = r;
    // A request made for another run may no longer paint.
    askSeq++;
    askedKey = '';
    paintRooms();
    followContent(run);
    unsubscribe = subscribe(run, (x) => {
      if (!ctx.alive() || x !== run) return false;
      // Once the server has named the search, put it in the URL so back and
      // forward find this run again.
      if (x.searchId && !new URLSearchParams(location.search).get('sid') && location.pathname.startsWith('/hotels/')) {
        history.replaceState(null, '', `/hotels/${encodeURIComponent(pid)}?sid=${encodeURIComponent(x.searchId)}&${toQuery({ ...x.params, change: params.change })}`);
      }
      // A new winner of this hotel's price: its own content (in place).
      followContent(x);
      // The search keeps answering revision after revision, most of them
      // about other hotels: the rooms repaint only when something they show
      // changed (this hotel's data, the progress, the end).
      const sig = paintSig(x);
      if (sameSig(sig, lastSig)) return true;
      paintRooms();
      return true;
    });
  }

  ctx.onLeave(hideProgressBar);
  if (run) attach(run); else paintRooms();
  return info.name || t('nav.search');
}

/** The header: name, stars, place and the check-in/out and phone facts. */
function headHTML(info) {
  const place = [info.address, info.city, info.country_code].filter(Boolean).join(', ');
  const facts = [
    info.checkin_begin ? `<div class="r-fact">${icon('log-in')}<span><small>${esc(t('hotel.checkinFrom'))}</small><strong class="r-num">${esc(info.checkin_begin)}</strong></span></div>` : '',
    info.checkout_time ? `<div class="r-fact">${icon('log-out')}<span><small>${esc(t('hotel.checkoutUntil'))}</small><strong class="r-num">${esc(info.checkout_time)}</strong></span></div>` : '',
    info.phone ? `<div class="r-fact">${icon('phone')}<span><small>${esc(t('hotel.phone'))}</small><a class="r-num" href="tel:${esc(info.phone.replace(/[^\d+]/g, ''))}">${esc(info.phone)}</a></span></div>` : '',
  ].join('');
  return `<div class="r-hotel-head-main">
      <h1 class="r-break">${esc(info.name)}</h1>
      <div class="r-hotel-head-meta">${starsHTML(info.star_rating)}
        ${place ? `<p class="r-hotel-place">${icon('map-pin', 'r-i--sm')}<span>${esc(place)}</span></p>` : ''}</div>
    </div>
    ${facts ? `<div class="r-facts">${facts}</div>` : ''}`;
}

/** The amenities card and the check-in instructions card. Measurements
    ("Elevator door width (inches) - 60") are kept, after the rest. */
function moreHTML(info) {
  const amen = sortAmenities(info.amenities || []);
  // The structured stay terms (hotel_policies) carry the check-in
  // instructions too; the old text block is drawn only without them.
  const policies = hotelPoliciesHTML(info.hotel_policies, { limit: 4 });
  const instructions = policies ? '' : htmlToText(info.checkin_instructions);
  return `${amen.length ? `<section class="r-card">
      <h2 class="r-card-title">${icon('sparkles')}<span>${esc(t('hotel.amenities'))}</span></h2>
      <ul class="r-amenities">${amen.map((a, i) => `<li${i >= AMENITIES_SHOWN ? ' hidden' : ''}>${icon('check', 'r-i--sm')}<span>${esc(a)}</span></li>`).join('')}</ul>
      ${amen.length > AMENITIES_SHOWN ? `<button type="button" class="r-link" data-more-amen>${esc(t('hotel.allAmenities', { n: fmtNumber(amen.length) }))}</button>` : ''}
    </section>` : ''}
    ${instructions ? `<section class="r-card">
      <h2 class="r-card-title">${icon('info')}<span>${esc(t('hotel.instructions'))}</span></h2>
      <p class="r-prewrap">${esc(instructions)}</p>
    </section>` : ''}
    ${policies}`;
}

/** Supplier check-in instructions arrive as HTML. They are shown as TEXT:
    parsed in an inert document (DOMParser runs no script and loads nothing),
    block ends turned into line breaks, then only the text kept. */
function htmlToText(html) {
  if (!html) return '';
  const marked = String(html).replace(/<\s*br\s*\/?>/gi, '\n').replace(/<\/\s*(p|li|div|h\d)\s*>/gi, '\n');
  const doc = new DOMParser().parseFromString(marked, 'text/html');
  // A script's or style's source is not prose a guest should read.
  doc.body.querySelectorAll('script, style, template, noscript').forEach((el) => el.remove());
  const text = doc.body.textContent || '';
  return text.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
}

/** Facilities in the supplier's words, measurements last. */
function sortAmenities(list) {
  const measure = (a) => /\d/.test(a) && /\((?:inches|centimeters|ft|feet|meters|metres|cm|m)\)/i.test(a);
  return [...list.filter((a) => !measure(a)), ...list.filter(measure)];
}

/** The photos as a mosaic: one large and four small, the last carrying how
    many more there are. Any photo opens the full-size viewer. */
function galleryHTML(info) {
  const imgs = info.images || [];
  if (!imgs.length) {
    return `<div class="r-mosaic r-mosaic--empty">${icon('image', 'r-i--xl')}<span class="r-muted">${esc(t('hotel.noImages'))}</span></div>`;
  }
  const tiles = imgs.slice(0, 5);
  const more = imgs.length - tiles.length;
  return `<div class="r-mosaic r-mosaic--${tiles.length}" role="group" aria-label="${esc(t('hotel.photos'))}">
    ${tiles.map((src, i) => `<button type="button" class="r-mosaic-tile" data-gal-open="${i}"
      aria-label="${esc(t('hotel.photoOf', { name: info.name, n: i + 1, total: imgs.length }))}">
      <img src="${esc(src)}" alt="" ${i ? 'loading="lazy"' : ''} referrerpolicy="no-referrer">
    </button>`).join('')}
    ${imgs.length > 1 ? `<button type="button" class="r-mosaic-all" data-gal-open="0">${icon('images', 'r-i--sm')}<span>${
      esc(more > 0 ? t('hotel.morePhotos', { n: fmtNumber(more) }) : t('hotel.allPhotos'))}</span></button>` : ''}
  </div>
  <dialog class="r-lightbox" data-lightbox aria-label="${esc(t('hotel.photos'))}">
    <button type="button" class="r-lightbox-close" data-gal-close aria-label="${esc(t('common.close'))}">${icon('x')}</button>
    <img data-gal-img alt="" referrerpolicy="no-referrer">
    ${imgs.length > 1 ? `<button type="button" class="r-gallery-btn r-gallery-prev" data-gal="-1" aria-label="${esc(t('hotel.prevImage'))}">${icon('chevron-left')}</button>
    <button type="button" class="r-gallery-btn r-gallery-next" data-gal="1" aria-label="${esc(t('hotel.nextImage'))}">${icon('chevron-right')}</button>` : ''}
    <span class="r-gallery-count r-num" aria-live="polite" data-gal-count></span>
  </dialog>`;
}

function wireGallery(root, imgs, name) {
  const box = root.querySelector('[data-lightbox]');
  if (!box) return;
  const img = box.querySelector('[data-gal-img]');
  const count = box.querySelector('[data-gal-count]');
  let i = 0;
  const show = () => {
    img.src = imgs[i];
    img.alt = t('hotel.photoOf', { name, n: i + 1, total: imgs.length });
    count.textContent = `${i + 1} / ${imgs.length}`;
  };
  const step = (d) => { i = (i + d + imgs.length) % imgs.length; show(); };
  root.querySelector('.r-mosaic').addEventListener('click', (e) => {
    const b = e.target.closest('[data-gal-open]');
    if (!b) return;
    i = Number(b.dataset.galOpen);
    show();
    box.showModal();
  });
  box.addEventListener('click', (e) => {
    if (e.target === box || e.target.closest('[data-gal-close]')) { box.close(); return; }
    const b = e.target.closest('[data-gal]');
    if (b) step(Number(b.dataset.gal));
  });
  box.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowRight') step(1);
    else if (e.key === 'ArrowLeft') step(-1);
  });
  // A broken mosaic tile shows the placeholder; in the viewer it is skipped once.
  root.querySelector('.r-mosaic').addEventListener('error', (e) => {
    if (e.target.tagName === 'IMG') e.target.replaceWith(Object.assign(document.createElement('span'), { className: 'r-mosaic-broken' }));
  }, true);
  let failures = 0;
  img.addEventListener('error', () => { if (++failures < imgs.length) step(1); });
  img.addEventListener('load', () => { failures = 0; });
}

/** The location card: a map slot (filled by wireMap) and the nearby places. */
function locationHTML(info) {
  const has = info.latitude != null && info.longitude != null;
  const near = info.nearby || [];
  const kind = (type) => (type === 'airport' ? t('hotel.nearbyAirport')
    : type === 'point_of_interest' ? t('hotel.nearbyPoi') : t('hotel.nearbyNeighborhood'));
  const dist = (m) => (m < 1000 ? t('hotel.distanceM', { n: fmtNumber(m, 0) }) : t('hotel.distanceKm', { n: fmtNumber(m / 1000, 1) }));
  if (!has && !near.length) return '';
  return `<section class="r-card r-location" aria-labelledby="loc-title">
    <h2 class="r-card-title" id="loc-title">${icon('map-pin')}<span>${esc(t('hotel.location'))}</span></h2>
    ${has ? `<div class="r-map" data-hotel-map role="img" aria-label="${esc(t('hotel.mapLabel', { name: info.name }))}"></div>` : `<p class="r-muted">${esc(t('hotel.mapNoCoords'))}</p>`}
    ${near.length ? `<h3 class="r-eyebrow">${esc(t('hotel.nearby'))}</h3>
    <ul class="r-nearby">${near.map((p) => `<li><span>${esc(p.name)} <small class="r-muted">${esc(kind(p.type))}</small></span><span class="r-num r-muted">${esc(dist(p.distance_m))}</span></li>`).join('')}</ul>` : ''}
  </section>`;
}

/** Leaflet loads on demand; the hotel and its nearby places are circle
    markers (no marker images) with escaped tooltips. Tiles are the portal's:
    tile.openstreetmap.org. A failed load leaves a note instead of a map.
    Returns the function that removes the map (a repaint of the location
    card, leaving the page), or null when there is nothing to draw. */
function wireMap(ctx, root, info) {
  const el = root.querySelector('[data-hotel-map]');
  if (!el) return null;
  let map = null;
  let gone = false;
  ensureLeaflet().then((L) => {
    if (gone || !ctx.alive() || !el.isConnected) return;
    const pos = [Number(info.latitude), Number(info.longitude)];
    map = L.map(el, { scrollWheelZoom: false }).setView(pos, 14);
    L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
      maxZoom: 19,
      attribution: '&copy; <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">OpenStreetMap</a>',
    }).addTo(map);
    const css = getComputedStyle(document.documentElement);
    const brand = css.getPropertyValue('--brand').trim() || '#0b3d5c';
    const accent = css.getPropertyValue('--brand-accent').trim() || '#e07a1f';
    const pts = [pos];
    for (const p of info.nearby || []) {
      const at = [Number(p.latitude), Number(p.longitude)];
      if (!Number.isFinite(at[0]) || !Number.isFinite(at[1])) continue;
      pts.push(at);
      L.circleMarker(at, { radius: 6, color: '#fff', weight: 2, fillColor: accent, fillOpacity: 1 })
        .bindTooltip(esc(p.name)).addTo(map);
    }
    L.circleMarker(pos, { radius: 10, color: '#fff', weight: 3, fillColor: brand, fillOpacity: 1 })
      .bindTooltip(esc(info.name), { permanent: false }).addTo(map);
    if (pts.length > 1) map.fitBounds(pts, { padding: [24, 24], maxZoom: 15, animate: false });
    setTimeout(() => { if (!gone) map.invalidateSize(); }, 150);
  }).catch(() => {
    if (!gone && el.isConnected) el.outerHTML = `<p class="r-muted">${esc(t('hotel.mapFailed'))}</p>`;
  });
  return () => { gone = true; map?.remove(); map = null; };
}
