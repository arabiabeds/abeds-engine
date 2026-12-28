/* Retail SPA shell: boot, the nav, the language switch and a tiny
   history.pushState router. A new screen needs a route here AND an entry in
   retailSPARoutes (internal/server/retail_host.go), or a cold load 404s. */

import { t, setLang, preferredLang, storeLang } from './i18n.js';
import { api, esc, icon, langSwitchHTML, roleName, errorHTML, loadingHTML, fmtMoney, ApiError } from './core.js';
import { setDefaultNationality } from './search-ui.js';
import * as home from './page-home.js';
import * as search from './page-search.js';
import * as hotel from './page-hotel.js';
import * as checkout from './page-checkout.js';
import * as change from './page-change.js';
import * as bookings from './page-bookings.js';
import * as booking from './page-booking.js';
import * as apiBookings from './page-api-bookings.js';
import * as apiBooking from './page-api-booking.js';
import * as disputes from './page-disputes.js';
import * as support from './page-support.js';
import * as offers from './page-offers.js';
import * as offer from './page-offer.js';
import * as finance from './page-finance.js';
import * as agencies from './page-agencies.js';
import * as users from './page-users.js';
import * as profile from './page-profile.js';

const app = document.getElementById('app');
const state = { me: null };
let renderSeq = 0;
// Cleanups the current screen registered (ctx.onLeave): run before the next
// render, so a screen holding something open -- a card payment's holds --
// can release it when the agent navigates away.
let leaveHooks = [];

function runLeaveHooks() {
  const hooks = leaveHooks;
  leaveHooks = [];
  for (const fn of hooks) {
    try { fn(); } catch { /* a cleanup must never block the next screen */ }
  }
}

// Nav order; `perm` hides a link the role cannot use (an array: any one of
// them). Hiding is cosmetic -- the server checks the same permission on every
// call.
const BOOKING_PERMS = ['view_all_bookings', 'view_own_bookings'];
const NAV = [
  { path: '/', key: 'nav.home', icon: 'home', page: home },
  { path: '/search', key: 'nav.search', icon: 'search', page: search, perm: 'search' },
  { path: '/offers', key: 'nav.offers', icon: 'file-text', page: offers, perm: 'search' },
  { path: '/bookings', key: 'nav.bookings', icon: 'calendar-check', page: bookings, perm: BOOKING_PERMS },
  { path: '/disputes', key: 'nav.disputes', icon: 'flag', page: disputes, perm: BOOKING_PERMS },
  { path: '/finance', key: 'nav.finance', icon: 'wallet', page: finance, perm: 'view_finance' },
  { path: '/agencies', key: 'nav.agencies', icon: 'git-branch', page: agencies, perm: 'manage_subagencies' },
  { path: '/users', key: 'nav.users', icon: 'users', page: users, perm: 'manage_users' },
  { path: '/profile', key: 'nav.profile', icon: 'user', page: profile },
];

// Screens reached from another screen rather than from the nav. `nav` names
// the nav item highlighted while one is open.
const HOTEL = { path: '/hotels/', key: 'nav.search', page: hotel, perm: 'search', nav: '/search' };
const CHECKOUT = { path: '/checkout', key: 'checkout.title', page: checkout, perm: 'book', nav: '/search' };
// /checkout?q=…&change=<id> (F4): the same path, a different screen -- the
// quote replaces an existing booking rather than making a new one.
const CHANGE = { path: '/checkout', key: 'change.title', page: change, perm: 'modify', nav: '/bookings' };
// A quotation (customer offer) opened from the Quotations list.
const OFFER = { path: '/offers/', key: 'nav.offers', page: offer, perm: 'search', nav: '/offers' };
// Help: reached from the shell's help button, not the nav; any signed-in user.
const SUPPORT = { path: '/support', key: 'support.title', page: support };
const BOOKING = { path: '/bookings/', key: 'nav.bookings', page: booking, perm: BOOKING_PERMS, nav: '/bookings' };
// API bookings (contract §4.13 "API bookings"), only for a principal whose /me
// carries api_bookings.available: /bookings?channel=api is the same path, a
// different screen (the list's "API" choice); /api-bookings/<itinerary> is one
// of them. For anyone else /bookings?channel=api is the retail list.
const API_BOOKINGS = { path: '/bookings', key: 'nav.bookings', page: apiBookings, perm: 'view_all_bookings', nav: '/bookings' };
const API_BOOKING = { path: '/api-bookings/', key: 'nav.bookings', page: apiBooking, perm: 'view_all_bookings', nav: '/bookings' };

const can = (perm) => {
  if (!perm) return true;
  const mine = state.me?.permissions || [];
  return Array.isArray(perm) ? perm.some((p) => mine.includes(p)) : mine.includes(perm);
};

function routeFor(pathname) {
  if (pathname.startsWith(HOTEL.path)) return HOTEL;
  if (pathname === CHECKOUT.path) return new URLSearchParams(location.search).get('change') ? CHANGE : CHECKOUT;
  if (pathname.startsWith(OFFER.path) && pathname.length > OFFER.path.length) return OFFER;
  if (pathname.startsWith(BOOKING.path) && pathname.length > BOOKING.path.length) return BOOKING;
  if (pathname === API_BOOKINGS.path && state.me?.api_bookings?.available
    && new URLSearchParams(location.search).get('channel') === 'api') return API_BOOKINGS;
  if (pathname.startsWith(API_BOOKING.path) && pathname.length > API_BOOKING.path.length) return API_BOOKING;
  if (pathname === SUPPORT.path || pathname.startsWith('/support/')) return SUPPORT;
  if (pathname.startsWith('/disputes/')) return NAV.find((n) => n.path === '/disputes');
  if (pathname === '/agencies' || pathname.startsWith('/agencies/')) return NAV.find((n) => n.path === '/agencies');
  return NAV.find((n) => n.path === pathname) || null;
}

export function navigate(href, { replace = false } = {}) {
  if (replace) history.replaceState(null, '', href);
  else history.pushState(null, '', href);
  // A new screen is read from its top: the keyboard and a screen reader start
  // at its content, not at the link that opened it. A replaced URL is the same
  // screen with another filter, so the focus stays where the agent put it.
  if (!replace) document.getElementById('main')?.focus({ preventScroll: true });
  renderPage();
}

// The phone's bottom bar holds these (the first four the role may open);
// everything else sits behind "More".
const PRIMARY = ['/', '/search', '/bookings', '/offers', '/finance'];

/** "Barış Balcı" -> "BB": the avatar of the user menu. */
function initials(name) {
  const parts = String(name || '').trim().split(/\s+/).filter(Boolean);
  return ((parts[0]?.[0] || '') + (parts.length > 1 ? parts[parts.length - 1][0] : '')).toUpperCase() || '?';
}

function renderShell() {
  const me = state.me;
  const mine = NAV.filter((n) => can(n.perm));
  const link = (n, cls) => `<a class="${cls}" href="${n.path}" data-link data-path="${n.path}">${icon(n.icon)}<span>${esc(t(n.key))}</span></a>`;
  const primary = PRIMARY.map((p) => mine.find((n) => n.path === p)).filter(Boolean).slice(0, 4);
  const rest = mine.filter((n) => !primary.includes(n));
  app.innerHTML = `
    <header class="r-top">
      <a class="r-brand" href="/" data-link aria-label="${esc(t('nav.home'))}">
        <img src="/brand/logo-wordmark.svg" alt="arabiabeds" width="132" height="30">
      </a>
      <span class="r-top-agency" title="${esc(me.agency.name)}">${esc(me.agency.name)}</span>
      <div class="r-top-right">
        <span data-top-credit></span>
        <a class="r-iconbtn" href="/support" data-link title="${esc(t('support.help'))}" aria-label="${esc(t('support.help'))}">${icon('help-circle')}</a>
        <div class="r-usermenu">
          <button type="button" class="r-userbtn" aria-expanded="false" aria-controls="r-usermenu" data-usermenu>
            <span class="r-avatar" aria-hidden="true">${esc(initials(me.user.full_name))}</span>
            <span class="r-userbtn-text"><span class="r-userbtn-name">${esc(me.user.full_name)}</span>
              <span class="r-userbtn-role">${esc(roleName(me.user.role))}</span></span>
            ${icon('chevron-down', 'r-i--sm')}
          </button>
          <div class="r-usermenu-pop" id="r-usermenu" hidden>
            <div class="r-usermenu-who">
              <strong>${esc(me.user.full_name)}</strong>
              <span class="r-muted">${esc(me.user.email || '')}</span>
              <span class="r-muted">${esc(roleName(me.user.role))} · ${esc(me.agency.name)}</span>
            </div>
            <div class="r-usermenu-row"><span>${esc(t('shell.language'))}</span>${langSwitchHTML(me.user.language)}</div>
            <a class="r-usermenu-item" href="/profile" data-link>${icon('user')}<span>${esc(t('nav.profile'))}</span></a>
            <button type="button" class="r-usermenu-item" data-logout>${icon('log-out')}<span>${esc(t('nav.signOut'))}</span></button>
          </div>
        </div>
      </div>
    </header>
    <nav class="r-nav" aria-label="${esc(t('nav.label'))}">
      <div class="r-nav-rail">${mine.map((n) => link(n, 'r-nav-link')).join('')}</div>
      <div class="r-nav-bar">${primary.map((n) => link(n, 'r-nav-link')).join('')}
        ${rest.length ? `<button type="button" class="r-nav-link r-nav-more" aria-expanded="false" aria-controls="r-more" data-more>${icon('menu')}<span>${esc(t('nav.more'))}</span></button>` : ''}
      </div>
    </nav>
    <div class="r-sheet" id="r-more" hidden data-sheet>
      <div class="r-sheet-panel" role="dialog" aria-modal="true" aria-label="${esc(t('nav.more'))}">
        <div class="r-sheet-head"><strong>${esc(t('nav.more'))}</strong>
          <button type="button" class="r-iconbtn" data-sheet-close aria-label="${esc(t('common.close'))}">${icon('x')}</button></div>
        <div class="r-sheet-links">${rest.map((n) => link(n, 'r-sheet-link')).join('')}
          <a class="r-sheet-link" href="/support" data-link>${icon('help-circle')}<span>${esc(t('support.help'))}</span></a></div>
      </div>
    </div>
    <main class="r-main" id="main" tabindex="-1"></main>`;
  // The credit left, beside the user, for whoever books on credit.
  if (can('pay_with_credit') || can('view_finance')) {
    api.credit(me.agency.id).then((c) => {
      const slot = app.querySelector('[data-top-credit]');
      if (!slot) return;
      // A root whose credit is an unlimited linked client's carries unlimited: true (figures 0).
      const low = !c.unlimited && Number(c.available) <= 0;
      const inner = `${icon('wallet', 'r-i--sm')}<span class="r-num">${esc(c.unlimited ? t('credit.unlimited') : fmtMoney(c.available, c.credit_currency))}</span>`;
      slot.innerHTML = can('view_finance')
        ? `<a class="r-topcredit${low ? ' is-low' : ''}" href="/finance" data-link title="${esc(t('credit.available'))}">${inner}</a>`
        : `<span class="r-topcredit${low ? ' is-low' : ''}" title="${esc(t('credit.available'))}">${inner}</span>`;
    }).catch(() => {});
  }
}

function setUserMenu(open) {
  const btn = app.querySelector('[data-usermenu]');
  const pop = app.querySelector('#r-usermenu');
  if (!btn || !pop) return;
  pop.hidden = !open;
  btn.setAttribute('aria-expanded', String(open));
}

function setSheet(open) {
  const sheet = app.querySelector('[data-sheet]');
  const btn = app.querySelector('[data-more]');
  if (!sheet) return;
  sheet.hidden = !open;
  btn?.setAttribute('aria-expanded', String(open));
  if (open) sheet.querySelector('.r-sheet-link')?.focus();
}

function highlightNav() {
  const active = routeFor(location.pathname);
  const here = active && (active.nav || active.path);
  const more = app.querySelector('[data-more]');
  if (more) more.classList.toggle('is-active', !!here && !!app.querySelector(`.r-sheet-link[data-path="${here}"]`));
  app.querySelectorAll('.r-nav-link[data-path], .r-sheet-link[data-path]').forEach((a) => {
    const on = active && a.dataset.path === here;
    a.classList.toggle('is-active', !!on);
    if (on) a.setAttribute('aria-current', 'page'); else a.removeAttribute('aria-current');
  });
}

/** A screen that could not load: why, and the way on. Asking again helps
    unless the server refused the request itself (not found, not allowed). */
function paintLoadError(main, e) {
  const refused = e instanceof ApiError && e.status >= 400 && e.status < 500 && e.status !== 429;
  main.innerHTML = `<section class="r-page">${errorHTML(e)}
    <div class="r-form-actions r-form-actions--start">
      ${refused ? '' : `<button type="button" class="r-btn r-btn--outline" data-reload>${icon('rotate-ccw')}<span>${esc(t('common.retry'))}</span></button>`}
      <a class="r-btn r-btn--ghost" href="/" data-link>${esc(t('nav.home'))}</a>
    </div></section>`;
  main.querySelector('[data-reload]')?.addEventListener('click', renderPage);
}

async function renderPage() {
  const seq = ++renderSeq;
  runLeaveHooks();
  const main = document.getElementById('main');
  highlightNav();
  const route = routeFor(location.pathname);
  if (!route) { navigate('/', { replace: true }); return; }
  if (!can(route.perm)) {
    main.innerHTML = `<section class="r-page"><div class="r-card r-empty">${icon('lock', 'r-i--xl')}
      <h1>${esc(t('denied.title'))}</h1><p>${esc(t('denied.body'))}</p>
      <a class="r-btn r-btn--outline" href="/" data-link>${esc(t('nav.home'))}</a></div></section>`;
    return;
  }
  main.innerHTML = loadingHTML();
  const ctx = {
    main,
    me: state.me,
    can,
    navigate,
    // A page checks alive() after every await: a slow answer for a screen the
    // user already left must not paint over the one they are on.
    alive: () => seq === renderSeq,
    setMe: (me) => applyMe(me),
    onLeave: (fn) => { if (seq === renderSeq) leaveHooks.push(fn); },
  };
  let title = '';
  try {
    // A page may answer its own title (a hotel's name); else the nav label.
    title = await route.page.render(ctx);
  } catch (e) {
    if (ctx.alive()) paintLoadError(main, e);
  }
  if (ctx.alive()) document.title = `${typeof title === 'string' && title ? title : t(route.key)} · ${t('app.title')}`;
}

/** Re-renders everything after `me` changed -- the language most of all,
    which every string on screen depends on. No reload. */
async function applyMe(me) {
  const langChanged = !state.me || state.me.user.language !== me.user.language;
  state.me = me;
  setDefaultNationality(me.agency.country_code);
  if (langChanged) {
    await setLang(me.user.language);
    storeLang(me.user.language);
  }
  renderShell();
  await renderPage();
}

app.addEventListener('click', async (e) => {
  const menuBtn = e.target.closest('[data-usermenu]');
  if (menuBtn) { setUserMenu(menuBtn.getAttribute('aria-expanded') !== 'true'); return; }
  if (!e.target.closest('.r-usermenu')) setUserMenu(false);
  if (e.target.closest('[data-more]')) { setSheet(true); return; }
  if (e.target.closest('[data-sheet-close]') || e.target.matches('[data-sheet]')) { setSheet(false); return; }
  const link = e.target.closest('a[data-link]');
  if (link) { setUserMenu(false); setSheet(false); }
  if (link && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.button === 0) {
    e.preventDefault();
    if (link.getAttribute('href') !== location.pathname + location.search) navigate(link.getAttribute('href'));
    return;
  }
  const langBtn = e.target.closest('.r-lang-btn');
  if (langBtn && state.me && langBtn.dataset.lang !== state.me.user.language) {
    langBtn.disabled = true;
    try {
      await applyMe(await api.updateMe({ language: langBtn.dataset.lang }));
    } catch (err) {
      document.getElementById('main').insertAdjacentHTML('afterbegin', errorHTML(err));
      langBtn.disabled = false;
    }
    return;
  }
  if (e.target.closest('[data-logout]')) {
    try { await api.logout(); } finally { location.assign('/login'); }
  }
});

document.addEventListener('keydown', (e) => {
  if (e.key !== 'Escape') return;
  const pop = app.querySelector('#r-usermenu');
  if (pop && !pop.hidden) { setUserMenu(false); app.querySelector('[data-usermenu]')?.focus(); }
  const sheet = app.querySelector('[data-sheet]');
  if (sheet && !sheet.hidden) { setSheet(false); app.querySelector('[data-more]')?.focus(); }
});

window.addEventListener('popstate', () => { if (state.me) renderPage(); });

async function boot() {
  // /me leaves at once, alongside the dictionary fetch; it is still read only
  // after the dictionary, so even a failed /me can be explained in words. The
  // no-op catch only marks it handled until then -- the try below sees it.
  const mePromise = api.me();
  mePromise.catch(() => {});
  await setLang(preferredLang());
  app.innerHTML = loadingHTML();
  try {
    await applyMe(await mePromise);
  } catch (e) {
    if (e.status === 401) return; // core.js is already redirecting to /login
    app.innerHTML = `<div class="r-page r-boot-fail">${errorHTML(e)}
      <button type="button" class="r-btn r-btn--outline" id="retry">${icon('rotate-ccw')}<span>${esc(t('common.retry'))}</span></button></div>`;
    document.getElementById('retry').addEventListener('click', boot);
  }
}

boot();
