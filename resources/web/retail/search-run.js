/* The progressive search, client side. One search is one fan-out on the
   server: POST /retail/v1/searches answers the first revision, then the
   results grow revision by revision until one is `complete`. This module
   follows them over an EventSource (a snapshot, then updates that carry only
   the hotels that changed) and, when the stream is unavailable or breaks
   before the end, over the `?after=<revision>` long-poll. It keeps the latest
   result in memory, keyed by search_id, so the hotel detail screen shows the
   same rooms and prices without searching again.

   The hotels live in a Map keyed by property_id: an update REPLACES a hotel
   whole (never merges fields) and the Map's insertion order is the order the
   list shows. While the search runs and the agent has looked at the list,
   that order is not touched under them: new hotels are appended in arrival
   order. The server's order is applied when the search completes, or at once
   while the agent has not scrolled or touched anything yet.

   A run outlives the screen that started it: leaving /search for a hotel's
   detail and coming back finds the same run (finished or still going), so
   back/forward does not spend the supplier quota again. A new search abandons
   the previous run -- its AbortController cancels the stream and the request
   in flight and its token makes any answer that still arrives a no-op. */

import { api, ApiError, isAbort, searchError } from './core.js';

const MAX_KEPT = 12;

/** search_id -> run, newest last. */
const byId = new Map();
let current = null;
let token = 0;
let freshNext = false;

/** The next ensureRun starts a new search even for the same parameters: the
    agent pressed Search, which means "ask the suppliers again". Navigation
    (back/forward) leaves this unset and so finds the run it left. */
export function markFresh() { freshNext = true; }

/** The canonical string of a search's parameters: two runs with the same key
    are the same search. */
export function runKey(params) {
  return JSON.stringify([params.d, params.rid, params.pid, params.ci, params.co, params.a, params.r, params.m,
    params.b, params.rf, params.st, params.sort, params.n || '', params.bb || null, !!params.near]);
}

/** The run for these parameters: the current one when it is the same search
    and has not failed outright, else a new one (abandoning the current). */
export function ensureRun(params, body, { force = false } = {}) {
  const key = runKey(params);
  force = force || freshNext;
  freshNext = false;
  if (!force && current && current.key === key && !current.error) return current;
  return startRun(params, body, key);
}

/** The run that answered search_id, if it is still in memory. */
export function runById(searchId) {
  return (searchId && byId.get(searchId)) || null;
}

export function currentRun() { return current; }

/* The search progress bar: a thin line on the top edge of the window while a
   search runs. It is fixed, outside the page flow, so showing it and hiding
   it never moves the page content (an in-flow progress box did: the results
   jumped up the moment the search ended). One bar for the whole app; the
   screen showing a run keeps it in step and hides it on leave. */
let barHide = 0;

/** Shows the run's progress on the bar (label is the spoken progress text),
    or finishes and fades the bar once the run is over. */
export function syncProgressBar(run, label) {
  let bar = document.getElementById('r-searchbar');
  if (!run || run.done || run.error) {
    if (!bar || bar.classList.contains('is-done')) return;
    bar.classList.remove('is-indeterminate');
    bar.classList.add('is-done');
    bar.firstElementChild.style.width = '100%';
    clearTimeout(barHide);
    barHide = setTimeout(hideProgressBar, 400);
    return;
  }
  clearTimeout(barHide);
  if (!bar) {
    bar = document.createElement('div');
    bar.id = 'r-searchbar';
    bar.className = 'r-searchbar';
    bar.setAttribute('role', 'progressbar');
    bar.setAttribute('aria-valuemin', '0');
    bar.appendChild(document.createElement('span'));
    document.body.appendChild(bar);
  }
  bar.classList.remove('is-done');
  const p = run.progress;
  const known = !!(p && p.total > 0);
  bar.classList.toggle('is-indeterminate', !known);
  if (known) {
    // Never an empty bar: a search that has started shows some progress. Only
    // the ratio is exposed (a percent): the figures count supplier calls.
    const pct = Math.max(8, Math.round((p.answered / p.total) * 100));
    bar.setAttribute('aria-valuemax', '100');
    bar.setAttribute('aria-valuenow', String(pct));
    bar.firstElementChild.style.width = `${pct}%`;
  } else {
    bar.removeAttribute('aria-valuemax');
    bar.removeAttribute('aria-valuenow');
    bar.firstElementChild.style.width = '';
  }
  bar.setAttribute('aria-valuetext', label || '');
  bar.setAttribute('aria-label', label || '');
}

/** Removes the bar at once (the screen showing the run is left). */
export function hideProgressBar() {
  clearTimeout(barHide);
  document.getElementById('r-searchbar')?.remove();
}

/** Calls fn(run) on every change of the run until fn returns false or the
    returned function is called. */
export function subscribe(run, fn) {
  run.listeners.add(fn);
  return () => run.listeners.delete(fn);
}

function notify(run) {
  for (const fn of [...run.listeners]) {
    if (fn(run) === false) run.listeners.delete(fn);
  }
}

/** The agent has looked at the list (scrolled, clicked, typed): from now on a
    running search no longer reorders it. */
export function markTouched(run) { run.touched = true; }

/** Puts the hotels in this order (property ids; the rest keep their relative
    order after them). The list screen calls it when the agent picks another
    sort while the search still runs, so later arrivals append to what they
    see instead of re-sorting it. */
export function setOrder(run, ids) {
  const next = new Map();
  for (const id of ids) if (run.hotels.has(id)) next.set(id, run.hotels.get(id));
  for (const [id, h] of run.hotels) if (!next.has(id)) next.set(id, h);
  run.hotels = next;
  publish(run);
}

function startRun(params, body, key) {
  if (current && !current.done) current.controller.abort();
  const run = {
    key,
    params,
    token: ++token,
    controller: new AbortController(),
    searchId: '',
    revision: 0, // the newest revision applied
    complete: false,
    progress: null, // {answered, total, elapsedMs} of the suppliers' jobs
    hotels: new Map(), // property_id -> Hotel, in display order
    serverOrder: [], // the newest `order` the server sent
    result: null, // the latest SearchResult, hotels in display order
    failure: null, // ApiError of a failure after a result was shown
    error: null, // the search could not start (validation, network...)
    done: false,
    touched: false,
    listeners: new Set(),
    // Screen state that survives a re-render and a trip to the detail page.
    expanded: new Set(),
    scrollY: null,
  };
  current = run;
  loop(run, body);
  return run;
}

const alive = (run) => run.token === token && !run.controller.signal.aborted;

function remember(run) {
  byId.delete(run.searchId);
  byId.set(run.searchId, run);
  while (byId.size > MAX_KEPT) byId.delete(byId.keys().next().value);
}

/** Rebuilds run.result from the hotel Map and the newest counters. */
function publish(run) {
  run.result = { ...(run.result || {}), hotels: [...run.hotels.values()] };
}

/** Puts the Map in the server's order (hotels it did not name stay last). */
function settle(run) {
  const next = new Map();
  for (const id of run.serverOrder) if (run.hotels.has(id)) next.set(id, run.hotels.get(id));
  for (const [id, h] of run.hotels) if (!next.has(id)) next.set(id, h);
  run.hotels = next;
}

/** Applies what one revision changed: `upserts` replace hotels whole, `removed`
    drop them, `order` is the server's ordering of all of them. */
function ingest(run, { upserts, removed, order, meta }) {
  for (const id of removed) run.hotels.delete(id);
  for (const h of upserts) run.hotels.set(h.property_id, h);
  run.serverOrder = order;
  run.revision = meta.revision;
  run.complete = !!meta.complete;
  run.done = run.complete;
  run.progress = {
    answered: meta.suppliers_answered ?? 0, total: meta.suppliers_total ?? 0, elapsedMs: meta.elapsed_ms ?? 0,
  };
  run.result = { ...(run.result || {}), ...meta, hotels: [] };
  // The server's order shows at the end, and while the agent has not looked.
  if (run.complete || !run.touched) settle(run);
  publish(run);
}

/** A whole SearchResult (the POST answer, a snapshot, a long-poll answer). */
function applyFull(run, res) {
  if (res.failed) {
    // Keep showing the hotels already there: a search that fails later does
    // not make the earlier answer wrong.
    run.failure = searchError(res.error);
    run.revision = Math.max(run.revision, res.revision || 0);
    run.complete = true;
    run.done = true;
    return;
  }
  if (res.revision && res.revision <= run.revision && run.result) return;
  run.failure = null;
  const hotels = res.hotels || [];
  const keep = new Set(hotels.map((h) => h.property_id));
  const { hotels: _drop, ...meta } = res;
  ingest(run, {
    upserts: hotels,
    removed: [...run.hotels.keys()].filter((id) => !keep.has(id)),
    order: hotels.map((h) => h.property_id),
    meta,
  });
}

/** One `update` event: only the hotels that changed travel. */
function applyUpdate(run, u) {
  if (u.revision <= run.revision) return;
  ingest(run, {
    upserts: u.hotels || [],
    removed: u.removed || [],
    order: u.order || [],
    meta: {
      revision: u.revision, complete: u.complete, partial: u.partial, total_hotels: u.total_hotels,
      suppliers_total: u.suppliers_total, suppliers_answered: u.suppliers_answered, elapsed_ms: u.elapsed_ms,
    },
  });
}

/** Follows the search over its event stream. Resolves 'complete', 'fallback'
    (the stream is not usable: ask with the long-poll) or 'aborted'. */
function followStream(run) {
  return new Promise((resolve) => {
    const es = api.openSearchEvents(run.searchId);
    if (!es) { resolve('fallback'); return; }
    const signal = run.controller.signal;
    const finish = (how) => {
      es.close();
      signal.removeEventListener('abort', onAbort);
      resolve(how);
    };
    const onAbort = () => finish('aborted');
    signal.addEventListener('abort', onAbort, { once: true });
    const parse = (ev) => {
      try { return JSON.parse(ev.data); } catch { return null; }
    };
    es.addEventListener('snapshot', (ev) => {
      const res = parse(ev);
      if (!alive(run)) return finish('aborted');
      if (!res) return finish('fallback');
      applyFull(run, res);
      notify(run);
      if (run.complete) finish('complete');
    });
    es.addEventListener('update', (ev) => {
      const u = parse(ev);
      if (!alive(run)) return finish('aborted');
      if (!u) return finish('fallback');
      applyUpdate(run, u);
      notify(run);
      if (run.complete) finish('complete');
    });
    // An error before the end closes the stream for good (EventSource would
    // reconnect on its own, and may loop on a search the server forgot): the
    // long-poll takes over from the newest revision applied.
    es.onerror = () => finish('fallback');
  });
}

/** The long-poll loop: each answer is a whole result newer than `after`. */
async function followPoll(run) {
  const signal = run.controller.signal;
  while (!run.complete) {
    const res = await api.searchAfter(run.searchId, run.revision, signal);
    if (!alive(run)) return;
    if (res && res.pending) continue;
    applyFull(run, res);
    notify(run);
  }
}

async function follow(run) {
  if (run.complete) return;
  const how = await followStream(run);
  if (how === 'aborted' || !alive(run) || run.complete) return;
  await followPoll(run);
}

async function loop(run, body) {
  const signal = run.controller.signal;
  // The server keeps a search in memory only: a deploy forgets it, and the
  // later revisions then answer not_found. Such a search is started again,
  // once, under the same parameters rather than ending in an error.
  let restarted = false;
  const begin = async () => {
    const first = await api.startSearch(body, signal);
    if (!alive(run)) return false;
    run.searchId = first.search_id;
    remember(run);
    applyFull(run, first);
    notify(run);
    return true;
  };
  try {
    if (!(await begin())) return;
    for (;;) {
      try {
        await follow(run);
        if (!alive(run)) return;
        break;
      } catch (e) {
        if (restarted || !(e instanceof ApiError) || e.code !== 'not_found') throw e;
        restarted = true;
        run.hotels = new Map();
        run.revision = 0;
        run.complete = false;
        run.result = null;
        if (!(await begin())) return;
      }
    }
  } catch (e) {
    if (isAbort(e) || !alive(run)) return;
    const err = e instanceof ApiError ? e : new ApiError(0, 'network', '');
    if (run.result) run.failure = err; else run.error = err;
  }
  run.done = true;
  notify(run);
}
