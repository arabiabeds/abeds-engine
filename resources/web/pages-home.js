/* ============================================================================
   pages-home.js — /, where a portal session starts
   ----------------------------------------------------------------------------
   What waits for an operator, the search form, the last searches of this
   account, and the newest bookings. Every section loads on its own: none blocks
   the form, and a failure stays in its own section with a Retry.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtNumber, fmtMoney, fmtDateRange, fmtRelative, sectionHead, pageHead, skeletonLines,
  emptyState, statusPill, loadFailure, mayOpen,
} from './core.js';
import { navigate, replaceQuery } from './router.js';
import {
  defaultState, stateFromQuery, queryFromState, searchFormMarkup, mountSearchForm, recentSearchesHTML,
} from './searchform.js';

export async function pageHome(ctx) {
  const state = Object.keys(ctx.query).length ? stateFromQuery(ctx.query) : defaultState();
  const operator = mayOpen('admin-backoffice'); // the server's screen list, never the role
  const recent = recentSearchesHTML();

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      <div>
        ${pageHead('Search')}
        ${operator ? attentionHTML() : ''}
      </div>

      <div id="home-form" class="ab-searchcard">${searchFormMarkup(state, { variant: 'card' })}</div>

      ${recent ? `<section data-recent-searches>${sectionHead('Recent searches')}${recent}</section>` : ''}

      <section>
        ${sectionHead('Recent bookings', '<a class="ab-plainlink ab-caption" href="/bookings">See all bookings</a>')}
        <div id="home-recent"></div>
      </section>
    </div>`;

  mountSearchForm($('#home-form', ctx.view), state, {
    onSubmit: (next) => {
      const query = queryFromState({ ...next, sort: state.sort });
      // Kept on this history entry too, so Back returns to the form as it was sent.
      replaceQuery(query);
      navigate(`/search${query}`);
    },
  });

  if (operator) {
    mountFind(ctx);
    loadAttention(ctx);
  }
  loadRecent(ctx);
}

/* ==========================================================================
   Needs attention (operators)
   ========================================================================== */

const backoffice = (tab, rest = '') => `/admin/backoffice?tab=${tab}${rest}`;
const total = (res) => Number(res && res.total) || 0;

/* One read per source; a source may feed several counts. Each status is the one
   its back-office tab opens on, so a count and the list behind it agree. The
   exception is the missing HCN: the bookings list has no such filter, so that
   link opens the confirmed bookings, where each row says "No HCN". */
const SOURCES = [
  {
    name: 'bookings',
    load: () => api.backoffice.stats(),
    counts: (s) => [
      [s.pending_bookings, 'pending booking', 'pending bookings', backoffice('bookings', '&status=PENDING')],
      [s.unassigned_hcn_bookings, 'booking without HCN', 'bookings without HCN', backoffice('bookings', '&status=CONFIRMED')],
    ],
  },
  {
    name: 'price disputes',
    load: () => api.backoffice.priceDisputes({ status: 'open', limit: 1 }),
    counts: (r) => [[total(r), 'price dispute', 'price disputes', backoffice('disputes')]],
  },
  {
    name: 'change requests',
    load: () => api.backoffice.changeRequests({ status: 'in_progress', limit: 1 }),
    counts: (r) => [[total(r), 'change request', 'change requests', backoffice('change-requests')]],
  },
  {
    name: 'amendments',
    load: () => api.backoffice.bookingChanges({ status: 'attention', limit: 1 }),
    counts: (r) => [[total(r), 'amendment', 'amendments', backoffice('amendments')]],
  },
  {
    name: 'room cancellations',
    load: () => api.backoffice.roomCancellations({ status: 'attention', limit: 1 }),
    counts: (r) => [[total(r), 'room cancellation', 'room cancellations', backoffice('room-cancellations')]],
  },
  {
    name: 'partner pushes',
    load: () => api.backoffice.webhookDeliveries({ status: 'failed', limit: 1 }),
    counts: (r) => [[total(r), 'failed push', 'failed pushes', backoffice('push')]],
  },
];

function attentionHTML() {
  return `<section class="ab-attn" aria-labelledby="home-attn-h">
    <div class="ab-attn-main">
      <h2 class="ab-attn-title" id="home-attn-h">Needs attention</h2>
      <div id="home-attn" aria-live="polite">${skeletonLines(1, ['60%'])}</div>
    </div>
    <form class="ab-attn-find" id="home-find" novalidate>
      <label class="ab-visually-hidden" for="home-find-id">Itinerary ID</label>
      <div class="ab-inputwrap ab-grow">
        ${icon('hash')}
        <input class="ab-input ab-mono" id="home-find-id" type="search" autocomplete="off" spellcheck="false" placeholder="Itinerary ID">
      </div>
      <button type="submit" class="ab-btn ab-btn--brand"><span>Open</span></button>
    </form>
  </section>`;
}

function mountFind(ctx) {
  const input = $('#home-find-id', ctx.view);
  $('#home-find', ctx.view).addEventListener('submit', (e) => {
    e.preventDefault();
    const id = input.value.trim();
    if (id) navigate(`/admin/backoffice?itinerary=${encodeURIComponent(id)}`);
    else input.focus();
  });
}

async function loadAttention(ctx) {
  const answers = await Promise.allSettled(SOURCES.map((s) => s.load()));
  const host = $('#home-attn', ctx.view);
  if (ctx.isStale() || !host) return;

  const waiting = answers.flatMap((a, i) => (a.status === 'fulfilled' ? SOURCES[i].counts(a.value || {}) : [])).filter(([n]) => n > 0);
  const failed = SOURCES.filter((_, i) => answers[i].status === 'rejected').map((s) => s.name);

  const links = waiting
    .map(([n, one, many, href]) => `<li><a class="ab-attn-link" href="${esc(href)}"><strong class="ab-num">${fmtNumber(n)}</strong> ${esc(n === 1 ? one : many)}</a></li>`)
    .join('');
  host.innerHTML = `
    ${links ? `<ul class="ab-attn-list">${links}</ul>` : ''}
    ${!links && !failed.length ? `<p class="ab-body-sm">${icon('check-circle', 'ab-i--sm')} Nothing is waiting.</p>` : ''}
    ${failed.length ? `<p class="ab-body-sm ab-warning">Could not check ${esc(failed.join(', '))}. <button type="button" class="ab-textbtn" data-retry>Retry</button></p>` : ''}`;
  const retry = $('[data-retry]', host);
  if (retry) {
    retry.addEventListener('click', () => {
      host.innerHTML = skeletonLines(1, ['60%']);
      loadAttention(ctx);
    });
  }
}

/* ==========================================================================
   Recent bookings
   ========================================================================== */

async function loadRecent(ctx) {
  const host = $('#home-recent', ctx.view);
  if (!host) return;
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '86%', '92%', '70%'])}</div>`;
  try {
    const res = await api.bookings({ limit: 5, sort: 'created_desc' });
    if (ctx.isStale()) return;
    const list = res.bookings || [];
    if (!list.length) {
      host.innerHTML = emptyState({
        icon: 'receipt',
        title: 'No bookings yet',
        body: 'Bookings from every client and agency appear here, newest first.',
      });
      return;
    }
    // A table from 900px, one tappable row per booking below it (app.css .ab-bk-*).
    host.innerHTML = `
      <div class="ab-card ab-bk-table"><div class="ab-tablewrap"><table class="ab-table">
        <thead><tr>
          <th scope="col">Itinerary</th><th scope="col">Guest</th><th scope="col">Property</th>
          <th scope="col">Stay</th><th scope="col">Status</th><th scope="col" class="ab-num">Total</th>
        </tr></thead>
        <tbody>${list.map(recentRow).join('')}</tbody>
      </table></div></div>
      <ul class="ab-card ab-bk-cards ab-bklist">${list.map(recentItem).join('')}</ul>`;
    // Whole-row click is a convenience; the itinerary link is the real control.
    $$('tr[data-href]', host).forEach((tr) => {
      tr.addEventListener('click', (e) => {
        if (!e.target.closest('a')) navigate(tr.dataset.href);
      });
    });
  } catch (err) {
    if (ctx.isStale()) return;
    host.innerHTML = loadFailure('Could not load recent bookings.', err);
    $('[data-retry]', host).addEventListener('click', () => loadRecent(ctx));
  }
}

/** What one booking shows, escaped once for both layouts. */
function bookingFacts(b) {
  const guest = b.guest || {};
  return {
    href: esc(`/bookings/${encodeURIComponent(b.itinerary_id)}`),
    itinerary: esc(b.itinerary_id),
    created: esc(fmtRelative(b.created_at)),
    guest: esc([guest.first_name, guest.last_name].filter(Boolean).join(' ') || '—'),
    property: esc(b.property_name || b.property_id),
    supplier: esc(b.supplier_code || ''),
    stay: esc(fmtDateRange(b.checkin_date, b.checkout_date)),
    total: esc(fmtMoney(b.total_amount, b.currency)),
  };
}

function recentRow(b) {
  const f = bookingFacts(b);
  return `<tr class="is-clickable" data-href="${f.href}">
    <td><a class="ab-plainlink ab-mono" href="${f.href}">${f.itinerary}</a><br><span class="ab-caption">${f.created}</span></td>
    <td>${f.guest}</td>
    <td><span class="ab-td-strong">${f.property}</span>${f.supplier ? `<br><span class="ab-caption">${f.supplier}</span>` : ''}</td>
    <td class="ab-nowrap">${f.stay}</td>
    <td>${statusPill(b.status)}</td>
    <td class="ab-num">${f.total}</td>
  </tr>`;
}

function recentItem(b) {
  const f = bookingFacts(b);
  return `<li><a class="ab-bkitem" href="${f.href}">
    <span class="ab-bkitem-top"><span class="ab-bkitem-name">${f.property}</span>${statusPill(b.status)}</span>
    <span class="ab-bkitem-sub"><span>${f.guest} · ${f.stay}</span><span class="ab-num ab-strong">${f.total}</span></span>
    <span class="ab-caption"><span class="ab-mono">${f.itinerary}</span> · ${f.created}</span>
  </a></li>`;
}
