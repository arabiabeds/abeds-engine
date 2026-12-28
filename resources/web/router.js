/* ============================================================================
   router.js — History API routing for the portal SPA
   ----------------------------------------------------------------------------
   Real URLs, no hash routing. The backend serves index.html for every SPA path
   listed below, so a cold load of /bookings/10123456789 or /property/12586355
   renders the same page a client-side navigation would.

   A page is `async (ctx) => teardownFn | void`, where ctx carries the matched
   params, the parsed query string, the mount element and a staleness check for
   guarding late-arriving fetches.
   ========================================================================== */

import { $, parseQuery, closeAllOverlays } from './core.js';

const routes = [];
let seq = 0;
let teardown = null;
let hooks = { before: null, after: null };

/**
 * @param {string} name    route id, used for nav highlighting
 * @param {RegExp} pattern matched against location.pathname
 * @param {Function} page  async page renderer
 * @param {object} meta    { title, nav, crumb }
 */
export function addRoute(name, pattern, page, meta = {}) {
  routes.push({ name, pattern, page, meta });
}

export function matchRoute(pathname) {
  for (const r of routes) {
    const m = pathname.match(r.pattern);
    if (m) return { route: r, params: m.slice(1).map(decodeURIComponent) };
  }
  return null;
}

/** True when a newer render started after the caller captured its sequence. */
export const isStale = (mySeq) => mySeq !== seq;

export function navigate(path, { replace = false, keepScroll = false } = {}) {
  if (path === location.pathname + location.search) {
    return render({ keepScroll: true });
  }
  if (replace) history.replaceState({}, '', path);
  else history.pushState({}, '', path);
  return render({ keepScroll });
}

/** Update the query string of the current page without a full page re-render. */
export function replaceQuery(query) {
  history.replaceState({}, '', location.pathname + query);
}

export function pushQuery(query) {
  history.pushState({}, '', location.pathname + query);
}

export async function render({ keepScroll = false } = {}) {
  const mySeq = ++seq;
  const view = $('#view');
  if (!view) return;

  // Tear down the previous page (timers, pollers, listeners) and any overlay.
  if (typeof teardown === 'function') {
    try {
      teardown();
    } catch (err) {
      console.warn('page teardown failed', err);
    }
    teardown = null;
  }
  closeAllOverlays();

  const hit = matchRoute(location.pathname);
  if (hooks.before) hooks.before(hit, location);

  if (!hit) {
    view.innerHTML = `<div class="ab-empty">
        <span class="ab-empty-icon"><svg class="ab-i ab-i--xl" aria-hidden="true"><use href="#i-help-circle"></use></svg></span>
        <h3>No such page</h3>
        <p>The address <span class="ab-mono">${location.pathname.replace(/[<>&]/g, '')}</span> is not part of the portal.</p>
        <a class="ab-btn ab-btn--outline" href="/">Go to search</a>
      </div>`;
    if (hooks.after) hooks.after(null, location);
    return;
  }

  if (!keepScroll) window.scrollTo({ top: 0, behavior: 'instant' in window ? 'instant' : 'auto' });

  const ctx = {
    params: hit.params,
    query: parseQuery(),
    view,
    seq: mySeq,
    isStale: () => isStale(mySeq),
    route: hit.route.name,
    title: hit.route.meta.title,
  };

  try {
    const result = await hit.route.page(ctx);
    if (isStale(mySeq)) return; // a newer navigation won
    if (typeof result === 'function') teardown = result;
  } catch (err) {
    if (isStale(mySeq)) return;
    console.error('page render failed', err);
    view.innerHTML = `<div class="ab-empty ab-empty--danger">
        <span class="ab-empty-icon"><svg class="ab-i ab-i--xl" aria-hidden="true"><use href="#i-alert-triangle"></use></svg></span>
        <h3>This page could not be rendered</h3>
        <p>${String(err && err.message ? err.message : err).replace(/[<>&]/g, '')}</p>
        <button type="button" class="ab-btn ab-btn--outline" data-reload>Reload</button>
      </div>`;
    const reload = $('[data-reload]', view);
    if (reload) reload.addEventListener('click', () => location.reload());
  }

  if (hooks.after) hooks.after(hit, location);
}

/** Intercept in-app links so navigation stays client-side. */
function interceptLinks() {
  document.addEventListener('click', (e) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const a = e.target.closest('a[href]');
    if (!a) return;
    if (a.target === '_blank' || a.hasAttribute('download') || a.dataset.external === 'true') return;
    const url = new URL(a.href, location.href);
    if (url.origin !== location.origin) return;
    // Only take over paths this SPA actually owns; /dev and /login are documents.
    if (!matchRoute(url.pathname)) return;
    e.preventDefault();
    navigate(url.pathname + url.search);
  });
}

export function startRouter({ before, after } = {}) {
  hooks = { before: before || null, after: after || null };
  window.addEventListener('popstate', () => render());
  interceptLinks();
  return render();
}
