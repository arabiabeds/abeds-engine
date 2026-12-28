/* ============================================================================
   app.js — application entry point
   ----------------------------------------------------------------------------
   Wires the shell (rail, top bar, session widget), registers the routes, and
   boots the router. Everything else lives in focused modules:

     core.js            utilities, icons, API client, overlays, shared bits
     router.js          History API routing
     searchform.js      search state <-> URL, the search form, autocomplete
     pages-home.js      /            what waits, the search form, recent bookings
     pages-search.js    /search
     pages-property.js  /property/:id and the booking dialog
     pages-bookings.js  /bookings    and /bookings/:itinerary_id (+ messaging)
     pages-webhooks.js  /webhooks    and the simulate dialog
     pages-admin.js     /admin, /admin/organizations   the admin hub (contract 4.10)
     pages-admin-geography.js  /admin/geography        Geography Mapping
     pages-admin-suppliers.js  /admin/suppliers/**, /admin/adapters
     pages-mapping.js   /admin/mapping, /admin/imports
     pages-backoffice.js  /admin/backoffice (+ -drawer.js, -modals.js)
     pages-accounts.js  /admin/users, /admin/clients
     pages-sessions.js  /admin/sessions/**
     pages-retail.js    /admin/retail  retail agencies and settings (4.13)
                        (admin modules are imported lazily; see below)
   ========================================================================== */

import {
  $, $$, api, esc, icon, initial, emptyState, fmtNumber, humanize, loadSprite, initCopyDelegation,
  mayOpen, screensKnown, setAllowedScreens, setCanSearchAs, setSessionUser, setDefaultCurrency, onNavRepaint, pageHead,
} from './core.js';
import { addRoute, startRouter } from './router.js';
import { pageHome } from './pages-home.js';
import { pageSearch } from './pages-search.js';
import { pageProperty } from './pages-property.js';
import { pageBookings, pageBookingDetail } from './pages-bookings.js';
import { pageWebhooks } from './pages-webhooks.js';

/* ==========================================================================
   Lazy admin modules
   ----------------------------------------------------------------------------
   The operator screens are well over a third of the portal's JavaScript, and
   not one byte of it is reachable from `/`. They are behind `import()`, so a
   module is fetched when its route resolves: a partner who only searches and
   books never downloads the back-office, and an operator pays for it once, on
   the navigation that needs it.

   `import()` is native ES modules — the no-build rule still holds, there is no
   bundler and no manifest. The specifier must stay a literal string for the
   same reason a bundler would need it to be: it is the only thing a reader (or
   a future tool) can resolve statically.
   ========================================================================== */

/**
 * Wrap a route in the module that owns it, imported on first use.
 *
 * The staleness re-check is load-bearing: router.js only tests `isStale` after
 * `page(ctx)` returns, and every page writes `ctx.view.innerHTML` synchronously
 * on entry. With a static import that was safe -- there was no await before the
 * first paint. With a 37-94 KB uncached module fetch in front of it, navigating
 * away during that fetch would paint the admin page over the newer one, and the
 * router would then discard the teardown of the page it just overwrote.
 */
const lazyPage = (load, name) => async (ctx) => {
  const mod = await load();
  if (ctx.isStale()) return undefined; // a newer navigation won while we fetched
  return mod[name](ctx);
};

const adminPages = () => import('./pages-admin.js');
const geographyPages = () => import('./pages-admin-geography.js');
const supplierPages = () => import('./pages-admin-suppliers.js');
const mappingPages = () => import('./pages-mapping.js');
const backofficePages = () => import('./pages-backoffice.js');
const accountPages = () => import('./pages-accounts.js');
const sessionPages = () => import('./pages-sessions.js');
const retailPages = () => import('./pages-retail.js');

/* ==========================================================================
   Entitlements — what this session may open, decided by the server
   ----------------------------------------------------------------------------
   GET /portal/me answers with a `screens` list (auth.PortalScreens): the portal
   screens this principal may open, already resolved from ENABLED_MODULES and
   the account's portal role. The nav and the route table are built from that
   list, so this file never re-derives an authorization rule — it renders the
   server's answer: no link or route is registered unconditionally.

   None of this is a security boundary. Every screen's data lives behind its own
   server guard (the admin routes take the operator role, a module the
   deployment does not mount is not routed at all), and a refusal card here only
   spares the user a screen that would answer 403 or 404. `screens` is therefore
   fail-closed on purpose: until /portal/me answers, a gated screen renders
   "could not confirm" rather than being assumed open.

   The state itself lives in core.js (mayOpen/setAllowedScreens), because
   pages-admin.js filters the /admin tool grid from the same answer and this
   module imports it.
   ========================================================================== */

/** The refusal a hidden screen renders when it is opened by URL anyway. */
function notEntitled(ctx) {
  const head = pageHead(ctx.title || 'This screen');
  if (!screensKnown()) {
    ctx.view.innerHTML = head + emptyState({
      icon: 'alert-triangle',
      title: 'Could not confirm this account’s access',
      body: 'The portal could not read which screens this account may open. Reload the page to try again.',
      action: '<button type="button" class="ab-btn ab-btn--outline" data-reload>Reload</button>',
    });
    const reload = $('[data-reload]', ctx.view);
    if (reload) reload.addEventListener('click', () => location.reload());
    return;
  }
  // The screen is named by the top bar and the breadcrumb paintChrome already
  // set, so the card says why rather than repeating which.
  ctx.view.innerHTML = head + emptyState({
    icon: 'lock',
    title: 'Not available for this account',
    body: 'This portal account is not entitled to this screen. Ask an operator '
      + 'to grant it, then sign in again.',
  });
}

/**
 * Wrap a page renderer in its screen entitlement. The route stays registered —
 * the path still resolves, so a direct navigation gets an explanation instead
 * of the router's "No such page" — and the screen's own API call is never made.
 */
function guarded(screen, page) {
  return (ctx) => (mayOpen(screen) ? page(ctx) : notEntitled(ctx));
}

/** Drop the nav links this session may not open, plus any section or group left empty. */
function applyNavEntitlements() {
  if (!rail) return;
  $$('.ab-nav-link[data-screen]', rail).forEach((a) => {
    if (!mayOpen(a.dataset.screen)) a.remove();
  });
  $$('details.ab-nav-sub', rail).forEach((d) => {
    if (!$('.ab-nav-link', d)) d.remove();
  });
  $$('.ab-nav-group', rail).forEach((group) => {
    if (!$('.ab-nav-link', group)) group.remove();
  });
}

/* ==========================================================================
   Routes — these must match the paths the backend serves index.html for.
   Each one names the /portal/me screen it belongs to; `guarded` renders the
   refusal above instead of the page when the server did not list it.
   ========================================================================== */

addRoute('home', /^\/$/, guarded('search', pageHome), { title: 'Search', crumb: [] });
addRoute('search', /^\/search$/, guarded('search', pageSearch), { title: 'Search results', crumb: [['Search', '/']] });
addRoute('property', /^\/property\/([^/]+)$/, guarded('search', pageProperty), {
  title: 'Property',
  crumb: [['Search', '/'], ['Results', '/search']],
});
addRoute('bookings', /^\/bookings$/, guarded('bookings', pageBookings), { title: 'Bookings', crumb: [] });
addRoute('booking', /^\/bookings\/([^/]+)$/, guarded('bookings', pageBookingDetail), {
  title: 'Itinerary',
  crumb: [['Bookings', '/bookings']],
});
addRoute('webhooks', /^\/webhooks$/, guarded('webhooks', pageWebhooks), { title: 'Push notifications', crumb: [] });

// Admin. These are operator screens: the API behind them takes the operator
// role, so neither a partner key nor a viewer reaches it (contract 4.10).
const ADMIN_CRUMB = [['Admin', '/admin']];
addRoute('admin', /^\/admin$/, guarded('admin', lazyPage(adminPages, 'pageAdmin')), { title: 'Admin panel', crumb: [] });
addRoute('admin-organizations', /^\/admin\/organizations$/, guarded('admin-organizations', lazyPage(adminPages, 'pageAdminOrganizations')), {
  title: 'Choose organization', crumb: ADMIN_CRUMB,
});
addRoute('admin-geography', /^\/admin\/geography$/, guarded('admin-geography', lazyPage(geographyPages, 'pageAdminGeography')), {
  title: 'Geography mapping', crumb: ADMIN_CRUMB,
});
addRoute('admin-suppliers', /^\/admin\/suppliers$/, guarded('admin-suppliers', lazyPage(supplierPages, 'pageAdminSuppliers')), {
  title: 'Suppliers', crumb: ADMIN_CRUMB,
});
addRoute('admin-supplier-detail', /^\/admin\/suppliers\/([^/]+)$/, guarded('admin-suppliers', lazyPage(supplierPages, 'pageAdminSupplierDetail')), {
  title: 'Supplier detail', crumb: [...ADMIN_CRUMB, ['Suppliers', '/admin/suppliers']],
});
addRoute('admin-adapters', /^\/admin\/adapters$/, guarded('admin-adapters', lazyPage(supplierPages, 'pageAdminAdapters')), {
  title: 'Adapters', crumb: ADMIN_CRUMB,
});
addRoute('admin-mapping', /^\/admin\/mapping$/, guarded('admin-mapping', lazyPage(mappingPages, 'pageAdminMapping')), {
  title: 'Hotel mapping', crumb: ADMIN_CRUMB,
});
addRoute('admin-imports', /^\/admin\/imports$/, guarded('admin-imports', lazyPage(mappingPages, 'pageAdminImports')), {
  title: 'Bulk mapping import', crumb: ADMIN_CRUMB,
});
addRoute('admin-backoffice', /^\/admin\/backoffice$/, guarded('admin-backoffice', lazyPage(backofficePages, 'pageAdminBackoffice')), {
  title: 'Booking back-office', crumb: ADMIN_CRUMB,
});
addRoute('admin-users', /^\/admin\/users$/, guarded('admin-users', lazyPage(accountPages, 'pageAdminUsers')), {
  title: 'Users', crumb: ADMIN_CRUMB,
});
addRoute('admin-clients', /^\/admin\/clients$/, guarded('admin-clients', lazyPage(accountPages, 'pageAdminClients')), {
  title: 'Clients', crumb: ADMIN_CRUMB,
});
addRoute('admin-sessions', /^\/admin\/sessions$/, guarded('admin-sessions', lazyPage(sessionPages, 'pageAdminSessions')), {
  title: 'Session log', crumb: ADMIN_CRUMB,
});
addRoute('admin-session-detail', /^\/admin\/sessions\/([^/]+)$/, guarded('admin-sessions', lazyPage(sessionPages, 'pageAdminSessionDetail')), {
  title: 'Session', crumb: [...ADMIN_CRUMB, ['Session log', '/admin/sessions']],
});
addRoute('admin-retail', /^\/admin\/retail$/, guarded('admin-retail', lazyPage(retailPages, 'pageAdminRetail')), {
  title: 'Retail agencies', crumb: ADMIN_CRUMB,
});

/* ==========================================================================
   Shell
   ========================================================================== */

const rail = $('#ab-rail');
const scrim = $('#ab-scrim');
const menuBtn = $('#ab-menu');
const shell = $('.ab-shell');
const dockMQ = window.matchMedia('(min-width: 1200px)');
const docked = () => Boolean(shell && shell.classList.contains('ab-shell--docked') && dockMQ.matches);

/**
 * The rail is an overlay drawer below the 1200px dock threshold, so opening it
 * always locks the page behind it and makes that page inert — otherwise Tab
 * walks straight out of the drawer into content the scrim is covering. Never
 * runs while docked: the rail is a permanent layout column there, and making
 * the page behind it inert would freeze the whole app.
 */
function setRail(open) {
  if (!rail || docked()) return;
  rail.classList.toggle('is-open', open);
  scrim.classList.toggle('is-open', open);
  menuBtn.setAttribute('aria-expanded', String(open));
  document.body.style.overflow = open ? 'hidden' : '';
  const shellMain = $('.ab-main');
  if (shellMain) shellMain.inert = open;
  if (open) {
    const first = $('.ab-nav-link', rail);
    if (first) first.focus();
  }
}

/** Collapse/expand the docked rail to its 76px icon-only width, persisted. */
function setRailMin(on) {
  if (!shell) return;
  shell.classList.toggle('is-railmin', on);
  try { localStorage.setItem('ab-railmin', on ? '1' : '0'); } catch { /* private mode */ }
  if (menuBtn) {
    menuBtn.setAttribute('aria-expanded', String(!on));
    menuBtn.setAttribute('aria-label', on ? 'Expand navigation' : 'Collapse navigation');
  }
}

function initRail() {
  if (!menuBtn) return;
  let railmin = false;
  try { railmin = localStorage.getItem('ab-railmin') === '1'; } catch { /* private mode */ }
  if (railmin) setRailMin(true);
  $$('.ab-nav-link, .ab-nav-toggle', rail).forEach((el) => { el.title = el.textContent.trim(); });
  menuBtn.addEventListener('click', () => {
    if (docked()) setRailMin(!shell.classList.contains('is-railmin'));
    else setRail(!rail.classList.contains('is-open'));
  });
  scrim.addEventListener('click', () => setRail(false));
  const closeBtn = $('#ab-rail-close');
  if (closeBtn)
    closeBtn.addEventListener('click', () => {
      setRail(false);
      menuBtn.focus();
    });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && rail.classList.contains('is-open')) {
      setRail(false);
      menuBtn.focus();
    }
  });
  // A collapsed rail's nested section can't show its sublist, so a click on a
  // summary expands the rail instead of toggling a <details> nobody can read.
  rail.addEventListener('click', (e) => {
    if (docked() && shell.classList.contains('is-railmin') && e.target.closest('summary')) {
      e.preventDefault();
      setRailMin(false);
      return;
    }
    if (e.target.closest('a[href]')) setRail(false);
  });
  // Crossing the dock threshold either way must not leave the page inert or
  // the drawer visibly open on the wrong side of it.
  dockMQ.addEventListener('change', () => {
    rail.classList.remove('is-open');
    scrim.classList.remove('is-open');
    document.body.style.overflow = '';
    const shellMain = $('.ab-main');
    if (shellMain) shellMain.inert = false;
  });
}

/* The rail's active item. Kept apart from paintChrome because a page can change
   its ?tab= without a navigation (the back-office and mapping segmented tabs do,
   through replaceQuery/pushState), and the drawer's sub-item has to follow. */
let currentNav = '';

function highlightNav() {
  if (!rail) return;
  const tab = new URLSearchParams(location.search).get('tab') || '';
  $$('.ab-nav-link', rail).forEach((a) => {
    const on = a.dataset.nav === currentNav
      && (!a.dataset.tab || a.dataset.tab === tab
        || (tab === '' && a.hasAttribute('data-tab-default')));
    a.classList.toggle('is-active', on);
    if (on) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  });
  // Open the section holding the active link; leave the operator's other
  // choices alone.
  $$('details.ab-nav-sub', rail).forEach((d) => {
    if ($('.ab-nav-link.is-active', d)) d.open = true;
  });
}

/** Highlight the active nav item and repaint the top bar for the new route. */
function paintChrome(hit) {
  const name = hit ? hit.route.name : '';
  const navName = name === 'search' || name === 'property' ? 'home' : name === 'booking' ? 'bookings' : name;
  currentNav = navName;
  highlightNav();

  const meta = (hit && hit.route.meta) || {};
  const titleEl = $('#ab-title');
  const crumbEl = $('#ab-crumb');
  let title = meta.title || 'Partner portal';
  if (name === 'booking' && hit.params[0]) title = `Itinerary ${hit.params[0]}`;
  if (titleEl) titleEl.textContent = title;
  document.title = `${title} — arabiabeds Partner Portal`;

  if (crumbEl) {
    const trail = (meta.crumb || []).map(
      ([label, href]) => `<a class="ab-plainlink" href="${esc(href)}">${esc(label)}</a>${icon('chevron-right', 'ab-i--sm')}`
    );
    crumbEl.innerHTML = trail.length ? `${trail.join('')}<span>${esc(title)}</span>` : `<span>${esc(title)}</span>`;
  }
}

/** Session widget in the rail foot. A 401 anywhere else redirects to /login. */
async function initSession(mePromise = api.me()) {
  try {
    const me = await mePromise;
    const name = (me && me.username) || 'operator';
    const nameEl = $('#ab-account-name');
    const avatarEl = $('#ab-avatar');
    const roleEl = $('#ab-account-role');
    if (nameEl) nameEl.textContent = name;
    if (avatarEl) avatarEl.textContent = initial(name);
    // The role is a label, never a branch: what this session may open is the
    // server's `screens` list, not something recomputed from the role here.
    if (roleEl && me && me.role) roleEl.textContent = humanize(me.role);
    setSessionUser(me && me.username);
    setAllowedScreens(me && me.screens);
    setCanSearchAs(me && me.can_search_as);
    return me;
  } catch (err) {
    // api.request() already redirects on 401. Anything else leaves the screen
    // list unknown, which keeps every gated screen closed and says so.
    console.warn('session lookup failed', err);
    return null;
  }
}

/** Booking count next to the rail's Bookings link. */
async function initBookingCount() {
  const el = $('#ab-nav-bookings-count');
  if (!el || !mayOpen('bookings')) return;
  try {
    const res = await api.bookings({ limit: 1 });
    if (res && res.total !== undefined) el.textContent = fmtNumber(res.total);
  } catch (err) {
    el.textContent = '';
  }
}

/* ==========================================================================
   Boot
   ========================================================================== */

async function boot() {
  // The three boot fetches are independent, so all of them start at once and
  // are awaited below in a fixed order: the sprite, then /portal/me, then the
  // organization settings. Only the waiting is ordered, so the first paint has
  // the sprite, the entitlements and the default currency.
  const spriteReady = loadSprite();
  const mePromise = api.me();
  // Marked handled now; initSession still sees (and reports) the rejection.
  mePromise.catch(() => {});
  // A platform owner with no context yet gets 403 here and stays at the USD
  // fallback until an Organization is selected -- not worth blocking boot on.
  // Settled up front (never rejects) so an early failure is not an unhandled
  // rejection while the steps before it are still being awaited.
  const settingsPromise = api.admin.organizationSettings().then((s) => s, () => null);

  // The icon sprite is inlined before the first paint so that every icon in the
  // first rendered page resolves (and inherits currentColor).
  await spriteReady;
  initRail();
  initCopyDelegation();
  // Awaited, and before the first render: the nav and the route table are built
  // from what /portal/me lists, so the first painted page must already know it.
  const me = await initSession(mePromise);
  applyNavEntitlements();
  onNavRepaint(highlightNav);
  initBookingCount();
  await settingsPromise.then((s) => { if (s) setDefaultCurrency(s.default_currency); }).catch(() => {});
  if (me && me.can_switch_organization && !me.selected_organization_id) {
    if (location.pathname !== '/admin/organizations') {
      history.replaceState(null, '', '/admin/organizations');
    }
  }
  await startRouter({ before: paintChrome });
}

boot();
