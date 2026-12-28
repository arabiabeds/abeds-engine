/* Hotel search (/search): the form, then the live results. The first revision
   is on screen as soon as the server answers it; each later one changes only
   the cards whose hotel changed, in place, keeping the agent's scroll
   position, the hotels they opened and the client-side filters they set.
   While the search runs the list is not re-sorted under the agent (new
   hotels are appended); the server's order is applied when it completes. See
   search-run.js for the run itself. */

import { t } from './i18n.js';
import { esc, icon, errorHTML, fmtMoney, fmtNumber, showFormError } from './core.js';
import { ensureLeaflet } from './map.js';
import { ensureRun, markFresh, subscribe, currentRun, markTouched, setOrder, syncProgressBar, hideProgressBar } from './search-run.js';
import {
  BOARDS, REFUNDS, SORTS, boardLabel, refundLabel, sortLabel, parseParams, hasTarget, toQuery, requestBody,
  summaryText, searchFormHTML, wireSearchForm, starsHTML, roomsHTML, showNet, setShowNet, setCanBook,
  partyCheapest, pickRate, DISTANCES, MAX_BBOX_SPAN, distanceText, rememberSearch, nightsText,
} from './search-ui.js';
import { startQuote } from './quote-store.js';
import { chooseBed } from './bed-choice.js';
import { addToOffer, offerAddButtonHTML, cheapestOfferIds, setCanOffer } from './offer-store.js';
import { changeBannerHTML, fillChangeBanner } from './change-mode.js';

/** Starts a search from a form: the URL carries the parameters, so reload and
    back/forward repeat it. Shared with the home screen. */
export function submitSearch(ctx, p) {
  // Re-searching from the results page keeps the filters that are still
  // valid for the new search (see initialFilters).
  const prev = currentRun();
  carried = prev && prev.filters ? { from: prev.params, filters: prev.filters } : null;
  const q = toQuery(p);
  if (!p.bb) rememberSearch(p);
  markFresh();
  ctx.navigate(`/search?${q}`, { replace: location.pathname === '/search' && location.search.slice(1) === q });
}

// The filters of the results page a new search was started from.
let carried = null;

/** The client-side filters of a new run. Board, cancellation and stars come
    from the search itself (the form sends them, so they show selected on the
    rail); the hotel selection, the typed name and the price cap are kept
    from the previous search only while it was for the same place. */
function initialFilters(params) {
  const f = { b: new Set(params.b), rf: new Set(params.rf), st: params.st || 0, max: null, q: '', hotels: new Set(), dist: 0 };
  const old = carried;
  carried = null;
  if (old && ['d', 'rid', 'pid'].every((k) => old.from[k] === params[k])) {
    f.max = old.filters.max ?? null;
    f.q = old.filters.q || '';
    f.hotels = new Set(old.filters.hotels || []);
    f.dist = old.filters.dist || 0;
  }
  return f;
}

/** True when the rail's board / cancellation / stars are looser than what the
    search asked the server for: the missing hotels need a new search. */
function widensSearch(f, params) {
  const within = (set, sent) => !sent.length || (set.size > 0 && [...set].every((v) => sent.includes(v)));
  return !within(f.b, params.b) || !within(f.rf, params.rf) || f.st < (params.st || 0);
}

/** The search page before a search: the title and the full form. */
function searchStartHTML(params) {
  return `<section class="r-page">
      <header class="r-page-head"><div>
        <h1>${esc(t('search.title'))}</h1>
        <p class="r-muted">${esc(t('search.intro'))}</p>
      </div></header>
      ${changeBannerHTML(params.change)}
      ${searchFormHTML(params)}
    </section>`;
}

/** The results page frame: the summary, the folded form, the filters and the list slots. */
function resultsPageHTML(params, run) {
  return `<section class="r-page r-page--wide">
    ${changeBannerHTML(params.change)}
    <header class="r-res-head">
      <div class="r-res-title">
        <h1 class="r-break">${esc(params.bb ? t('map.area') : params.d)}</h1>
        <p class="r-muted r-num">${esc(summaryText({ ...params, d: '', bb: null }))}${
          params.m ? ` · ${esc(t('search.markupShort', { pct: fmtNumber(params.m) }))}` : ''}</p>
      </div>
      <button type="button" class="r-btn r-btn--outline" data-edit aria-expanded="false" aria-controls="r-edit-form">${icon('pencil')}<span>${esc(t('search.change'))}</span></button>
    </header>
    <div data-form-slot id="r-edit-form" hidden>${searchFormHTML(params, { compact: true })}</div>
    <div data-status></div>
    <div class="r-results-layout">
      <button type="button" class="r-btn r-btn--outline r-filters-toggle" data-filters-toggle aria-expanded="false" aria-controls="r-filters">
        ${icon('filter')}<span>${esc(t('filter.title'))}</span><span class="r-badge" data-filter-count hidden></span></button>
      ${filtersHTML(run)}
      <div class="r-results-main">
        <div class="r-results-bar" data-bar></div>
        <div class="r-resmap" data-map hidden>
          <div class="r-resmap-canvas" data-map-canvas></div>
          <button type="button" class="r-btn r-btn--primary r-btn--sm r-resmap-area" data-area hidden>${icon('search')}<span></span></button>
          <p class="r-resmap-note r-muted" data-map-note hidden></p>
        </div>
        <ul class="r-results" data-list aria-live="off"></ul>
        <nav class="r-pages" data-pages aria-label="${esc(t('search.pages'))}" hidden></nav>
      </div>
    </div>
  </section>`;
}

/** The results bar: how many hotels match, the net-price switch and the sort. */
function resultsBarHTML(found, rows, res, capped, markup, net, run, params) {
  const hasRef = (res.hotels || []).some((h) => h.reference);
  const sorts = SORTS.filter((v) => v !== 'distance' || hasRef || run.sort === 'distance');
  const view = run.view || params.v || 'list';
  return `<div class="r-results-count"><h2>${esc(found)}</h2>${
      rows.length !== res.hotels.length ? `<span class="r-muted">${esc(t('search.ofLoaded', { n: fmtNumber(res.hotels.length) }))}</span>` : ''}${capped}
      ${res.destination && !params.bb ? `<span class="r-muted">${esc(res.destination)}</span>` : ''}</div>
      <div class="r-results-tools">
        <div class="r-viewtoggle" role="group" aria-label="${esc(t('map.view'))}">
          ${['list', 'map'].map((v) => `<button type="button" class="r-viewbtn${view === v ? ' is-active' : ''}" data-view="${v}" aria-pressed="${view === v}">${
            icon(v === 'map' ? 'map-pin' : 'list', 'r-i--sm')}<span>${esc(t('map.' + v))}</span></button>`).join('')}
        </div>
        ${markup ? `<label class="r-switch"><input type="checkbox" name="shownet"${net ? ' checked' : ''}><span>${esc(t('price.showNet'))}</span></label>` : ''}
        <label class="r-inline-select"><span>${esc(t('search.sort'))}</span>
          <select class="r-input" name="csort">${sorts.map((v) => `<option value="${v}"${v === run.sort ? ' selected' : ''}>${esc(sortLabel(v))}</option>`).join('')}</select></label>
      </div>`;
}

export async function render(ctx) {
  const params = parseParams(location.search);

  if (!hasTarget(params)) {
    ctx.main.innerHTML = searchStartHTML(params);
    fillChangeBanner(ctx, ctx.main, params.change);
    wireSearchForm(ctx.main.querySelector('[data-search-form]'), (p) => submitSearch(ctx, p));
    ctx.main.querySelector('.r-combo-input')?.focus();
    return;
  }

  // The results screen asks for a named hotel's neighbourhood; the hotel page does not.
  params.near = !!params.pid;
  const run = ensureRun(params, requestBody(params));
  setCanBook(ctx.can('book'));
  setCanOffer(ctx.can('search'));
  if (!run.filters) run.filters = initialFilters(params); else carried = null;
  if (!run.filters.hotels) run.filters.hotels = new Set();
  if (!run.sort) run.sort = params.sort;

  ctx.main.innerHTML = resultsPageHTML(params, run);

  const main = ctx.main;
  fillChangeBanner(ctx, main, params.change);
  const formSlot = main.querySelector('[data-form-slot]');
  const form = formSlot.querySelector('[data-search-form]');
  const editBtn = main.querySelector('[data-edit]');
  const list = main.querySelector('[data-list]');
  const rail = main.querySelector('#r-filters');
  wireSearchForm(form, (p) => submitSearch(ctx, p));

  // Once the agent has scrolled or touched anything, a running search stops
  // reordering the list (search-run.js).
  const touch = () => markTouched(run);
  const onScroll = () => { if (window.scrollY > 0) touch(); };
  for (const type of ['pointerdown', 'keydown', 'input', 'change']) main.addEventListener(type, touch, true);
  window.addEventListener('scroll', onScroll, { passive: true });
  ctx.onLeave(() => window.removeEventListener('scroll', onScroll));
  ctx.onLeave(hideProgressBar);

  // innerHTML only when the markup changed: a repaint per event must not
  // close an open <select> or drop the focus of a control inside the slot.
  const written = new WeakMap();
  const setHTML = (el, html) => {
    if (written.get(el) === html) return;
    written.set(el, html);
    el.innerHTML = html;
  };
  // The rows as the list shows them: sorted by the agent's choice once the
  // search is complete or while they have not looked; else in arrival order.
  const rowsNow = () => visible(run.result, f, run.sort, run.done || !run.touched);

  const toggleForm = (open) => {
    formSlot.hidden = !open;
    editBtn.setAttribute('aria-expanded', String(open));
    if (open) {
      // The form starts from what the rail shows now, so a re-run keeps it.
      form.querySelectorAll('input[name=board]').forEach((x) => { x.checked = f.b.has(x.value); });
      form.querySelectorAll('input[name=refund]').forEach((x) => { x.checked = f.rf.has(x.value); });
      if (form.elements.star_min) form.elements.star_min.value = String(f.st || 0);
      form.querySelector('.r-combo-input')?.focus();
    }
  };
  editBtn.addEventListener('click', () => toggleForm(formSlot.hidden));

  const toggleBtn = main.querySelector('[data-filters-toggle]');
  toggleBtn.addEventListener('click', () => {
    const open = !rail.classList.contains('is-open');
    rail.classList.toggle('is-open', open);
    toggleBtn.setAttribute('aria-expanded', String(open));
  });

  // ---- client-side filters: instant, no new request ----
  const f = run.filters;
  rail.addEventListener('change', (e) => {
    const el = e.target;
    if (el.name === 'fb') toggleIn(f.b, el.value, el.checked);
    else if (el.name === 'frf') toggleIn(f.rf, el.value, el.checked);
    else if (el.name === 'fst') f.st = Number(el.value) || 0;
    else if (el.name === 'fdist') f.dist = Number(el.value) || 0;
    else return;
    afterRailChange();
  });
  // Looser than the search that was sent: ask the server again, keeping the rest.
  function afterRailChange() {
    if (widensSearch(f, params)) {
      submitSearch(ctx, { ...params, b: [...f.b], rf: [...f.rf], st: f.st, sort: run.sort });
      return;
    }
    paint();
  }
  const addHotel = (pid) => {
    f.hotels.add(pid);
    f.q = '';
    rail.querySelector('[name=fq]').value = '';
    paint();
  };
  rail.addEventListener('input', (e) => {
    const el = e.target;
    if (el.name === 'fq') f.q = el.value.trim().toLowerCase();
    else if (el.name === 'fmax') f.max = Number(el.value) >= Number(el.max) ? null : Number(el.value);
    else return;
    paint();
  });
  // Enter adds the first suggested hotel to the selection.
  rail.addEventListener('keydown', (e) => {
    if (e.target.name !== 'fq' || e.key !== 'Enter') return;
    e.preventDefault();
    const first = suggestions(run, f)[0];
    if (first) addHotel(first.property_id);
  });
  rail.addEventListener('click', (e) => {
    const add = e.target.closest('[data-hotel-add]');
    if (add) { addHotel(add.dataset.hotelAdd); return; }
    const del = e.target.closest('[data-hotel-del]');
    if (del) { f.hotels.delete(del.dataset.hotelDel); paint(); return; }
    if (!e.target.closest('[data-clear]')) return;
    f.b.clear(); f.rf.clear(); f.st = 0; f.max = null; f.q = ''; f.hotels.clear(); f.dist = 0;
    rail.querySelectorAll('input[type=checkbox]').forEach((x) => { x.checked = false; });
    rail.querySelector('[name=fst]').value = '0';
    rail.querySelector('[name=fdist]').value = '0';
    rail.querySelector('[name=fq]').value = '';
    afterRailChange();
  });

  main.querySelector('[data-bar]').addEventListener('click', (e) => {
    const b = e.target.closest('[data-view]');
    if (b && b.dataset.view !== (run.view || params.v || 'list')) setView(b.dataset.view);
  });
  main.querySelector('[data-bar]').addEventListener('change', (e) => {
    if (e.target.name === 'csort') {
      run.sort = e.target.value;
      // Mid-search the new sort is applied once; later arrivals append to it.
      if (!run.done && run.result) setOrder(run, visible(run.result, f, run.sort, true).map((r) => r.h.property_id));
      paint();
    }
    if (e.target.name === 'shownet') { setShowNet(e.target.checked); paint(); }
  });

  list.addEventListener('click', (e) => {
    if (e.target.closest('[data-clear-filters]')) { rail.querySelector('[data-clear]').click(); return; }
    const add = e.target.closest('[data-offer-add]');
    if (add) { addToOffer(ctx, add, run.searchId); return; }
    const book = e.target.closest('[data-book]');
    if (book) {
      run.scrollY = window.scrollY;
      startQuote(ctx, book, run.searchId, params.change);
      return;
    }
    const btn = e.target.closest('[data-toggle]');
    if (btn) {
      const pid = btn.dataset.toggle;
      if (run.expanded.has(pid)) run.expanded.delete(pid); else run.expanded.add(pid);
      paintCard(btn.closest('.r-hotel'));
      return;
    }
    // Leaving for a hotel's details: remember where the agent was, so back
    // lands on the same card.
    if (e.target.closest('a[data-link]')) run.scrollY = window.scrollY;
  });
  // An image that fails to load becomes the placeholder (no onerror=: CSP).
  list.addEventListener('error', (e) => {
    if (e.target.tagName === 'IMG') e.target.replaceWith(placeholder());
  }, true);

  // The first paint starts at the top -- or, coming back from a hotel's
  // details to a run that is still in memory, where the agent left it.
  let first = true;

  // `live` is a repaint caused by the search itself, not by the agent: the
  // page stays where it is (the browser's scroll anchoring keeps the cards
  // in view while others change above).
  function paint(live = false) {
    const y = first ? (run.result && run.scrollY !== null ? run.scrollY : 0) : window.scrollY;
    if (first) { first = false; run.scrollY = null; }
    const focusKey = document.activeElement?.closest?.('[data-list]') ? document.activeElement.dataset.focus : '';
    paintStatus();
    paintRail();
    paintList();
    paintMap();
    if (!live) window.scrollTo(0, y);
    if (focusKey) {
      const el = list.querySelector(`[data-focus="${CSS.escape(focusKey)}"]`);
      if (el && el !== document.activeElement) el.focus({ preventScroll: true });
    }
  }

  function paintStatus() {
    const slot = main.querySelector('[data-status]');
    const res = run.result;
    // The progress of a running search is the bar on the window's top edge,
    // never a box in this slot: a box that disappears when the search ends
    // moves every result up under the agent's cursor.
    syncProgressBar(run, progressText(run));
    if (run.error) {
      setHTML(slot, errorHTML(run.error));
      if (run.error.field) { toggleForm(true); showFormError(form, run.error); }
      return;
    }
    if (!res) {
      const fail = run.failure ? errorHTML(run.failure) : '';
      setHTML(slot, fail);
      return;
    }
    if (!run.done) { setHTML(slot, ''); return; }
    const notes = [];
    if (res.partial) notes.push(`<p class="r-note">${icon('alert-circle', 'r-i--sm')}${esc(t('search.partial'))}</p>`);
    if (run.failure) notes.push(`<p class="r-note">${icon('alert-circle', 'r-i--sm')}${esc(t('search.lastUpdateFailed'))}</p>`);
    setHTML(slot, notes.join(''));
  }

  function paintRail() {
    const hotels = run.result?.hotels || [];
    const count = (pred) => hotels.filter((h) => allRates(h).some(pred)).length;
    BOARDS.forEach((b) => setCount(rail, `fb-${b}`, count((r) => r.board_type === b)));
    REFUNDS.forEach((v) => setCount(rail, `frf-${v}`, count((r) => r.refundability === v)));
    const range = rail.querySelector('[name=fmax]');
    const prices = hotels.map((h) => h.min_nightly).filter((x) => x > 0);
    const lo = prices.length ? Math.floor(Math.min(...prices)) : 0;
    const hi = prices.length ? Math.ceil(Math.max(...prices)) : 0;
    range.min = String(lo);
    range.max = String(hi);
    range.disabled = hi <= lo;
    range.value = String(f.max === null ? hi : Math.min(Math.max(f.max, lo), hi));
    const cur = run.result?.currency || '';
    rail.querySelector('[data-max-out]').textContent = f.max === null || hi <= lo
      ? t('filter.anyPrice') : t('filter.upTo', { price: fmtMoney(f.max, cur) });
    setHTML(rail.querySelector('[data-hotel-chips]'), [...f.hotels].map((pid) => {
      const h = hotels.find((x) => x.property_id === pid);
      return h ? `<li class="r-chip r-chip--tag"><span>${esc(h.name)}</span>
        <button type="button" class="r-chip-x" data-hotel-del="${esc(pid)}" aria-label="${esc(t('filter.removeHotel', { name: h.name }))}">${icon('x', 'r-i--sm')}</button></li>` : '';
    }).join(''));
    const sug = suggestions(run, f);
    setHTML(rail.querySelector('[data-hotel-suggest]'), sug.map((h) => `<li><button type="button" class="r-link" data-hotel-add="${esc(h.property_id)}">${icon('plus', 'r-i--sm')}<span>${esc(t('filter.addHotel', { name: h.name }))}</span></button></li>`).join(''));
    const active = f.b.size + f.rf.size + (f.st ? 1 : 0) + (f.max !== null ? 1 : 0) + (f.q ? 1 : 0) + f.hotels.size + (f.dist ? 1 : 0);
    const ref = hotels.find((h) => h.reference);
    const distField = rail.querySelector('[data-dist-field]');
    distField.hidden = !ref;
    if (ref) distField.querySelector('label').textContent = t('filter.distance');
    const badge = main.querySelector('[data-filter-count]');
    badge.hidden = !active;
    badge.textContent = String(active);
    rail.querySelector('[data-clear]').hidden = !active;
  }

  function paintList() {
    const res = run.result;
    const bar = main.querySelector('[data-bar]');
    if (!res) { setHTML(bar, ''); list.hidden = false; setHTML(list, run.done ? '' : skeletonHTML()); return; }
    const rows = rowsNow();
    const markup = Number(res.markup_percent) > 0;
    const net = showNet();
    const found = run.done
      ? t('search.found', { n: fmtNumber(rows.length) })
      : t('search.foundSoFar', { n: fmtNumber(rows.length) });
    const capped = res.total_hotels > res.hotels.length
      ? `<span class="r-muted">${esc(t('search.capped', { shown: fmtNumber(res.hotels.length), total: fmtNumber(res.total_hotels) }))}</span>` : '';
    setHTML(bar, resultsBarHTML(found, rows, res, capped, markup, net, run, params));
    list.hidden = viewNow() === 'map';
    if (!rows.length) {
      setHTML(list, `<li class="r-card r-empty">${icon('search', 'r-i--xl')}
        <h2>${esc(res.hotels.length ? t('search.noneFiltered') : (run.done ? t('search.none') : t('search.noneYet')))}</h2>
        <p>${esc(res.hotels.length ? t('search.noneFilteredHint') : (run.done ? t('search.noneHint') : t('search.updating')))}</p>
        ${res.hotels.length ? `<button type="button" class="r-btn r-btn--outline" data-clear-filters>${esc(t('filter.clear'))}</button>` : ''}</li>`);
      return;
    }
    const href = (h) => `/hotels/${encodeURIComponent(h.property_id)}?sid=${encodeURIComponent(run.searchId)}&${toQuery(params)}`;
    const pages = Math.max(1, Math.ceil(rows.length / PAGE_SIZE));
    // A new filter or order starts again at page 1; a later revision keeps the page.
    const sig = filterSignature(f, run.sort);
    if (sig !== run.pageSig) { run.pageSig = sig; run.page = 1; }
    run.page = Math.min(Math.max(1, run.page || 1), pages);
    const pageRows = rows.slice((run.page - 1) * PAGE_SIZE, run.page * PAGE_SIZE);
    syncList(pageRows.map((row) => ({
      pid: row.h.property_id,
      html: cardHTML(row, res, net, run.expanded.has(row.h.property_id), href(row.h), run.searchId, params.d),
    })));
    paintPages(pages);
  }

  /** Makes the list show these cards, touching only what differs: a card
      whose markup is unchanged stays (its images, its scroll and focus
      state), a changed one is replaced where it stands, the rest move. */
  const cardMarkup = new WeakMap();
  function syncList(items) {
    written.delete(list); // the list is no longer the markup setHTML last wrote
    const old = new Map();
    let foreign = false;
    for (const el of list.children) {
      if (el.dataset.pid) old.set(el.dataset.pid, el); else foreign = true;
    }
    if (foreign) { list.textContent = ''; old.clear(); }
    const tmp = document.createElement('ul');
    const stale = [];
    let cursor = list.firstElementChild;
    for (const it of items) {
      let el = old.get(it.pid);
      old.delete(it.pid);
      if (el && cardMarkup.get(el) !== it.html) { stale.push(el); el = null; }
      if (!el) {
        tmp.innerHTML = it.html;
        el = tmp.firstElementChild;
        cardMarkup.set(el, it.html);
      }
      if (el === cursor) cursor = cursor.nextElementSibling; else list.insertBefore(el, cursor);
    }
    for (const el of [...old.values(), ...stale]) el.remove();
  }

  const pagesEl = main.querySelector('[data-pages]');
  function paintPages(pages) {
    pagesEl.hidden = pages <= 1 || viewNow() === 'map';
    if (pagesEl.hidden) { setHTML(pagesEl, ''); return; }
    const cur = run.page;
    // 1 … 4 5 [6] 7 8 … 20
    const nums = [...new Set([1, cur - 2, cur - 1, cur, cur + 1, cur + 2, pages])].filter((n) => n >= 1 && n <= pages).sort((a, b) => a - b);
    const out = [];
    nums.forEach((n, i) => {
      if (i && n - nums[i - 1] > 1) out.push('<span class="r-pages-gap" aria-hidden="true">…</span>');
      out.push(`<button type="button" class="r-pages-n r-num${n === cur ? ' is-on' : ''}" data-page="${n}"${n === cur ? ' aria-current="page"' : ''}
        aria-label="${esc(t('search.pageN', { n }))}">${n}</button>`);
    });
    setHTML(pagesEl, `<button type="button" class="r-iconbtn" data-page="${cur - 1}"${cur <= 1 ? ' disabled' : ''} aria-label="${esc(t('search.pagePrev'))}">${icon('chevron-left')}</button>
      ${out.join('')}
      <button type="button" class="r-iconbtn" data-page="${cur + 1}"${cur >= pages ? ' disabled' : ''} aria-label="${esc(t('search.pageNext'))}">${icon('chevron-right')}</button>`);
  }
  pagesEl.addEventListener('click', (e) => {
    const b = e.target.closest('[data-page]');
    if (!b || b.disabled) return;
    run.page = Number(b.dataset.page);
    paint();
    main.querySelector('[data-bar]').scrollIntoView({ block: 'start', behavior: 'smooth' });
  });

  // ---- the map view ----
  const viewNow = () => run.view || params.v || 'list';
  const mapBox = main.querySelector('[data-map]');
  const areaBtn = main.querySelector('[data-area]');
  const mapNote = main.querySelector('[data-map-note]');
  let map = null;
  let pins = null;
  let programmatic = false;
  let mapToken = 0;

  function setView(v) {
    run.view = v;
    const q = new URLSearchParams(location.search);
    if (v === 'map') q.set('v', 'map'); else q.delete('v');
    history.replaceState(null, '', `${location.pathname}?${q}`);
    paint();
  }

  /** Runs a view change that is ours, not the agent's: it must not offer "Search this area". */
  function program(fn) { programmatic = true; try { fn(); } finally { programmatic = false; } }

  function offerArea() {
    if (programmatic || !map) return;
    const b = map.getBounds();
    const tooBig = b.getNorth() - b.getSouth() > MAX_BBOX_SPAN || b.getEast() - b.getWest() > MAX_BBOX_SPAN;
    areaBtn.hidden = false;
    areaBtn.disabled = tooBig;
    areaBtn.querySelector('span').textContent = t(tooBig ? 'map.zoomIn' : 'map.searchArea');
  }

  areaBtn.addEventListener('click', () => {
    if (!map) return;
    const b = map.getBounds();
    const r4 = (x) => Math.round(x * 1e4) / 1e4;
    const box = [Math.max(-90, r4(b.getSouth())), Math.max(-180, r4(b.getWest())), Math.min(90, r4(b.getNorth())), Math.min(180, r4(b.getEast()))];
    submitSearch(ctx, { ...params, bb: box, v: 'map' });
  });

  function pinHTML(row, cur) {
    return `<span class="r-pin-price r-num">${esc(fmtMoney(row.min.nightly, cur))}</span>`;
  }

  function popupHTML(row, res, href) {
    const h = row.h;
    const cur = res.currency;
    return `<div class="r-popup"><strong class="r-popup-name">${esc(h.name)}</strong>${starsHTML(h.star_rating)}
      ${h.distance_m != null && !h.reference ? `<span class="r-muted">${esc(distanceText(h.distance_m))}</span>` : ''}
      ${h.reference ? `<span class="r-badge-soft">${esc(t('search.referenceHotel'))}</span>` : ''}
      <span class="r-price">${esc(fmtMoney(row.min.nightly, cur))}<small> ${esc(t('price.perNight'))}</small></span>
      <a class="r-link" href="${esc(href)}">${esc(t('map.openHotel'))}</a></div>`;
  }

  async function paintMap() {
    const show = viewNow() === 'map' && !!run.result;
    mapBox.hidden = !show;
    if (!show) return;
    const my = ++mapToken;
    let L;
    try { L = await ensureLeaflet(); } catch {
      mapNote.hidden = false; mapNote.textContent = t('map.loadFailed');
      return;
    }
    if (my !== mapToken || !ctx.alive() || viewNow() !== 'map') return;
    const res = run.result;
    // A live repaint with the same pins and prices must not close a popup.
    const mapSig = JSON.stringify([rowsNow().map((r) => [r.h.property_id, r.min.nightly]), showNet()]);
    if (map && mapSig === run.mapSig) { map.invalidateSize(); return; }
    run.mapSig = mapSig;
    if (!map) {
      map = L.map(main.querySelector('[data-map-canvas]'), { scrollWheelZoom: true });
      L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
        maxZoom: 19,
        attribution: '&copy; <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">OpenStreetMap</a>',
      }).addTo(map);
      pins = L.layerGroup().addTo(map);
      map.on('moveend', () => { if (!programmatic) run.mapView = { c: map.getCenter(), z: map.getZoom() }; offerArea(); });
      // A link inside a popup: Leaflet stops clicks at the popup, so route it here.
      map.on('popupopen', (e) => {
        const a = e.popup.getElement()?.querySelector('a.r-link');
        a?.addEventListener('click', (ev) => {
          ev.preventDefault();
          run.scrollY = window.scrollY;
          ctx.navigate(a.getAttribute('href'));
        });
      });
    }
    map.invalidateSize();
    pins.clearLayers();
    const rows = rowsNow();
    const net = showNet();
    const href = (h) => `/hotels/${encodeURIComponent(h.property_id)}?sid=${encodeURIComponent(run.searchId)}&${toQuery(params)}`;
    const points = [];
    let unplaced = 0;
    for (const row of rows) {
      const { latitude: lat, longitude: lng } = row.h;
      if (lat == null || lng == null) { unplaced++; continue; }
      const icon_ = L.divIcon({
        className: `r-pin${row.h.reference ? ' is-ref' : ''}`, html: pinHTML(row, res.currency, net), iconSize: null,
      });
      L.marker([lat, lng], { icon: icon_, zIndexOffset: row.h.reference ? 1000 : 0, keyboard: true, title: row.h.name })
        .bindPopup(popupHTML(row, res, href(row.h)), { closeButton: true }).addTo(pins);
      points.push([lat, lng]);
    }
    mapNote.hidden = !unplaced;
    mapNote.textContent = unplaced ? t('map.noPosition', { n: fmtNumber(unplaced) }) : '';
    if (!run.mapFitted) {
      program(() => {
        if (params.bb) map.fitBounds([[params.bb[0], params.bb[1]], [params.bb[2], params.bb[3]]], { animate: false });
        else if (run.mapView) map.setView(run.mapView.c, run.mapView.z, { animate: false });
        else if (points.length) map.fitBounds(points, { padding: [32, 32], maxZoom: 16, animate: false });
        else map.setView([25.2, 55.27], 3, { animate: false });
      });
      // Refit only while there is nothing to fit to (the first revision may be empty); a later one must not move the agent's view.
      run.mapFitted = params.bb || run.mapView || points.length > 0;
    }
  }

  // A multi-room pick: remember it and repaint the hotel's card.
  list.addEventListener('change', (e) => {
    // A bed option: remembered, applied when the row's offer is used (no repaint).
    const bed = e.target.closest('input[data-bed-pick]');
    if (bed) { chooseBed(run.searchId, bed); return; }
    const radio = e.target.closest('input[data-pick]');
    if (!radio) return;
    const card = radio.closest('.r-hotel');
    const hotel = (run.result?.hotels || []).find((h) => h.property_id === card.dataset.pid);
    if (!hotel) return;
    pickRate(run.searchId, hotel, run.result.occupancies.length, Number(radio.dataset.pick), radio.value);
    paintCard(card, `input[data-pick="${radio.dataset.pick}"][value="${CSS.escape(radio.value)}"]`);
  });

  function paintCard(card, focusSel = '') {
    const res = run.result;
    const pid = card.dataset.pid;
    const row = rowsNow().find((x) => x.h.property_id === pid);
    if (!row) return;
    const tmp = document.createElement('ul');
    const html = cardHTML(row, res, showNet(), run.expanded.has(pid), card.querySelector('a[data-link]').getAttribute('href'), run.searchId, params.d);
    tmp.innerHTML = html;
    const fresh = tmp.firstElementChild;
    cardMarkup.set(fresh, html);
    card.replaceWith(fresh);
    (focusSel && fresh.querySelector(focusSel) || fresh.querySelector('[data-toggle]')).focus();
  }

  // Repaints caused by the search are coalesced (a burst of revisions is one
  // paint); the last one, the finished search, paints at once.
  let timer = 0;
  const LIVE_PAINT_MS = 150;
  paint();
  subscribe(run, () => {
    if (!ctx.alive()) { clearTimeout(timer); return false; }
    if (run.done) { clearTimeout(timer); timer = 0; paint(true); return true; }
    if (!timer) {
      timer = setTimeout(() => {
        timer = 0;
        if (ctx.alive()) paint(true);
      }, LIVE_PAINT_MS);
    }
    return true;
  });
  return t('search.title');
}

/** Hotels the typed text matches that are not in the selection yet (at most 6). */
function suggestions(run, f) {
  if (!f.q) return [];
  return (run.result?.hotels || [])
    .filter((h) => !f.hotels.has(h.property_id) && String(h.name || '').toLowerCase().includes(f.q)).slice(0, 6);
}

const PAGE_SIZE = 20;

/** What decides which hotels show, and in what order: a change starts at page 1. */
function filterSignature(f, sort) {
  return JSON.stringify([[...f.b].sort(), [...f.rf].sort(), f.st, f.max, f.q, [...f.hotels].sort(), f.dist, sort]);
}

function toggleIn(set, v, on) { if (on) set.add(v); else set.delete(v); }

function setCount(root, id, n) {
  const el = root.querySelector(`[data-count="${id}"]`);
  if (el) el.textContent = String(n);
  const input = root.querySelector(`input[data-for="${id}"]`);
  if (input) input.closest('.r-chip').classList.toggle('is-empty', n === 0 && !input.checked);
}

const allRates = (h) => (h.rooms || []).flatMap((r) => r.rates || []);

function rateFilter(f) {
  return (r) => (!f.b.size || f.b.has(r.board_type)) && (!f.rf.size || f.rf.has(r.refundability));
}

/** The hotels the client-side filters let through, each with the cheapest
    rate among the rates they let through, in the chosen order -- or, with
    `sorted` false (a search still running that the agent has looked at), in
    the order the hotels arrived. */
function visible(res, f, sort, sorted = true) {
  const ok = rateFilter(f);
  const rooms = Math.max(1, (res.occupancies || []).length);
  const out = [];
  for (const h of res.hotels || []) {
    if (f.st && (Number(h.star_rating) || 0) < f.st) continue;
    // The distance limit never hides the hotel the agent searched for.
    if (f.dist && !h.reference && (h.distance_m == null || h.distance_m > f.dist)) continue;
    // Typing narrows the list; hotels added to the selection stay in it.
    if ((f.q || f.hotels.size) && !f.hotels.has(h.property_id)
      && !(f.q && String(h.name || '').toLowerCase().includes(f.q))) continue;
    const rates = allRates(h).filter(ok);
    if (!rates.length) continue;
    // The hotel's price for the whole party among the rates the filters
    // let through: one rate per room, or one for all of them.
    const min = partyCheapest(rates, rooms);
    if (!min) continue;
    if (f.max !== null && min.nightly > f.max) continue;
    out.push({ h, min, rates, ok });
  }
  const by = {
    price: (a, b) => a.min.nightly - b.min.nightly,
    price_desc: (a, b) => b.min.nightly - a.min.nightly,
    stars: (a, b) => (b.h.star_rating || 0) - (a.h.star_rating || 0) || a.min.nightly - b.min.nightly,
    name: (a, b) => String(a.h.name).localeCompare(String(b.h.name)),
    // The searched hotel first, then by distance (hotels without one last).
    distance: (a, b) => (b.h.reference ? 1 : 0) - (a.h.reference ? 1 : 0)
      || (a.h.distance_m ?? Infinity) - (b.h.distance_m ?? Infinity) || a.min.nightly - b.min.nightly,
  }[sort] || ((a, b) => a.min.nightly - b.min.nightly);
  return sorted ? out.sort(by) : out;
}

function placeholder() {
  const d = document.createElement('div');
  d.className = 'r-hotel-noimg';
  d.innerHTML = icon('image', 'r-i--xl');
  return d;
}

/** A hotel card's refundability tag (Expedia certification AP2): free
    cancellation when any rate is refundable, else partially refundable
    (amber, its own icon) when any rate is, else non-refundable (red). */
function refundTagHTML(rates, freeCancel) {
  if (freeCancel) return `<span class="r-tag r-tag--good" data-refund-tag="refundable">${icon('free-cancellation', 'r-i--sm')}${esc(t('rate.freeCancellation'))}</span>`;
  if (!rates.length) return '';
  if (rates.some((r) => r.refundability === 'partially_refundable')) {
    return `<span class="r-tag r-tag--warn" data-refund-tag="partially_refundable">${icon('partially-refundable', 'r-i--sm')}${esc(refundLabel('partially_refundable'))}</span>`;
  }
  return `<span class="r-tag r-tag--bad" data-refund-tag="non_refundable">${icon('non-refundable', 'r-i--sm')}${esc(refundLabel('non_refundable'))}</span>`;
}

function cardHTML(row, res, net, open, href, searchId, refLabel = '') {
  const { h, min, rates, ok } = row;
  const cur = res.currency;
  const pid = h.property_id;
  const nights = res.nights || 1;
  const boards = [...new Set(rates.map((r) => r.board_type))].sort((a, b) => BOARDS.indexOf(a) - BOARDS.indexOf(b));
  const freeCancel = rates.some((r) => r.refundability === 'refundable');
  const place = [h.address, h.city].filter(Boolean).join(', ');
  const markup = Number(res.markup_percent) > 0;
  const roomCount = (h.rooms || []).filter((rm) => (rm.rates || []).some(ok)).length;
  return `<li class="r-hotel${open ? ' is-open' : ''}" data-pid="${esc(pid)}">
    <a class="r-hotel-media" href="${esc(href)}" data-link tabindex="-1" aria-hidden="true">${h.image_url
      ? `<img src="${esc(h.image_url)}" alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer">`
      : `<div class="r-hotel-noimg">${icon('image', 'r-i--xl')}</div>`}</a>
    <div class="r-hotel-body">
      <div class="r-hotel-titles">
        <h3 class="r-hotel-name"><a href="${esc(href)}" data-link data-focus="d-${esc(pid)}">${esc(h.name)}</a></h3>
        ${starsHTML(h.star_rating)}
      </div>
      ${place ? `<p class="r-hotel-place">${icon('map-pin', 'r-i--sm')}<span>${esc(place)}</span></p>` : ''}
      ${distanceHTML(h, res, refLabel)}
      <div class="r-badges">${refundTagHTML(rates, freeCancel)}${
        boards.map((b) => `<span class="r-tag">${icon(boardIconOf(b), 'r-i--sm')}${esc(boardLabel(b))}</span>`).join('')}</div>
    </div>
    <div class="r-hotel-price r-num">
      <span class="r-muted r-from">${esc(t('price.totalNights', { nights: nightsText(nights) }))}</span>
      <span class="r-price r-price--lg">${esc(fmtMoney(min.total, cur))}</span>
      <span class="r-muted">${esc(t('price.nightlyFrom', { price: fmtMoney(min.nightly, cur) }))}</span>
      ${markup && net ? `<span class="r-net">${esc(t('price.yourTotal', { price: fmtMoney(min.net_total, cur) }))}</span>` : ''}
      <div class="r-hotel-actions">
        <button type="button" class="r-btn r-btn--primary" data-toggle="${esc(pid)}" data-focus="t-${esc(pid)}"
          aria-expanded="${open}" aria-controls="rooms-${esc(pid)}"><span>${
          esc(open ? t('search.hideRooms') : t('search.seeRooms', { n: roomCount }))}</span>${icon(open ? 'chevron-up' : 'chevron-down', 'r-i--sm')}</button>
        ${offerAddButtonHTML(cheapestOfferIds(rates, (res.occupancies || []).length || 1), { label: t('offer.addCheapest'), cls: 'r-btn--ghost' })}
      </div>
    </div>
    <div class="r-hotel-rooms" id="rooms-${esc(pid)}"${open ? '' : ' hidden'}>${open ? roomsHTML(h, res, net, ok, searchId) : ''}</div>
  </li>`;
}

function boardIconOf(code) {
  return { RO: 'room-only', BB: 'breakfast', HB: 'half-board', FB: 'full-board', AI: 'all-inclusive' }[code] || 'bed';
}

/** The reference hotel's badge, or a neighbour's distance to it. Distances
    exist only around a named hotel; when that hotel has no rate it is not in
    the results, so it is named by the label it was searched for (`refLabel`),
    else "the hotel you searched for" -- never an empty "from". */
function distanceHTML(h, res, refLabel = '') {
  if (h.reference) return `<p class="r-hotel-distance"><span class="r-pill r-pill--info">${esc(t('search.referenceHotel'))}</span></p>`;
  if (h.distance_m == null) return '';
  const ref = (res.hotels || []).find((x) => x.reference);
  const name = String((ref && ref.name) || refLabel || '').trim();
  const distance = distanceText(h.distance_m);
  const text = name ? t('search.distanceFrom', { distance, name }) : t('search.distanceFromSearched', { distance });
  return `<p class="r-hotel-distance">${icon('map-pin', 'r-i--sm')}<span>${esc(text)}</span></p>`;
}

/** The running search's text. It shows no count: the progress figures count
    supplier calls, not suppliers, and only the bar's ratio uses them. */
function progressText(run) {
  const p = run.progress;
  return p && p.total > 0 ? t('search.progress') : t('search.progressStart');
}

function skeletonHTML() {
  return Array.from({ length: 4 }, () => '<li class="r-hotel r-skeleton" aria-hidden="true"><div class="r-hotel-media"></div><div class="r-hotel-body"><span></span><span></span><span></span></div><div class="r-hotel-price"><span></span><span></span></div></li>').join('');
}

function filtersHTML(run) {
  const f = run.filters;
  const chip = (name, v, label, set) => `<label class="r-chip">
    <input type="checkbox" name="${name}" value="${esc(v)}" data-for="${name}-${esc(v)}"${set.has(v) ? ' checked' : ''}>
    <span>${esc(label)}</span><span class="r-chip-count r-num" data-count="${name}-${esc(v)}"></span></label>`;
  const stars = [0, 1, 2, 3, 4, 5].map((v) =>
    `<option value="${v}"${v === f.st ? ' selected' : ''}>${esc(v ? t('search.starsMin', { n: v }) : t('search.starsAny'))}</option>`).join('');
  return `<aside class="r-filters" id="r-filters" aria-label="${esc(t('filter.title'))}">
    <div class="r-filters-head"><h2 class="r-filters-title">${icon('sliders', 'r-i--sm')}<span>${esc(t('filter.title'))}</span></h2>
      <button type="button" class="r-link" data-clear hidden>${esc(t('filter.clear'))}</button></div>
    <div class="r-field"><label for="f-q">${esc(t('filter.name'))}</label>
      <input class="r-input" id="f-q" name="fq" type="search" value="${esc(f.q)}" autocomplete="off" aria-describedby="f-q-hint">
      <p class="r-hint" id="f-q-hint">${esc(t('filter.nameHint'))}</p>
      <ul class="r-hotel-sugg" data-hotel-suggest aria-live="polite"></ul>
      <ul class="r-chipset r-chipset--stack" data-hotel-chips aria-label="${esc(t('filter.selectedHotels'))}"></ul></div>
    <div class="r-field"><label for="f-max">${esc(t('filter.maxPrice'))}</label>
      <input id="f-max" name="fmax" type="range" class="r-range" min="0" max="0" step="1">
      <output class="r-hint r-num" for="f-max" data-max-out></output></div>
    <div class="r-field"><label for="f-st">${esc(t('search.minStars'))}</label>
      <select class="r-input" id="f-st" name="fst">${stars}</select></div>
    <div class="r-field" data-dist-field hidden><label for="f-dist">${esc(t('filter.distance'))}</label>
      <select class="r-input" id="f-dist" name="fdist"><option value="0"${f.dist ? '' : ' selected'}>${esc(t('filter.distanceAny'))}</option>${
        DISTANCES.map((m) => `<option value="${m}"${f.dist === m ? ' selected' : ''}>${esc(t('filter.distanceUpTo', { distance: distanceText(m) }))}</option>`).join('')}</select></div>
    <fieldset class="r-chipset"><legend>${esc(t('search.board'))}</legend>
      ${BOARDS.map((b) => chip('fb', b, boardLabel(b), f.b)).join('')}</fieldset>
    <fieldset class="r-chipset"><legend>${esc(t('search.refundability'))}</legend>
      ${REFUNDS.map((v) => chip('frf', v, refundLabel(v), f.rf)).join('')}</fieldset>
  </aside>`;
}
