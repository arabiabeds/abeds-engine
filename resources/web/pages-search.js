/* ============================================================================
   pages-search.js — the results screen (/search)
   ----------------------------------------------------------------------------
   Results are driven entirely by the API: every filter and sort change rewrites
   the URL, re-issues POST /api/v1/search with limit 250, and repaints from the
   response. Filter options are built from the response `facets` (which the
   contract defines as the *unfiltered* candidate set) so a filter can never
   dead-end.
   ========================================================================== */

import {
  $, $$, api, esc, icon, node, debounce, fmtNumber, fmtMoney, moneyParts,
  fmtDateRange, nightsBetween, plural, humanize, pageHead, skeletonRows,
  emptyState, errorState, alertStrip, stars, amenityStrip, tagChips, iconOf,
  announce, openOverlay, RESULT_BATCH, SORTS, supplierPriceNote,
} from './core.js';
import { navigate, replaceQuery, pushQuery } from './router.js';
import { setActAs, rememberSubject, actAsBannerHTML, subjectPriceNote } from './act-as.js';
import {
  stateFromQuery, queryFromState, searchPayload, hasDestination,
  validateDates, searchFormMarkup, mountSearchForm, sortSelect, countryName, partySummary, partyParam,
} from './searchform.js';

/* ==========================================================================
   Results screen
   ========================================================================== */

/** The results page frame: summary, chips, filter rail, result column, mobile filter button. */
function searchShellHTML() {
  return `
    <div class="ab-stack-4">
      <div id="sum"></div>
      <div id="asbar"></div>
      <div id="chips"></div>
      <div class="ab-results">
        <aside class="ab-results-rail" id="rail" aria-label="Filters"></aside>
        <div id="col"></div>
      </div>
      <div class="ab-fabbar">
        <button type="button" class="ab-btn ab-btn--brand" data-open-filters>
          ${icon('filter')}<span>Filters</span><span data-filter-count></span>
        </button>
      </div>
    </div>`;
}

/** RFC3339 -> "14:32" in the operator's local time ("" when unparsable). */
function fmtClock(value) {
  const d = new Date(value);
  if (isNaN(d)) return '';
  const p = (n) => String(n).padStart(2, '0');
  return `${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** The results summary bar: destination, stay facts, counts and the truncation note. */
function searchSummaryHTML(label, state, nights, counts, response, truncated, cs) {
  return `<div class="ab-summary">
      <div class="ab-summary-top">
        <div style="min-width:0">
          <p class="ab-eyebrow">Results</p>
          <p class="ab-summary-dest">${esc(label)}</p>
          <p class="ab-summary-facts">
            <span>${esc(fmtDateRange(state.checkin, state.checkout))}</span><span class="ab-dot"></span>
            <span>${esc(plural(nights, 'night'))}</span><span class="ab-dot"></span>
            <span>${esc(partySummary(state.party))}</span><span class="ab-dot"></span>
            <span>${esc(state.cur)}</span><span class="ab-dot"></span>
            ${state.nat ? `<span>Guest nationality ${esc(countryName(state.nat))}</span><span class="ab-dot"></span>` : ''}
            <span>${counts}</span>
            ${response && response.execution_time_ms ? `<span class="ab-dot"></span><span>${fmtNumber(response.execution_time_ms)} ms</span>` : ''}
            ${
              response && response.search_run && response.search_run.priced_at && fmtClock(response.search_run.priced_at)
                ? `<span class="ab-dot"></span><span data-testid="prices-checked">Prices checked ${esc(fmtClock(response.search_run.priced_at))}</span>
                   <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-refresh-prices>${icon('rotate-ccw', 'ab-i--sm')}<span>Refresh prices</span></button>`
                : ''
            }
          </p>
          ${
            truncated
              ? `<p class="ab-caption" style="margin-top:var(--space-1)">${icon('info', 'ab-i--sm')}
                  Only the first ${fmtNumber(cs.cap || cs.examined || 0)} candidates were priced. Pick a
                  narrower destination or add a filter to reach the rest.</p>`
              : ''
          }
        </div>
        <div class="ab-summary-tools" style="display:flex; align-items:center; gap:var(--space-3); flex-wrap:wrap">
          <div class="ab-seg" role="tablist" aria-label="Pricing views">
            <button type="button" role="tab" class="${!state.best ? 'is-active' : ''}" aria-selected="${!state.best}" data-view="all">
              <span>All prices</span>
            </button>
            <button type="button" role="tab" class="${state.best ? 'is-active' : ''}" aria-selected="${state.best}" data-view="best">
              <span>Best price</span>
            </button>
          </div>
          ${sortSelect(state.sort, Boolean(state.lat && state.lng))}
          <button type="button" class="ab-btn ab-btn--outline" data-edit-search>
            ${icon('pencil')}<span>Edit search</span>
          </button>
        </div>
    </div>`;
}

/** One facet group of the filter panel: a checkbox per value, the first eight shown. */
function facetGroupHTML(state, title, ico, key, values, stateKey, labelOf = (v) => v) {
  if (!values || !values.length) return '';
  const selected = state[stateKey] || [];
  const visible = 8;
  const rows = values
    .map((f, i) => {
      const value = f.value !== undefined ? f.value : f;
      const count = f.count;
      const checked = selected.some((v) => v.toLowerCase() === String(value).toLowerCase());
      return `<label class="ab-check${i >= visible ? ' ab-fhidden' : ''}"${i >= visible ? ' hidden' : ''}>
          <input type="checkbox" data-facet="${esc(stateKey)}" value="${esc(value)}"${checked ? ' checked' : ''}>
          <span class="ab-check-label">${icon(iconOf(value))}<span class="ab-truncate">${esc(labelOf(value))}</span>
            ${count !== undefined ? `<span class="ab-check-count">${fmtNumber(count)}</span>` : ''}
          </span>
        </label>`;
    })
    .join('');
  return `<div class="ab-fgroup" data-group="${esc(stateKey)}">
      <div class="ab-fgroup-head"><span class="ab-eyebrow">${icon(ico, 'ab-i--sm')}${esc(title)}</span></div>
      <div class="ab-flist">${rows}</div>
      ${values.length > visible ? `<button type="button" class="ab-fmore" data-more>${icon('plus', 'ab-i--sm')}<span>Show all ${fmtNumber(values.length)}</span></button>` : ''}
    </div>`;
}

/** The filter panel, built over the facets of the unfiltered pool. */
function filtersHTML(f, price, state, starSteps) {
  return `<div class="ab-filters">
      <div class="ab-filters-head">
        <h2>Filters</h2>
        <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-reset>${icon('rotate-ccw', 'ab-i--sm')}<span>Reset</span></button>
      </div>
      <div class="ab-filters-body">
        <div class="ab-fgroup">
          <div class="ab-fgroup-head"><span class="ab-eyebrow">${icon('dollar-sign', 'ab-i--sm')}Price per night</span></div>
          <div class="ab-frange">
            <label class="ab-visually-hidden" for="f-pmin">Minimum price per night</label>
            <input class="ab-input ab-num" id="f-pmin" type="number" inputmode="numeric" min="0" step="1"
              placeholder="${price.min !== undefined ? Math.floor(price.min) : 'min'}" value="${esc(state.pmin)}" data-price="min">
            <span class="ab-frange-sep">to</span>
            <label class="ab-visually-hidden" for="f-pmax">Maximum price per night</label>
            <input class="ab-input ab-num" id="f-pmax" type="number" inputmode="numeric" min="0" step="1"
              placeholder="${price.max !== undefined ? Math.ceil(price.max) : 'max'}" value="${esc(state.pmax)}" data-price="max">
          </div>
          <p class="ab-hint">${
            price.min !== undefined
              ? `Available range ${esc(fmtMoney(price.min, state.cur))} – ${esc(fmtMoney(price.max, state.cur))} per night.`
              : 'Amounts are per night in the search currency.'
          }</p>
        </div>

        ${
          starSteps.length
            ? `<div class="ab-fgroup">
                <div class="ab-fgroup-head"><span class="ab-eyebrow">${icon('star', 'ab-i--sm')}Star rating</span></div>
                <div class="ab-starchips">
                  <button type="button" class="ab-starchip" data-star="" aria-pressed="${state.star ? 'false' : 'true'}">Any</button>
                  ${starSteps
                    .map(
                      (v) =>
                        `<button type="button" class="ab-starchip" data-star="${v}" aria-pressed="${
                          String(state.star) === String(v) ? 'true' : 'false'
                        }">${icon('star', 'ab-i--sm')}${v >= 5 ? '5' : `${v}+`}</button>`
                    )
                    .join('')}
                </div>
              </div>`
            : ''
        }

        <div class="ab-fgroup">
          <div class="ab-fgroup-head"><span class="ab-eyebrow">${icon('check-circle', 'ab-i--sm')}Rate rules</span></div>
          <label class="ab-switch">
            <span class="ab-check-label">${icon('free-cancellation')}<span>Refundable rates only</span></span>
            <input type="checkbox" data-flag="ref"${state.ref ? ' checked' : ''}><span class="ab-switch-track"></span>
          </label>
          <label class="ab-switch">
            <span class="ab-check-label">${icon('breakfast')}<span>Breakfast included</span></span>
            <input type="checkbox" data-flag="bkf"${state.bkf ? ' checked' : ''}><span class="ab-switch-track"></span>
          </label>
        </div>

        ${facetGroupHTML(state, 'Supplier', 'globe', 'suppliers', f.suppliers, 'sup', humanize)}
        ${facetGroupHTML(state, 'Property type', 'building', 'categories', f.categories, 'cat')}
        ${facetGroupHTML(state, 'Amenities', 'sparkles', 'amenities', f.amenities, 'am')}
        ${facetGroupHTML(state, 'Themes', 'flag', 'themes', f.themes, 'th')}
        ${facetGroupHTML(state, 'Property tags', 'tag', 'tags', f.tags, 'tg')}
        ${facetGroupHTML(state, 'Room features', 'bed', 'room_tags', f.room_tags, 'rt')}

        <div class="ab-fgroup">
          <div class="ab-fgroup-head"><span class="ab-eyebrow">${icon('search', 'ab-i--sm')}Property name</span></div>
          <div class="ab-inputwrap">
            ${icon('search')}
            <label class="ab-visually-hidden" for="f-name">Property name contains</label>
            <input class="ab-input" id="f-name" type="search" placeholder="contains…" value="${esc(state.name)}" data-name>
          </div>
        </div>
      </div>
    </div>`;
}

/** A batch of result rows, the show-more control and the paging footer. */
function resultsHTML(batch, state, shown, props, offset, total) {
  return `<div class="ab-stack-4">
      <div class="ab-rows">${batch.map((p) => resultRow(p, state)).join('')}</div>
      ${
        shown < props.length
          ? `<div class="ab-pager">
              <button type="button" class="ab-btn ab-btn--outline" data-show-more>
                ${icon('chevron-down')}<span>Show ${fmtNumber(Math.min(RESULT_BATCH, props.length - shown))} more</span>
              </button>
              <span class="ab-pager-info">${fmtNumber(shown)} of ${fmtNumber(props.length)} loaded</span>
            </div>`
          : ''
      }
      ${
        offset + props.length < total
          ? `<div class="ab-pager">
              <span class="ab-pager-info">Showing ${fmtNumber(offset + 1)}–${fmtNumber(offset + props.length)} of ${fmtNumber(total)}</span>
              <button type="button" class="ab-btn ab-btn--outline" data-next-page>${icon('arrow-right')}<span>Next ${fmtNumber(
              Math.min(250, total - offset - props.length)
            )}</span></button>
            </div>`
          : offset > 0
          ? `<div class="ab-pager">
              <button type="button" class="ab-btn ab-btn--outline" data-prev-page>${icon('arrow-left')}<span>Previous page</span></button>
              <span class="ab-pager-info">Showing ${fmtNumber(offset + 1)}–${fmtNumber(offset + props.length)} of ${fmtNumber(total)}</span>
            </div>`
          : ''
      }
    </div>`;
}

export async function pageSearch(ctx) {
  let state = stateFromQuery(ctx.query);

  if (!hasDestination(state)) {
    ctx.view.innerHTML = `<div class="ab-stack-6">
      ${pageHead('Start a search')}
      ${alertStrip('A search needs a destination, a property id, or coordinates with a radius.', 'warning', 'Nothing to search yet')}
      <div id="empty-form" class="ab-searchcard"></div>
    </div>`;
    const host = $('#empty-form', ctx.view);
    host.innerHTML = searchFormMarkup(state, {});
    mountSearchForm(host, state, { onSubmit: (next) => navigate(`/search${queryFromState(next)}`) });
    return;
  }

  ctx.view.innerHTML = searchShellHTML();

  const sumEl = $('#sum', ctx.view);
  const chipsEl = $('#chips', ctx.view);
  const asEl = $('#asbar', ctx.view);
  const railEl = $('#rail', ctx.view);
  const colEl = $('#col', ctx.view);

  /* Facets are cached against the "base" query (destination + dates + occupancy
     + currency). While only filters change, the option list and its counts stay
     put, which keeps the checkbox DOM — and therefore focus and scroll — stable. */
  let facets = null;
  let facetKey = '';
  let filtersEl = null;
  let response = null;
  let inFlight = null;
  let shown = RESULT_BATCH;

  const baseKey = (s) =>
    [s.dest, s.region, (s.pids || []).join('|'), s.lat, s.lng, s.radius, s.checkin, s.checkout, partyParam(s.party), s.cur, s.as].join('~');

  function syncUrl({ push = true } = {}) {
    const q = queryFromState(state);
    if (push) pushQuery(q);
    else replaceQuery(q);
  }

  /**
   * Apply a state patch, sync the URL, re-query.
   * Discrete changes (a facet, a chip, a sort, a switch) push a history entry so
   * back/forward steps through filter states; continuous typing (price, name)
   * replaces the entry instead of spamming history.
   */
  function update(patch, { resetOffset = true, push = true } = {}) {
    state = { ...state, ...patch };
    if (resetOffset) state.offset = 0;
    syncUrl({ push });
    load({ reuse: true });
  }

  /* Where the current prices came from: the server's held search run. A filter,
     sort or paging change sends its id back so the server re-filters the same
     priced answer; a "fresh" load (first load, Edit search, retry, Refresh
     prices) clears it and prices again. */
  let runId = '';
  let runExpiresAt = 0;

  async function load({ reuse = false } = {}) {
    const v = validateDates(state);
    if (!v.ok) {
      colEl.innerHTML = alertStrip(v.message, 'warning', 'Date rule');
      renderSummary();
      return;
    }
    shown = RESULT_BATCH;
    colEl.innerHTML = `<div class="ab-stack-4">${skeletonRows(4)}</div>`;
    renderSummary({ loading: true });

    if (inFlight) inFlight.abort();
    inFlight = new AbortController();
    const mine = inFlight;
    try {
      const payload = searchPayload(state);
      const canReuse = reuse && runId && Date.now() < runExpiresAt;
      if (!canReuse) runId = '';
      const res = canReuse
        ? await api.searchFromRun(payload, runId, mine.signal, state.as)
        : await api.search(payload, mine.signal, state.as);
      if (ctx.isStale() || mine !== inFlight) return;
      response = res;
      setActAs(state.as, res && res.act_as);
      rememberSubject(res && res.act_as);
      renderAsBar();
      const run = res && res.search_run;
      runId = run && run.id ? run.id : '';
      const exp = run && run.expires_at ? Date.parse(run.expires_at) : NaN;
      runExpiresAt = isNaN(exp) ? 0 : exp;
      const key = baseKey(state);
      if (res.facets && (key !== facetKey || !facets)) {
        facets = res.facets;
        facetKey = key;
        filtersEl = null; // facets changed: rebuild the panel
      }
      renderSummary();
      renderFilters();
      renderChips();
      renderResults();
      announce(
        `${fmtNumber(res.returned || 0)} of ${fmtNumber(res.total_matched || 0)} properties shown, sorted by ${
          (SORTS.find(([sv]) => sv === state.sort) || [])[1] || state.sort
        }`
      );
    } catch (err) {
      if (err && err.name === 'AbortError') return;
      if (ctx.isStale()) return;
      response = null;
      runId = '';
      setActAs(state.as, null);
      renderAsBar();
      renderSummary();
      colEl.innerHTML = errorState(err, { retryLabel: 'Run the search again' });
      $('[data-retry]', colEl).addEventListener('click', () => load());
    }
  }

  /* --- the "search as" banner: who the prices are for, and its Clear ----- */
  function renderAsBar() {
    if (!state.as) {
      asEl.innerHTML = '';
      return;
    }
    asEl.innerHTML = actAsBannerHTML(response && response.act_as, state.as);
    const clear = $('[data-as-clear]', asEl);
    if (clear)
      clear.addEventListener('click', () => {
        runId = ''; // the held run belongs to the subject
        facets = null;
        filtersEl = null;
        update({ as: '' });
      });
  }

  /* --- summary bar ------------------------------------------------------- */
  function renderSummary({ loading = false } = {}) {
    const nights = nightsBetween(state.checkin, state.checkout);
    const label =
      (response && response.resolved_destination && response.resolved_destination.label) ||
      state.dest ||
      (state.pids.length ? `Property ${state.pids.join(', ')}` : '') ||
      (state.lat ? `${state.lat}, ${state.lng} · ${state.radius} km` : 'Search');
    /* The candidate pool the API prices is capped, so `total_matched` is the
       match count *within that pool*. When it was truncated the summary says so
       rather than implying the list is exhaustive. */
    const cs = (response && response.candidate_set) || null;
    const truncated = Boolean(cs && cs.truncated);
    const counts = loading
      ? '<span class="ab-inline-loading"><span class="ab-spinner"></span>Pricing availability…</span>'
      : response
      ? truncated
        ? `${fmtNumber(response.returned || 0)} of ${fmtNumber(cs.examined || cs.cap || 0)}+ properties examined`
        : `${fmtNumber(response.returned || 0)} of ${fmtNumber(response.total_matched || 0)} properties`
      : '—';

    sumEl.innerHTML = searchSummaryHTML(label, state, nights, counts, response, truncated, cs);

    $('[data-sort]', sumEl).addEventListener('change', (e) => update({ sort: e.target.value }));
    $('[data-edit-search]', sumEl).addEventListener('click', openEditSearch);
    const refresh = $('[data-refresh-prices]', sumEl);
    if (refresh) refresh.addEventListener('click', () => load());
    $$('[data-view]', sumEl).forEach((btn) => {
      btn.addEventListener('click', () => {
        const isBest = btn.dataset.view === 'best';
        if (Boolean(state.best) !== isBest) {
          update({ best: isBest });
        }
      });
    });
  }

  function openEditSearch() {
    const ov = openOverlay({
      title: 'Edit search',
      wide: true,
      body: `<div id="edit-form"></div>`,
      onMount: (h) => {
        const host = $('#edit-form', h.body);
        host.innerHTML = searchFormMarkup(state, { submitLabel: 'Update results' });
        mountSearchForm(host, state, {
          onSubmit: (next) => {
            h.close('submit');
            state = { ...state, ...next };
            syncUrl({ push: true });
            facets = null;
            filtersEl = null;
            load();
          },
        });
      },
    });
    return ov;
  }

  /* --- filter panel ----------------------------------------------------- */
  function activeFilterCount() {
    return (
      (state.pmin !== '' ? 1 : 0) + (state.pmax !== '' ? 1 : 0) + (state.star ? 1 : 0) + state.cat.length + (state.sup || []).length +
      state.am.length + state.th.length + state.tg.length + state.rt.length +
      (state.ref ? 1 : 0) + (state.bkf ? 1 : 0) + (state.name ? 1 : 0)
    );
  }

  function buildFilters() {
    const f = facets || {};
    const price = f.price || {};
    const star = f.star || {};
    const starSteps = [5, 4.5, 4, 3.5, 3].filter(
      (v) => (star.max === undefined || v <= Number(star.max)) && (star.min === undefined || v >= Number(star.min) - 0.5)
    );

    const el = node(filtersHTML(f, price, state, starSteps));

    /* behaviour */
    $('[data-reset]', el).addEventListener('click', () => {
      update({ pmin: '', pmax: '', star: '', cat: [], sup: [], am: [], th: [], tg: [], rt: [], ref: false, bkf: false, name: '' });
    });

    el.addEventListener('change', (e) => {
      const cb = e.target.closest('[data-facet]');
      if (cb) {
        const key = cb.dataset.facet;
        const set = new Set(state[key] || []);
        if (cb.checked) set.add(cb.value);
        else set.delete(cb.value);
        update({ [key]: Array.from(set) });
        return;
      }
      const flag = e.target.closest('[data-flag]');
      if (flag) {
        update({ [flag.dataset.flag]: flag.checked });
      }
    });

    const priceApply = debounce(() => {
      const min = $('[data-price="min"]', el).value.trim();
      const max = $('[data-price="max"]', el).value.trim();
      update({ pmin: min, pmax: max }, { push: false });
    }, 550);
    $$('[data-price]', el).forEach((input) => {
      input.addEventListener('input', priceApply);
      input.addEventListener('change', priceApply);
    });

    const nameApply = debounce(() => update({ name: $('[data-name]', el).value.trim() }, { push: false }), 450);
    $('[data-name]', el).addEventListener('input', nameApply);

    $$('[data-star]', el).forEach((btn) =>
      btn.addEventListener('click', () => {
        update({ star: btn.dataset.star });
      })
    );

    $$('[data-more]', el).forEach((btn) =>
      btn.addEventListener('click', () => {
        const group = btn.closest('.ab-fgroup');
        $$('.ab-fhidden', group).forEach((row) => {
          row.hidden = false;
          row.classList.remove('ab-fhidden');
        });
        btn.remove();
      })
    );

    return el;
  }

  function renderFilters() {
    const count = activeFilterCount();
    const countEl = $('[data-filter-count]', ctx.view);
    if (countEl) countEl.textContent = count ? ` (${count})` : '';

    if (!filtersEl) {
      filtersEl = buildFilters();
      railEl.innerHTML = '';
      railEl.appendChild(filtersEl);
    } else {
      // Only sync control state, so focus and scroll survive a filter change.
      $$('[data-facet]', filtersEl).forEach((cb) => {
        const list = state[cb.dataset.facet] || [];
        cb.checked = list.some((v) => v.toLowerCase() === cb.value.toLowerCase());
      });
      $$('[data-flag]', filtersEl).forEach((cb) => {
        cb.checked = Boolean(state[cb.dataset.flag]);
      });
      $$('[data-star]', filtersEl).forEach((b) =>
        b.setAttribute('aria-pressed', String(b.dataset.star) === String(state.star) ? 'true' : 'false')
      );
      const pmin = $('[data-price="min"]', filtersEl);
      const pmax = $('[data-price="max"]', filtersEl);
      if (pmin && document.activeElement !== pmin) pmin.value = state.pmin;
      if (pmax && document.activeElement !== pmax) pmax.value = state.pmax;
      const nameInput = $('[data-name]', filtersEl);
      if (nameInput && document.activeElement !== nameInput) nameInput.value = state.name;
      if (!filtersEl.isConnected) {
        railEl.innerHTML = '';
        railEl.appendChild(filtersEl);
      }
    }
  }

  /** On small screens the same filter node moves into a bottom sheet. */
  $('[data-open-filters]', ctx.view).addEventListener('click', () => {
    if (!filtersEl) return;
    openOverlay({
      kind: 'sheet',
      title: 'Filters',
      footer: `<button type="button" class="ab-btn ab-btn--brand" data-close>${icon('check')}<span>Show results</span></button>`,
      onMount: (h) => {
        h.body.appendChild(filtersEl);
      },
      onClose: () => {
        railEl.appendChild(filtersEl);
      },
    });
  });

  /* --- active filter chips ---------------------------------------------- */
  function renderChips() {
    const chips = [];
    const add = (label, value, clear) =>
      chips.push(
        `<span class="ab-chip"><b>${esc(label)}</b> ${esc(value)}<button type="button" class="ab-chip-x" data-clear='${esc(
          JSON.stringify(clear)
        )}' aria-label="Clear ${esc(label)} ${esc(value)}">${icon('x', 'ab-i--sm')}</button></span>`
      );

    if (state.pmin !== '') add('Min', fmtMoney(state.pmin, state.cur), { pmin: '' });
    if (state.pmax !== '') add('Max', fmtMoney(state.pmax, state.cur), { pmax: '' });
    if (state.star) add('Stars', `${state.star}+`, { star: '' });
    if (state.ref) add('Rates', 'refundable only', { ref: false });
    if (state.bkf) add('Board', 'breakfast included', { bkf: false });
    if (state.name) add('Name', `“${state.name}”`, { name: '' });
    [['sup', 'Supplier'], ['cat', 'Type'], ['am', 'Amenity'], ['th', 'Theme'], ['tg', 'Tag'], ['rt', 'Room']].forEach(([key, label]) => {
      (state[key] || []).forEach((v) =>
        add(label, v, { [key]: (state[key] || []).filter((x) => x !== v) })
      );
    });

    if (!chips.length) {
      chipsEl.innerHTML = '';
      return;
    }
    chipsEl.innerHTML = `<div class="ab-activefilters">
      <span class="ab-eyebrow">${fmtNumber(chips.length)} active</span>
      ${chips.join('')}
      <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-reset-all>${icon('rotate-ccw', 'ab-i--sm')}<span>Reset all</span></button>
    </div>`;

    $$('[data-clear]', chipsEl).forEach((btn) =>
      btn.addEventListener('click', () => update(JSON.parse(btn.dataset.clear)))
    );
    $('[data-reset-all]', chipsEl).addEventListener('click', () =>
      update({ pmin: '', pmax: '', star: '', cat: [], sup: [], am: [], th: [], tg: [], rt: [], ref: false, bkf: false, name: '' })
    );
  }

  /* --- results ---------------------------------------------------------- */
  function renderResults() {
    const props = (response && response.properties) || [];
    if (!props.length) {
      colEl.innerHTML = emptyState({
        icon: 'search',
        title: 'No properties match these filters',
        body: activeFilterCount()
          ? 'Every filter is applied by the API on priced results. Clear one or two and the list will come back.'
          : 'There is no availability for this destination and date range. Try different dates or a wider destination.',
        action: activeFilterCount()
          ? `<button type="button" class="ab-btn ab-btn--outline" data-reset-empty>${icon('rotate-ccw')}<span>Reset filters</span></button>`
          : '',
      });
      const btn = $('[data-reset-empty]', colEl);
      if (btn)
        btn.addEventListener('click', () =>
          update({ pmin: '', pmax: '', star: '', cat: [], sup: [], am: [], th: [], tg: [], rt: [], ref: false, bkf: false, name: '' })
        );
      return;
    }

    const batch = props.slice(0, shown);
    const total = response.total_matched || props.length;
    const offset = Number(response.offset || 0);
    colEl.innerHTML = resultsHTML(batch, state, shown, props, offset, total);

    $$('[data-rooms-toggle]', colEl).forEach((btn) =>
      btn.addEventListener('click', () => {
        const group = document.getElementById(btn.getAttribute('aria-controls'));
        if (!group) return;
        const open = btn.getAttribute('aria-expanded') !== 'true';
        group.hidden = !open;
        btn.setAttribute('aria-expanded', String(open));
        btn.firstElementChild.textContent = open ? btn.dataset.labelLess : btn.dataset.labelMore;
        btn.lastElementChild.replaceWith(node(icon(open ? 'chevron-up' : 'chevron-down', 'ab-i--sm')));
      })
    );

    const more = $('[data-show-more]', colEl);
    if (more)
      more.addEventListener('click', () => {
        shown += RESULT_BATCH;
        renderResults();
      });
    const next = $('[data-next-page]', colEl);
    if (next)
      next.addEventListener('click', () => update({ offset: offset + props.length }, { resetOffset: false, push: false }));
    const prev = $('[data-prev-page]', colEl);
    if (prev)
      prev.addEventListener('click', () => update({ offset: Math.max(0, offset - 250) }, { resetOffset: false, push: false }));
  }

  await load();
}

/* --------------------------------------------------------------------------
   Result row — BRAND §7 anatomy: fixed lead image, details, price/CTA column.
   -------------------------------------------------------------------------- */
const ROOMS_COLLAPSED = 5;
let roomsSeq = 0; // unique id per rendered card, for aria-controls

function roomRowHTML(r, p, state) {
  return `<div class="ab-row-room" data-testid="room-${esc(r.room_id)}">
              <span>${esc(r.name || 'Room')}</span>
              <div class="ab-row-room-meta">
                ${r.supplier_code ? `<span class="ab-badge ab-badge--outline">${icon('globe', 'ab-i--xs')}${esc(humanize(r.supplier_code))}</span>` : (r.suppliers && r.suppliers.length ? `<span class="ab-badge ab-badge--outline">${icon('globe', 'ab-i--xs')}${esc(r.suppliers.map(humanize).join(' · '))}</span>` : '')}
                ${(r.rates && r.rates[0]) ? `<strong class="ab-mono">${esc(fmtMoney(r.rates[0].nightly_rate || r.rates[0].total_rate, r.rates[0].currency || p.currency || state.cur))}</strong>${supplierPriceNote(r.rates[0])}${subjectPriceNote(r.rates[0])}` : ''}
              </div>
            </div>`;
}

/** The first five rooms in order; any more sit hidden behind a real toggle button. */
function roomsHTML(p, state) {
  const rooms = p.rooms || [];
  const head = rooms.slice(0, ROOMS_COLLAPSED).map((r) => roomRowHTML(r, p, state)).join('');
  if (rooms.length <= ROOMS_COLLAPSED) return `<div class="ab-row-rooms">${head}</div>`;
  const gid = `rooms-more-${++roomsSeq}`;
  const rest = rooms.slice(ROOMS_COLLAPSED).map((r) => roomRowHTML(r, p, state)).join('');
  const more = `Show all ${rooms.length} room types`;
  return `<div class="ab-row-rooms">${head}
          <div class="ab-row-rooms-more" id="${gid}" hidden>${rest}</div>
          <button type="button" class="ab-fmore ab-row-rooms-toggle" data-rooms-toggle aria-expanded="false" aria-controls="${gid}"
            data-label-more="${esc(more)}" data-label-less="Show fewer">
            <span>${esc(more)}</span>${icon('chevron-down', 'ab-i--sm')}
          </button>
        </div>`;
}

function resultRow(p, state) {
  const img = p.image_url || (p.images && p.images[0] && p.images[0].url) || '';
  const imgCount = (p.images || []).length;
  const price = moneyParts(p.min_rate_per_night, p.currency || state.cur);
  const nights = nightsBetween(state.checkin, state.checkout);
  const roomCount = (p.rooms || []).length;
  const href = `/property/${encodeURIComponent(p.property_id)}${buildPropertyQuery(state)}`;
  const badges = [];
  if (p.suppliers && p.suppliers.length) {
    const supLabel = p.suppliers.map((s) => humanize(s)).join(' · ');
    badges.push(`<span class="ab-badge ab-badge--outline">${icon('globe', 'ab-i--sm')}${esc(supLabel)}</span>`);
  }
  if (p.category_name) badges.push(`<span class="ab-badge ab-badge--outline">${icon('building', 'ab-i--sm')}${esc(p.category_name)}</span>`);
  if (p.refundable) badges.push(`<span class="ab-badge ab-badge--success">${icon('free-cancellation', 'ab-i--sm')}Refundable</span>`);
  else badges.push(`<span class="ab-badge ab-badge--warning">${icon('non-refundable', 'ab-i--sm')}Non-refundable</span>`);
  const hasBreakfast = (p.rooms || []).some((r) => (r.rates || []).some((rt) => rt.includes_breakfast));
  if (hasBreakfast) badges.push(`<span class="ab-badge ab-badge--brand">${icon('breakfast', 'ab-i--sm')}Breakfast</span>`);
  const themeTags = (p.themes || []).slice(0, 2).concat((p.property_tags || []).slice(0, 2));

  return `<article class="ab-row ab-row--result">
    <div class="ab-row-media">
      <!-- The photo goes to the same place the title and the CTA do; it is
           tabindex="-1" so the row still offers one tab stop per destination
           rather than three to the identical href. -->
      <a class="ab-row-media-link" href="${esc(href)}" tabindex="-1" aria-hidden="true">
        ${
          img
            ? `<img src="${esc(img)}" alt="${esc(p.name)}" loading="lazy" decoding="async">`
            : `<div style="display:grid;place-items:center;height:100%;color:var(--text-subtle)">${icon('image', 'ab-i--xl')}</div>`
        }
      </a>
      ${imgCount > 1 ? `<span class="ab-row-media-count">${icon('images', 'ab-i--sm')}${fmtNumber(imgCount)}</span>` : ''}
    </div>
    <div class="ab-row-body">
      <div class="ab-row-meta">
        ${stars(p.star_rating)}
        <span>${esc([p.city, p.country_code].filter(Boolean).join(', '))}</span>
        ${p.distance_km !== undefined && p.distance_km !== null ? `<span>${icon('navigation', 'ab-i--sm')} ${esc(p.distance_km)} km away</span>` : ''}
      </div>
      <h3 class="ab-row-title"><a href="${esc(href)}">${esc(p.name)}</a></h3>
      <div class="ab-wrap">${badges.join('')}${tagChips(themeTags, { tint: true })}</div>
      <div class="ab-row-strip">${amenityStrip(p.amenities, 4)}</div>
      ${p.rooms && p.rooms.length ? roomsHTML(p, state) : ''}
    </div>
    <div class="ab-row-side">
      <div>
        <p class="ab-caption">${roomCount ? esc(plural(roomCount, 'room type')) + ' available' : 'Rates available'}</p>
        <p class="ab-row-price"><span class="ab-row-price-cur">${esc(price.code)}</span>${esc(price.figure)}</p>
        <p class="ab-caption">${
          (state.party || []).length > 1 ? `${esc(plural(state.party.length, 'room'))}, ` : ''
        }${
          (p.rooms || []).some((r) => (r.rates || []).some((x) => Number(x.due_at_property) > 0))
            ? 'per night · some taxes payable at the property'
            : 'per night, incl. taxes'
        }</p>
        ${
          p.total_amount
            ? `<p class="ab-caption ab-num">${esc(fmtMoney(p.total_amount, p.currency || state.cur))} for ${esc(plural(nights, 'night'))}</p>`
            : ''
        }
      </div>
      <div class="ab-row-side-foot">
        <a class="ab-btn ab-btn--brand" href="${esc(href)}">${icon('arrow-right')}<span>View rates</span></a>
      </div>
    </div>
  </article>`;
}

/** Carry the search context onto the property page so it can price the stay. */
export function buildPropertyQuery(state) {
  const parts = new URLSearchParams();
  parts.set('in', state.checkin);
  parts.set('out', state.checkout);
  parts.set('occ', partyParam(state.party));
  parts.set('cur', state.cur);
  if (state.dest) parts.set('dest', state.dest);
  if (state.best) parts.set('best', '1');
  if (state.as) parts.set('as', state.as);
  return `?${parts.toString()}`;
}
