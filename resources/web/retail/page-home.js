/* Home: a greeting over the hotel search (for a role that may search), then
   what an agent needs next -- the stays starting soon, the searches they ran
   lately and the credit left. Everything below the search is filled in after
   the page is up and simply stays out when its call fails. */

import { t } from './i18n.js';
import { api, esc, icon, fmtMoney, fmtMoney2, fmtDay, fmtNumber, bookingStatusPill, isoDay } from './core.js';
import { parseParams, searchFormHTML, wireSearchForm, summaryText, toQuery, recentSearches } from './search-ui.js';
import { submitSearch } from './page-search.js';
import { apiBookingsAvailable, apiBadgeHTML, apiStatusHTML, channelURL } from './api-channel.js';

const UPCOMING = 5;

/** "Good morning" / "Good afternoon" / "Good evening" by the agent's clock. */
function greetingKey() {
  const h = new Date().getHours();
  return h < 12 ? 'home.morning' : h < 18 ? 'home.afternoon' : 'home.evening';
}

export async function render(ctx) {
  const { me, can } = ctx;
  const searching = can('search');
  const seesBookings = can(['view_all_bookings', 'view_own_bookings']);
  const seesCredit = can('pay_with_credit') || can('view_finance');
  const first = String(me.user.full_name || '').trim().split(/\s+/)[0] || me.user.full_name;
  // The API bookings block, only for a principal who may see them; '' for
  // everyone else, so their home is exactly what it always was.
  const apiSlot = apiBookingsAvailable(me) ? apiCardHTML() : '';

  ctx.main.innerHTML = `<section class="r-home">
    <div class="r-hero">
      <div class="r-hero-art" aria-hidden="true"></div>
      <div class="r-hero-inner">
        <p class="r-hero-hello">${esc(t(greetingKey(), { name: first }))}</p>
        <h1 class="r-hero-title">${esc(searching ? t('home.heroTitle') : t('home.heroTitleNoSearch'))}</h1>
        ${searching ? searchFormHTML(parseParams('')) : ''}
      </div>
    </div>
    <div class="r-home-body">
      ${seesBookings ? `<section class="r-card r-home-card r-home-upcoming" aria-labelledby="h-up">
        <div class="r-card-head"><h2 class="r-home-h" id="h-up">${esc(t('home.upcoming'))}</h2>
          <a class="r-link" href="/bookings" data-link>${esc(t('home.allBookings'))}</a></div>
        <div data-upcoming><div class="r-loading r-loading--inline"><span class="r-spinner" aria-hidden="true"></span></div></div>
      </section>` : ''}
      <div class="r-home-side">
        ${seesCredit ? `<section class="r-card r-home-card" aria-labelledby="h-credit" data-credit-card hidden>
          <h2 class="r-home-h" id="h-credit">${esc(t('credit.available'))}</h2>
          <div data-credit></div>
        </section>` : ''}
        ${searching ? `<section class="r-card r-home-card" aria-labelledby="h-recent" data-recent-card hidden>
          <h2 class="r-home-h" id="h-recent">${esc(t('home.recent'))}</h2>
          <ul class="r-recent" data-recent></ul>
        </section>` : ''}
      </div>${apiSlot}
    </div>
  </section>`;

  const form = ctx.main.querySelector('[data-search-form]');
  if (form) wireSearchForm(form, (p) => submitSearch(ctx, p));

  if (searching) paintRecent(ctx);
  if (seesBookings) paintUpcoming(ctx);
  if (apiSlot) paintAPI(ctx);
  if (seesCredit) {
    api.credit(me.agency.id).then((c) => {
      const card = ctx.alive() && ctx.main.querySelector('[data-credit-card]');
      if (!card) return;
      card.querySelector('[data-credit]').innerHTML = creditHTML(c, can('view_finance'));
      card.hidden = false;
    }).catch(() => {});
  }
}

function paintRecent(ctx) {
  const card = ctx.main.querySelector('[data-recent-card]');
  const list = recentSearches();
  if (!card || !list.length) return;
  card.querySelector('[data-recent]').innerHTML = list.map((p) => `<li>
    <a class="r-recent-item" href="/search?${esc(toQuery(p))}" data-link>
      ${icon(p.pid ? 'building' : 'map-pin')}
      <span><strong>${esc(p.d || t('map.area'))}</strong>
        <small class="r-num">${esc(summaryText({ ...p, d: '' }))}</small></span>
    </a></li>`).join('');
  card.hidden = false;
}

async function paintUpcoming(ctx) {
  const slot = ctx.main.querySelector('[data-upcoming]');
  const today = new Date();
  const iso = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
  let rows = [];
  try {
    // Soonest first from the server: the list's default order is by booking
    // date, whose first page can miss tomorrow's guest.
    const data = await api.bookings({ from: iso, sort: 'checkin_asc', limit: 50, offset: 0 });
    rows = (data.bookings || []).filter((b) => b.status !== 'cancelled' && b.status !== 'failed').slice(0, UPCOMING);
  } catch {
    if (ctx.alive()) slot.closest('section').hidden = true;
    return;
  }
  if (!ctx.alive()) return;
  if (!rows.length) {
    slot.innerHTML = `<div class="r-home-empty">${icon('calendar-check', 'r-i--lg')}
      <p>${esc(t('home.noUpcoming'))}</p></div>`;
    return;
  }
  slot.innerHTML = `<ul class="r-upcoming">${rows.map((b) => {
    const d = new Date(`${b.checkin}T00:00:00`);
    const guest = [b.guest_first_name, b.guest_last_name].filter(Boolean).join(' ');
    return `<li><a class="r-upcoming-item" href="/bookings/${esc(b.id)}" data-link>
      <span class="r-upcoming-date r-num" aria-hidden="true"><strong>${String(d.getDate()).padStart(2, '0')}</strong>
        <small>${esc(t(`cal.m${d.getMonth() + 1}`).slice(0, 3))}</small></span>
      <span class="r-upcoming-main"><strong class="r-break">${esc(b.hotel_name || '')}</strong>
        <small class="r-muted">${esc(guest)}${guest ? ' · ' : ''}<span class="r-num">${esc(fmtDay(b.checkin))}</span> · ${
          esc(t(b.nights === 1 ? 'search.night' : 'search.nights', { n: fmtNumber(b.nights || 0) }))}</small></span>
      ${bookingStatusPill(b.status, b.confirming)}
    </a></li>`;
  }).join('')}</ul>`;
}

/** The credit card: what is left, a meter of what is in use, the limit. */
function creditHTML(c, link) {
  if (c.unlimited) {
    return `<p class="r-home-credit">${esc(t('credit.unlimited'))}</p>
    ${link ? `<a class="r-link" href="/finance" data-link>${esc(t('home.openFinance'))}</a>` : ''}`;
  }
  const limit = Number(c.credit_limit) || 0;
  const used = Math.max(0, Number(c.outstanding) || 0);
  const pct = limit > 0 ? Math.min(100, Math.round((used / limit) * 100)) : 0;
  const low = Number(c.available) <= 0;
  return `<p class="r-home-credit r-num${low ? ' is-low' : ''}">${esc(fmtMoney(c.available, c.credit_currency))}</p>
    ${limit > 0 ? `<div class="r-meter${low ? ' is-low' : ''}" role="img" aria-label="${esc(t('finance.usedPct', { pct }))}"><span style="width:${pct}%"></span></div>
    <p class="r-hint r-num">${esc(t('finance.limit'))}: ${esc(fmtMoney(limit, c.credit_currency))}</p>` : ''}
    ${link ? `<a class="r-link" href="/finance" data-link>${esc(t('home.openFinance'))}</a>` : ''}`;
}

// ---------------------------------------------------------------------------
// API bookings (contract §4.13 "API bookings")
// ---------------------------------------------------------------------------

/** The API bookings card: filled by paintAPI, hidden when its call fails. */
function apiCardHTML() {
  return `
      <section class="r-card r-home-card r-home-api" aria-labelledby="h-api" data-api-home>
        <div class="r-card-head"><h2 class="r-home-h r-home-api-h" id="h-api"><span>${esc(t('apiBookings.homeTitle'))}</span>${apiBadgeHTML()}</h2>
          <a class="r-link" href="${esc(channelURL('api'))}" data-link>${esc(t('apiBookings.homeAll'))}</a></div>
        <div data-api-body><div class="r-loading r-loading--inline"><span class="r-spinner" aria-hidden="true"></span></div></div>
      </section>`;
}

/** The API channel's stays from today on (by check-in, the period the
    "Check-ins coming up" card uses too): counts, what is still booked per
    currency (the API price, to the cent) and the next five check-ins. */
async function paintAPI(ctx) {
  const card = ctx.main.querySelector('[data-api-home]');
  const today = isoDay(new Date());
  let s;
  try {
    s = await api.apiBookingsSummary({ from: today, by: 'checkin' });
  } catch {
    if (ctx.alive() && card) card.hidden = true;
    return;
  }
  if (!ctx.alive() || !card) return;
  const body = card.querySelector('[data-api-body]');
  if (!s.has_live_key) {
    body.innerHTML = `<div class="r-home-empty" data-api-empty="testKey">${icon('key', 'r-i--lg')}
      <p><strong>${esc(t('apiBookings.testKey'))}</strong></p><p>${esc(t('apiBookings.testKeyHint'))}</p></div>`;
    return;
  }
  const totals = (s.totals || []).filter((x) => x && x.currency);
  const upcoming = s.upcoming || [];
  const kpi = (key, n) => `<div><dt>${esc(t(key))}</dt><dd class="r-num">${esc(fmtNumber(n || 0))}</dd></div>`;
  body.innerHTML = `<div class="r-home-api-grid">
    <div class="r-stack">
      <p class="r-hint r-num">${esc(t('apiBookings.homePeriod', { from: fmtDay(today) }))}</p>
      <dl class="r-kpis r-kpis--4">
        ${kpi('reports.bookings', s.bookings)}${kpi('reports.confirmed', s.confirmed)}${kpi('reports.onRequest', s.on_request)}${kpi('reports.cancelled', s.cancelled)}
      </dl>
      <div class="r-home-api-owed">
        <p class="r-label">${esc(t('apiBookings.owed'))}</p>
        ${totals.length ? `<ul class="r-home-api-totals" data-api-totals>${totals.map((x) => `<li class="r-num"><strong>${esc(fmtMoney2(x.active_total, x.currency))}</strong></li>`).join('')}</ul>`
          : `<p class="r-muted r-num" data-api-totals>—</p>`}
        <p class="r-hint">${esc(t('apiBookings.owedHint'))}</p>
      </div>
    </div>
    <div class="r-stack">
      <p class="r-label">${esc(t('apiBookings.homeUpcoming'))}</p>
      ${upcoming.length ? `<ul class="r-upcoming" data-api-upcoming>${upcoming.map(apiUpcomingHTML).join('')}</ul>`
        : `<div class="r-home-empty">${icon('calendar-check', 'r-i--lg')}<p>${esc(t('apiBookings.homeNoUpcoming'))}</p></div>`}
    </div>
  </div>`;
}

function apiUpcomingHTML(b) {
  const d = new Date(`${b.checkin}T00:00:00`);
  const guest = [b.guest_first_name, b.guest_last_name].filter(Boolean).join(' ');
  return `<li><a class="r-upcoming-item" href="/api-bookings/${esc(encodeURIComponent(b.itinerary_id))}" data-link>
      <span class="r-upcoming-date r-num" aria-hidden="true"><strong>${String(d.getDate()).padStart(2, '0')}</strong>
        <small>${esc(t(`cal.m${d.getMonth() + 1}`).slice(0, 3))}</small></span>
      <span class="r-upcoming-main"><strong class="r-break">${esc(b.hotel_name || '')}</strong>
        <small class="r-muted r-break"><span class="r-mono">${esc(b.itinerary_id)}</span>${guest ? ` · ${esc(guest)}` : ''} · <span class="r-num">${esc(fmtDay(b.checkin))}</span> · ${
          esc(t(b.nights === 1 ? 'search.night' : 'search.nights', { n: fmtNumber(b.nights || 0) }))}</small></span>
      <span class="r-cell-pills">${apiStatusHTML(b)}</span>
    </a></li>`;
}
