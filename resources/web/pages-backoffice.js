/* ============================================================================
   pages-backoffice.js — Operator Back-Office & Booking Operations Hub
   ----------------------------------------------------------------------------
   Route: /admin/backoffice (operator only). The screen is three modules:

     pages-backoffice.js          this entry: the tab strip, the Overview, the
                                  Bookings Explorer, Messaging, Webhooks,
                                  Price Disputes and Change Requests tabs,
                                  plus the helpers the other two share —
                                  the supplier capability matrix
                                  (CAPABILITY_DEFINITIONS) and the FX helpers
     pages-backoffice-drawer.js   the Booking Inspector / Ops drawer
     pages-backoffice-modals.js   the rebook, add-line and line-HCN modals
     pages-backoffice-rooms.js    partial cancellation: the drawer's Rooms
                                  card and Cancel rooms dialog, the Room
                                  Cancellations tab and its settle dialog

   The two siblings import their shared helpers back from this module. That
   cycle is safe: every cross-module reference is read inside a function body,
   never while a module is evaluating. All three load lazily with this entry.

   Features are rendered and executed according to the booking's supplier
   capabilities (Expedia, Juniper, ...), resolved by resolveSupplierCaps().
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtNumber, fmtMoney, fmtDateRange, fmtDateTime, nightsBetween, humanize,
  sectionHead, pageHead, skeletonLines, emptyState, errorState, alertStrip, statusPill, openOverlay,
  toast, MSG_CATEGORIES, jsonView, repaintNav, partySize, bookingAdults, bookingChildrenAges,
} from './core.js';
import { navigate, replaceQuery } from './router.js';
import { openBookingDrawer } from './pages-backoffice-drawer.js';
import { renderRoomCancellationsTab } from './pages-backoffice-rooms.js';

// Cache for supplier capability matrices
let suppliersCache = null;

async function loadSuppliersMatrix() {
  if (suppliersCache) return suppliersCache;
  try {
    const res = await api.admin.suppliers();
    suppliersCache = res.suppliers || [];
    return suppliersCache;
  } catch (err) {
    console.warn('Failed to load supplier capabilities matrix', err);
    suppliersCache = [];
    return [];
  }
}

// The nine capability keys own_portal.suppliers.capabilities carries
// (migrations/0013_supplier_capabilities.sql). This is the frontend twin of
// Go's internal/capability.Known -- go test ./internal/capability/... asserts
// the two lists are identical, so this cannot silently drift out of sync with
// the backend's enforcement in internal/booking.Service.requireCapability.
const CAPABILITY_DEFINITIONS = [
  'hotel_messaging',
  'property_notifications',
  'price_hold_quote',
  'cancel_penalty_quote',
  'webhook_telemetry',
  'webhook_simulation',
  'hcn_management',
  'guest_editing',
  'partial_cancellation',
];

/** A capability object with every key false -- the fail-closed default. */
function noCapabilities() {
  const caps = {};
  for (const key of CAPABILITY_DEFINITIONS) caps[key] = false;
  return caps;
}

/**
 * Resolves a supplier code to its capability matrix.
 *
 * Fails closed: a supplier this panel cannot identify -- no code at all, or a
 * code absent from the GET /api/v1/admin/suppliers matrix -- gets every
 * capability-gated control HIDDEN, never the full set. Defaulting an unknown
 * code to a known supplier (or matching on a loose name substring) would let
 * a booking with no supplier attribution inherit that supplier's full
 * capabilities, which makes the gating pointless.
 */
export function resolveSupplierCaps(supplierCode, suppliers) {
  const list = suppliers || suppliersCache || [];
  const str = String(supplierCode || '').toLowerCase().trim();
  const found = str
    ? list.find((s) =>
        (s.code && s.code.toLowerCase() === str) ||
        String(s.id) === str ||
        (s.name && s.name.toLowerCase() === str)
      )
    : null;

  if (!found) {
    return {
      supplier: { name: str ? `Unknown supplier (${str})` : 'Unknown supplier', id: null, code: str || null },
      capabilities: noCapabilities(),
    };
  }

  return {
    supplier: found,
    capabilities: { ...noCapabilities(), ...(found.capabilities || {}) },
  };
}

/* ----------------------------------------------------------------------------
   Exchange rates
   ----------------------------------------------------------------------------
   Rates come from GET /api/v1/fx-rates (own_portal.fx_rates), never from a
   table in this file, so the preview an operator sees and the amount the
   server writes are converted by the same rates.

   Every conversion returns null rather than a guess when the rate is missing:
   a plausible wrong number is indistinguishable from the right one once it is
   on screen or in the ledger.
   -------------------------------------------------------------------------- */

let fxRatesCache = null;

export async function loadFXRates() {
  if (fxRatesCache) return fxRatesCache;
  try {
    const res = await api.fxRates();
    fxRatesCache = { base: res.base || 'USD', rates: res.rates || {} };
    return fxRatesCache;
  } catch (err) {
    // A failure is not cached: with no rates every currency reads as unknown
    // and every cost form is disabled, so a permanent cache would keep the
    // back-office read-only until a reload. The next call retries.
    console.warn('Failed to load exchange rates', err);
    return { base: 'USD', rates: {} };
  }
}

/** Rate per 1 USD for a currency code, or null when it is not configured. */
function fxRate(currency) {
  if (!fxRatesCache) return null;
  const code = String(currency || '').toUpperCase().trim();
  const rate = fxRatesCache.rates[code];
  return (typeof rate === 'number' && rate > 0) ? rate : null;
}

/** True when both the rate table is loaded and this currency is in it. */
export function fxKnown(currency) {
  return fxRate(currency) !== null;
}

/** Converts between two currencies, or null when either side has no rate. */
export function convertAmount(amount, from, to) {
  const num = parseFloat(amount);
  if (!Number.isFinite(num)) return null;
  const fromCode = String(from || '').toUpperCase().trim();
  const toCode = String(to || '').toUpperCase().trim();
  const fromRate = fxRate(fromCode);
  const toRate = fxRate(toCode);
  if (fromRate === null || toRate === null) return null;
  if (fromCode === toCode) return num;
  return Math.round((num / fromRate) * toRate * 100) / 100;
}

/** Live preview of an amount in the base currency, or null if unconvertible. */
export function calcPreviewSAR(amount, currency) {
  return convertAmount(amount, currency, 'SAR');
}

/** Renders a converted amount, or an em dash when no rate is configured. */
export function fmtConverted(amount, from, to) {
  const converted = convertAmount(amount, from, to);
  return converted === null ? '—' : fmtMoney(converted, to);
}

/* ==========================================================================
   Main Page Entry Point: /admin/backoffice
   ========================================================================== */

export async function pageAdminBackoffice(ctx) {
  const [suppliers] = await Promise.all([loadSuppliersMatrix(), loadFXRates()]);
  const q = ctx.query;
  const currentTab = q.tab || 'overview';
  const initialItin = q.itinerary || '';

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${pageHead('Booking back-office', {
        lead: 'Cross-tenant booking management, HCN assignments, penalty calculations, hotel messaging and push telemetry.',
        actions: `<a class="ab-btn ab-btn--outline" href="/admin/suppliers">${icon('sliders')}<span>Supplier Config</span></a>
          <button type="button" class="ab-btn ab-btn--brand" id="bo-refresh-btn">${icon('rotate-ccw')}<span>Refresh</span></button>`,
      })}

      <!-- Navigation Segment Tabs -->
      <div class="ab-seg" role="tablist" aria-label="Back-Office Sections" id="bo-tabs">
        <button type="button" role="tab" data-tab="overview" class="${currentTab === 'overview' ? 'is-active' : ''}" aria-selected="${currentTab === 'overview'}">
          ${icon('activity', 'ab-i--sm')}<span>Overview &amp; Metrics</span>
        </button>
        <button type="button" role="tab" data-tab="bookings" class="${currentTab === 'bookings' ? 'is-active' : ''}" aria-selected="${currentTab === 'bookings'}">
          ${icon('receipt', 'ab-i--sm')}<span>Bookings Explorer</span>
        </button>
        <button type="button" role="tab" data-tab="messages" class="${currentTab === 'messages' ? 'is-active' : ''}" aria-selected="${currentTab === 'messages'}">
          ${icon('message-square', 'ab-i--sm')}<span>Hotel Messaging Hub</span>
        </button>
        <button type="button" role="tab" data-tab="webhooks" class="${currentTab === 'webhooks' ? 'is-active' : ''}" aria-selected="${currentTab === 'webhooks'}">
          ${icon('bell', 'ab-i--sm')}<span>Webhook &amp; HCN Telemetry</span>
        </button>
        <button type="button" role="tab" data-tab="disputes" class="${currentTab === 'disputes' ? 'is-active' : ''}" aria-selected="${currentTab === 'disputes'}">
          ${icon('alert-triangle', 'ab-i--sm')}<span>Price Disputes</span>
        </button>
        <button type="button" role="tab" data-tab="amendments" class="${currentTab === 'amendments' ? 'is-active' : ''}" aria-selected="${currentTab === 'amendments'}">
          ${icon('shuffle', 'ab-i--sm')}<span>Amendments</span>
        </button>
        <button type="button" role="tab" data-tab="change-requests" class="${currentTab === 'change-requests' ? 'is-active' : ''}" aria-selected="${currentTab === 'change-requests'}">
          ${icon('pencil', 'ab-i--sm')}<span>Change Requests</span>
        </button>
        <button type="button" role="tab" data-tab="room-cancellations" class="${currentTab === 'room-cancellations' ? 'is-active' : ''}" aria-selected="${currentTab === 'room-cancellations'}">
          ${icon('x-circle', 'ab-i--sm')}<span>Room Cancellations</span>
        </button>
        <button type="button" role="tab" data-tab="push" class="${currentTab === 'push' ? 'is-active' : ''}" aria-selected="${currentTab === 'push'}">
          ${icon('send', 'ab-i--sm')}<span>Partner Push</span>
        </button>
      </div>

      <!-- Tab Content Mount Point -->
      <div id="bo-tab-content"></div>
    </div>`;

  // Tab switching logic
  $$('#bo-tabs button[data-tab]', ctx.view).forEach((btn) => {
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      const tab = btn.dataset.tab;
      $$('#bo-tabs button', ctx.view).forEach((b) => {
        const on = b === btn;
        b.classList.toggle('is-active', on);
        b.setAttribute('aria-selected', String(on));
      });
      replaceQuery(`?tab=${encodeURIComponent(tab)}${q.itinerary ? `&itinerary=${encodeURIComponent(q.itinerary)}` : ''}`);
      repaintNav();
      renderTab(tab, ctx, suppliers);
    });
  });

  $('#bo-refresh-btn', ctx.view).addEventListener('click', async () => {
    suppliersCache = null;
    await loadSuppliersMatrix();
    toast('Back-Office metrics refreshed', 'info');
    renderTab(currentTab, ctx, suppliers);
  });

  // Render the active tab
  await renderTab(currentTab, ctx, suppliers);

  // If deep-linked to an itinerary, open the inspector drawer immediately
  if (initialItin) {
    openBookingDrawer(initialItin, suppliers);
  }
}

async function renderTab(tab, ctx, suppliers) {
  const mount = $('#bo-tab-content', ctx.view);
  if (!mount) return;

  switch (tab) {
    case 'overview':
      await renderOverviewTab(mount, ctx, suppliers);
      break;
    case 'bookings':
      await renderBookingsTab(mount, ctx, suppliers);
      break;
    case 'messages':
      await renderMessagesTab(mount, ctx, suppliers);
      break;
    case 'webhooks':
      await renderWebhooksTab(mount, ctx, suppliers);
      break;
    case 'disputes':
      await renderDisputesTab(mount, suppliers);
      break;
    case 'amendments':
      await renderAmendmentsTab(mount, suppliers);
      break;
    case 'change-requests':
      await renderChangeRequestsTab(mount, suppliers);
      break;
    case 'room-cancellations':
      await renderRoomCancellationsTab(mount, suppliers);
      break;
    case 'push':
      await renderPushTab(mount, suppliers);
      break;
    default:
      await renderOverviewTab(mount, ctx, suppliers);
  }
}

/* ==========================================================================
   1. Overview & Metrics Tab
   ========================================================================== */

async function renderOverviewTab(mount, ctx, suppliers) {
  mount.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '80%', '90%', '60%'])}</div>`;

  try {
    const stats = await api.backoffice.stats();

    const total = stats.total_bookings || 0;
    const confirmed = stats.confirmed_bookings || 0;
    const cancelled = stats.cancelled_bookings || 0;
    const pending = stats.pending_bookings || 0;
    const unassignedHCN = stats.unassigned_hcn_bookings || 0;
    const webhooks24h = stats.recent_webhooks_24h || 0;
    const volumes = stats.currency_volumes || [];

    mount.innerHTML = `
      <div class="ab-stack-6">
        <!-- Quick Action / Jump Bar -->
        <div class="ab-card ab-card--pad bo-panel--tint">
          <div class="ab-pagehead-row ab-pagehead-row--center">
            <div>
              <h3>Find an itinerary</h3>
            </div>
            <form id="bo-quick-jump" class="ab-btnrow bo-quickform" novalidate>
              <div class="ab-inputwrap ab-grow">
                ${icon('hash')}
                <input class="ab-input ab-mono" id="bo-jump-input" type="search" placeholder="Enter Itinerary ID..." required>
              </div>
              <button type="submit" class="ab-btn ab-btn--brand">${icon('arrow-right')}<span>Inspect</span></button>
            </form>
          </div>
        </div>

        <!-- KPI Grid -->
        <div class="ab-kpis">
          <div class="ab-kpi">
            <div class="ab-kpi-top">${icon('receipt')}<span>Total Bookings</span></div>
            <div class="ab-kpi-value">${fmtNumber(total)}</div>
            <div class="ab-kpi-foot">All platform reservations</div>
          </div>
          <div class="ab-kpi">
            <div class="ab-kpi-top">${icon('check-circle')}<span>Confirmed</span></div>
            <div class="ab-kpi-value ab-kpi-value--success">${fmtNumber(confirmed)}</div>
            <div class="ab-kpi-foot">${total > 0 ? ((confirmed / total) * 100).toFixed(1) : 0}% confirmation rate</div>
          </div>
          <div class="ab-kpi">
            <div class="ab-kpi-top">${icon('alert-circle')}<span>Missing HCN</span></div>
            <div class="ab-kpi-value ab-kpi-value--warning">${fmtNumber(unassignedHCN)}</div>
            <div class="ab-kpi-foot">Confirmed bookings without hotel code</div>
          </div>
          <div class="ab-kpi">
            <div class="ab-kpi-top">${icon('x-circle')}<span>Cancelled</span></div>
            <div class="ab-kpi-value ab-kpi-value--danger">${fmtNumber(cancelled)}</div>
            <div class="ab-kpi-foot">${total > 0 ? ((cancelled / total) * 100).toFixed(1) : 0}% cancel rate</div>
          </div>
        </div>

        <!-- Secondary Stats & Currency Volumes -->
        <div class="bo-stat-grid">
          <div class="ab-card ab-card--pad">
            <div class="ab-stack">
              <div class="ab-pagehead-row">
                <h4 class="ab-heading-icon">${icon('dollar-sign', 'ab-i--sm')} Gross Volume (Confirmed)</h4>
                <span class="ab-badge ab-badge--brand">${volumes.length} Currencies</span>
              </div>
              ${volumes.length === 0
                ? `<p class="ab-body-sm ab-muted">No confirmed booking revenue recorded yet.</p>`
                : `<div class="ab-tablewrap">
                    <table class="ab-table">
                      <thead>
                        <tr>
                          <th>Currency</th>
                          <th class="ab-num">Bookings</th>
                          <th class="ab-num">Total Amount</th>
                        </tr>
                      </thead>
                      <tbody>
                        ${volumes.map((v) => `
                          <tr>
                            <td data-label="Currency"><span class="ab-badge ab-badge--outline">${esc(v.currency)}</span></td>
                            <td class="ab-num" data-label="Bookings">${fmtNumber(v.count)}</td>
                            <td class="ab-num ab-td-strong" data-label="Total Amount">${fmtMoney(v.amount, v.currency)}</td>
                          </tr>
                        `).join('')}
                      </tbody>
                    </table>
                  </div>`
              }
            </div>
          </div>

          <div class="ab-card ab-card--pad">
            <div class="ab-stack">
              <div class="ab-pagehead-row">
                <h4 class="ab-heading-icon">${icon('bell', 'ab-i--sm')} Inbound Push Telemetry</h4>
                <span class="ab-badge ab-badge--info">Last 24h</span>
              </div>
              <p class="ab-body-sm ab-muted">
                Received <strong>${fmtNumber(webhooks24h)}</strong> supplier webhook events in the last 24 hours.
              </p>
              <div class="ab-btnrow ab-btnrow--push">
                <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" id="bo-view-unassigned-btn">
                  ${icon('filter')}<span>Filter Unassigned HCN (${unassignedHCN})</span>
                </button>
                <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" id="bo-goto-webhooks-btn">
                  ${icon('bell')}<span>Inspect Push Journal</span>
                </button>
              </div>
            </div>
          </div>
        </div>

        <!-- Recent Activity Section -->
        <section>
          ${sectionHead('Recent Bookings Activity', '<span class="ab-caption ab-muted">Latest 10 across all tenants</span>')}
          <div id="bo-overview-recent-list"></div>
        </section>
      </div>`;

    // Hook quick jump form
    const jumpForm = $('#bo-quick-jump', mount);
    jumpForm.addEventListener('submit', (e) => {
      e.preventDefault();
      const val = String($('#bo-jump-input', jumpForm).value).trim();
      if (!val) return;
      openBookingDrawer(val, suppliers);
    });

    $('#bo-view-unassigned-btn', mount).addEventListener('click', () => {
      navigate('/admin/backoffice?tab=bookings&status=CONFIRMED');
    });

    $('#bo-goto-webhooks-btn', mount).addEventListener('click', () => {
      navigate('/admin/backoffice?tab=webhooks');
    });

    // Load recent 10 bookings
    loadRecentBookingsList($('#bo-overview-recent-list', mount), suppliers);
  } catch (err) {
    mount.innerHTML = errorState('Failed to load back-office overview', err.message);
  }
}

async function loadRecentBookingsList(host, suppliers) {
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(5, ['100%', '90%', '95%', '70%', '85%'])}</div>`;
  try {
    const res = await api.bookings({ limit: 10, sort: 'created_desc' });
    const bookings = res.bookings || [];
    if (bookings.length === 0) {
      host.innerHTML = emptyState('No bookings found', 'Create a booking from the portal search or API.');
      return;
    }

    host.innerHTML = renderBookingsTable(bookings, suppliers);
    attachBookingTableEvents(host, suppliers);
  } catch (err) {
    host.innerHTML = errorState('Could not load recent bookings', err.message);
  }
}

/* ==========================================================================
   2. Bookings Explorer Tab
   ========================================================================== */

async function renderBookingsTab(mount, ctx, suppliers) {
  const q = ctx.query;
  const filters = {
    status: q.status || '',
    itinerary_id: q.itinerary_id || '',
    email: q.email || '',
    checkin_from: q.checkin_from || '',
    checkin_to: q.checkin_to || '',
    sort: q.sort || 'created_desc',
  };

  mount.innerHTML = `
    <div class="ab-stack-6">
      <form class="ab-card ab-card--pad" id="bo-filter-form" novalidate>
        <div class="ab-searchgrid">
          <div class="ab-field">
            <label for="bof-status">Status</label>
            <select class="ab-select" id="bof-status" name="status">
              <option value="">All Statuses</option>
              <option value="CONFIRMED"${filters.status === 'CONFIRMED' ? ' selected' : ''}>Confirmed</option>
              <option value="PENDING"${filters.status === 'PENDING' ? ' selected' : ''}>Pending</option>
              <option value="CANCELLED"${filters.status === 'CANCELLED' ? ' selected' : ''}>Cancelled</option>
            </select>
          </div>
          <div class="ab-field">
            <label for="bof-itin">Itinerary ID</label>
            <div class="ab-inputwrap">
              ${icon('hash')}
              <input class="ab-input ab-mono" id="bof-itin" name="itinerary_id" type="search" placeholder="10123456789" value="${esc(filters.itinerary_id)}">
            </div>
          </div>
          <div class="ab-field">
            <label for="bof-email">Guest Email</label>
            <div class="ab-inputwrap">
              ${icon('mail')}
              <input class="ab-input" id="bof-email" name="email" type="email" placeholder="guest@example.com" value="${esc(filters.email)}">
            </div>
          </div>
          <div class="ab-field">
            <label for="bof-from">Check-in from</label>
            <input class="ab-input ab-num" id="bof-from" name="checkin_from" type="date" value="${esc(filters.checkin_from)}">
          </div>
          <div class="ab-field">
            <label for="bof-to">Check-in to</label>
            <input class="ab-input ab-num" id="bof-to" name="checkin_to" type="date" value="${esc(filters.checkin_to)}">
          </div>
          <div class="ab-field">
            <label for="bof-sort">Sort Order</label>
            <select class="ab-select" id="bof-sort" name="sort">
              <option value="created_desc"${filters.sort === 'created_desc' ? ' selected' : ''}>Newest created first</option>
              <option value="created_asc"${filters.sort === 'created_asc' ? ' selected' : ''}>Oldest created first</option>
              <option value="checkin_asc"${filters.sort === 'checkin_asc' ? ' selected' : ''}>Check-in soonest</option>
            </select>
          </div>
          <div class="ab-field ab-searchsubmit">
            <span class="ab-field-label" aria-hidden="true">&nbsp;</span>
            <div class="ab-btnrow">
              <button type="submit" class="ab-btn ab-btn--brand ab-grow">${icon('filter')}<span>Apply Filters</span></button>
              <button type="reset" class="ab-btn ab-btn--ghost" id="bof-reset">${icon('rotate-ccw')}<span class="ab-hide-sm">Clear</span></button>
            </div>
          </div>
        </div>
      </form>

      <section>
        ${sectionHead('Bookings List', '<span id="bo-results-count"></span>')}
        <div id="bo-bookings-table-host"></div>
      </section>
    </div>`;

  const form = $('#bo-filter-form', mount);
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const next = { tab: 'bookings' };
    new FormData(form).forEach((v, k) => {
      if (String(v).trim()) next[k] = String(v).trim();
    });
    navigate(`/admin/backoffice?${new URLSearchParams(next).toString()}`);
  });

  $('#bof-reset', form).addEventListener('click', (e) => {
    e.preventDefault();
    navigate('/admin/backoffice?tab=bookings');
  });

  await loadFilteredBookings(mount, filters, suppliers);
}

async function loadFilteredBookings(container, filters, suppliers) {
  const host = $('#bo-bookings-table-host', container);
  const countEl = $('#bo-results-count', container);
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(6, ['100%', '88%', '94%', '76%', '90%', '64%'])}</div>`;

  try {
    const params = { limit: 100, sort: filters.sort };
    ['status', 'itinerary_id', 'email', 'checkin_from', 'checkin_to'].forEach((k) => {
      if (filters[k]) params[k] = filters[k];
    });

    const res = await api.bookings(params);
    const bookings = res.bookings || [];
    const total = res.total !== undefined ? res.total : bookings.length;

    if (countEl) countEl.textContent = `${fmtNumber(total)} itineraries found`;

    if (bookings.length === 0) {
      host.innerHTML = emptyState('No matching bookings found', 'Try clearing or relaxing your search filters.');
      return;
    }

    host.innerHTML = renderBookingsTable(bookings, suppliers);
    attachBookingTableEvents(host, suppliers);
  } catch (err) {
    host.innerHTML = errorState('Failed to load bookings', err.message);
  }
}

function renderBookingsTable(bookings, suppliers) {
  return `
    <div class="ab-card ab-card--pad">
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead>
            <tr>
              <th>Booking &amp; Agency Ref</th>
              <th>Hotel &amp; Room</th>
              <th>Dates &amp; Stay</th>
              <th>Guest Details</th>
              <th class="ab-num">Total Rate</th>
              <th>Status</th>
              <th>Supplier &amp; Lines</th>
              <th class="ab-num">Actions</th>
            </tr>
          </thead>
          <tbody>
            ${bookings.map((b) => {
              const caps = resolveSupplierCaps(b.supplier_code, suppliers);
              const nights = b.nights || nightsBetween(b.checkin_date, b.checkout_date);
              const lines = b.lines || [];
              const lineCount = lines.length;
              const saleSAR = b.sale_sar || (b.currency !== 'SAR' ? calcPreviewSAR(b.total_amount, b.currency) : null);
              return `
                <tr data-itin="${esc(b.itinerary_id)}">
                  <td data-label="Booking &amp; Agency Ref">
                    <div class="bo-stack-xs">
                      <span class="ab-mono ab-td-strong">${esc(b.itinerary_id)}</span>
                      <!-- No client_id fallback here: this list is GET /api/v1/bookings,
                           the partner surface, and model.Booking.ClientID is json:"-" --
                           it is an API key and does not belong in a response body. The
                           detail view below reads it from the operator-only back-office
                           endpoint, which re-attaches it. Do not "restore" it here. -->
                      <span class="ab-caption ab-muted ab-inline ab-inline--tight" title="Agency Reference">
                        ${icon('tag', 'ab-i--xs')}<span class="ab-mono">${esc(b.affiliate_reference_id || b.booking_id || '—')}</span>
                      </span>
                      <div>
                        ${b.hcn
                          ? `<span class="ab-badge ab-badge--success">${icon('check', 'ab-i--xs')} ${esc(b.hcn)}</span>`
                          : `<span class="ab-badge ab-badge--warning">${icon('alert-circle', 'ab-i--xs')} No HCN</span>`
                        }
                      </div>
                    </div>
                  </td>
                  <td data-label="Hotel &amp; Room">
                    <div class="bo-stack-xs">
                      <span class="ab-td-strong">${esc(b.property_name || b.property_id)}</span>
                      <span class="ab-caption ab-muted">${esc(b.room_name || b.room_id || '—')}</span>
                    </div>
                  </td>
                  <td data-label="Dates &amp; Stay">
                    <div class="bo-stack-xs">
                      <span>${fmtDateRange(b.checkin_date, b.checkout_date)}</span>
                      <span class="ab-caption ab-muted">${nights} ${nights === 1 ? 'night' : 'nights'} &middot; ${partySize(bookingAdults(b), bookingChildrenAges(b))} guests</span>
                    </div>
                  </td>
                  <td data-label="Guest Details">
                    <div class="bo-stack-xs">
                      <span>${esc(b.guest?.first_name || b.customer_first_name || 'Guest')} ${esc(b.guest?.last_name || b.customer_last_name || '')}</span>
                      <span class="ab-caption ab-muted">${esc(b.guest?.email || b.customer_email || '—')}</span>
                    </div>
                  </td>
                  <td class="ab-num" data-label="Total Rate">
                    <div class="bo-stack-xs bo-stack-xs--end">
                      <span class="ab-td-strong">${fmtMoney(b.total_amount, b.currency)}</span>
                      ${saleSAR && b.currency !== 'SAR'
                        ? `<span class="ab-caption ab-muted">${fmtMoney(saleSAR, 'SAR')}</span>`
                        : ''
                      }
                    </div>
                  </td>
                  <td data-label="Status"><div class="bo-stack-xs bo-stack-xs--start">${statusPill(b.status)}<span class="ab-badge ab-badge--info">${icon('shield', 'ab-i--xs')}Simulated</span></div></td>
                  <td data-label="Supplier &amp; Lines">
                    <div class="bo-stack-xs">
                      <div class="ab-inline ab-inline--tight">
                        <span class="ab-badge ab-badge--outline">${esc(caps.supplier.name || 'Expedia')}</span>
                        ${lineCount > 1
                          ? `<span class="ab-badge ab-badge--brand">${lineCount} Lines</span>`
                          : (lineCount === 1 ? `<span class="ab-badge ab-badge--outline">1 Line</span>` : '')
                        }
                      </div>
                      ${lines.length
                        ? lines.slice(0, 2).map((l) => `
                            <span class="ab-caption ab-muted">
                              Line #${l.line_number || 1}: ${esc(l.supplier_code || 'expedia')}${l.supplier_ref_id ? ` &middot; <span class="ab-mono">${esc(l.supplier_ref_id)}</span>` : ''}${l.hcn ? ` &middot; HCN: <span class="ab-mono">${esc(l.hcn)}</span>` : ''}
                            </span>
                          `).join('') + (lines.length > 2 ? `<span class="ab-caption ab-muted">+${lines.length - 2} more lines...</span>` : '')
                        : ''
                      }
                    </div>
                  </td>
                  <td class="ab-num" data-label="Actions">
                    <div class="ab-btnrow ab-btnrow--end">
                      <button type="button" class="ab-btn ab-btn--brand ab-btn--sm" data-inspect="${esc(b.itinerary_id)}">
                        ${icon('sliders')}<span>Inspect</span>
                      </button>
                      ${caps.capabilities.hotel_messaging
                        ? `<button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-btn--icon" data-msg="${esc(b.itinerary_id)}" title="Open Messaging Hub">
                            ${icon('message-square')}
                          </button>`
                        : ''
                      }
                    </div>
                  </td>
                </tr>
              `;
            }).join('')}
          </tbody>
        </table>
      </div>
    </div>`;
}

function attachBookingTableEvents(host, suppliers) {
  $$('[data-inspect]', host).forEach((btn) => {
    btn.addEventListener('click', () => {
      openBookingDrawer(btn.dataset.inspect, suppliers);
    });
  });

  $$('[data-msg]', host).forEach((btn) => {
    btn.addEventListener('click', () => {
      navigate(`/admin/backoffice?tab=messages&itinerary=${encodeURIComponent(btn.dataset.msg)}`);
    });
  });
}

/* ==========================================================================
   3. Hotel Messaging Hub Tab
   ========================================================================== */

async function renderMessagesTab(mount, ctx, suppliers) {
  const q = ctx.query;
  const itinID = q.itinerary || '';

  mount.innerHTML = `
    <div class="ab-stack-6">
      <div class="ab-card ab-card--pad bo-panel--tint">
        <div class="ab-pagehead-row ab-pagehead-row--center">
          <div>
            <h3>Choose a thread</h3>
          </div>
          <form id="bo-msg-select-form" class="ab-btnrow bo-quickform" novalidate>
            <div class="ab-inputwrap ab-grow">
              ${icon('hash')}
              <input class="ab-input ab-mono" id="bo-msg-itin-input" type="search" placeholder="Enter Itinerary ID..." value="${esc(itinID)}" required>
            </div>
            <button type="submit" class="ab-btn ab-btn--brand">${icon('arrow-right')}<span>Load Thread</span></button>
          </form>
        </div>
      </div>

      <div id="bo-msg-thread-host">
        ${itinID
          ? `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '80%', '90%', '70%'])}</div>`
          : emptyState('No itinerary selected', 'Enter an Itinerary ID above or pick one from the Bookings Explorer.')
        }
      </div>
    </div>`;

  const form = $('#bo-msg-select-form', mount);
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const val = String($('#bo-msg-itin-input', form).value).trim();
    if (!val) return;
    navigate(`/admin/backoffice?tab=messages&itinerary=${encodeURIComponent(val)}`);
  });

  if (itinID) {
    await loadMessagingThread($('#bo-msg-thread-host', mount), itinID, suppliers);
  }
}

async function loadMessagingThread(host, itinID, suppliers) {
  try {
    // 1. Fetch booking to check supplier capabilities
    const bRes = await api.booking(itinID);
    const b = bRes.booking || bRes;
    const capsResult = resolveSupplierCaps(b.supplier_code, suppliers);
    const caps = capsResult.capabilities;
    const supplierName = capsResult.supplier.name || 'Expedia';

    if (!caps.hotel_messaging) {
      host.innerHTML = `
        <div class="ab-card ab-card--pad">
          ${alertStrip(`Hotel Messaging Center is not supported by ${esc(supplierName)} (disabled in supplier capabilities).`, 'warning')}
          <p class="ab-body-sm ab-muted ab-mt-3">
            SOAP/API transactions for ${esc(supplierName)} do not provide an interactive guest-to-property chat interface.
          </p>
        </div>`;
      return;
    }

    // 2. Fetch messages
    const mRes = await api.messages(itinID);
    const messages = mRes.messages || [];

    host.innerHTML = `
        <div class="ab-card ab-card--pad">
          <div class="ab-stack-4">
            <div class="ab-pagehead-row">
              <div>
                <p class="ab-eyebrow">${esc(supplierName)} Guest &harr; Property Thread</p>
                <h3>${esc(b.property_name || b.property_id)}</h3>
                <p class="ab-caption ab-muted">Itinerary <span class="ab-mono">${esc(itinID)}</span> &middot; Guest: ${esc(b.guest?.first_name || 'Guest')} ${esc(b.guest?.last_name || '')}</p>
              </div>
              <span class="ab-badge ab-badge--brand">${messages.length} Messages</span>
            </div>

            <!-- Message Stream -->
            <div class="bo-msg-list">
              ${messages.length === 0
                ? `<p class="ab-body-sm ab-muted bo-msg-empty">No messages in this conversation yet.</p>`
                : messages.map((m) => {
                    const isGuest = m.sender_type === 'GUEST';
                    const isHotel = m.sender_type === 'PROPERTY';
                    return `
                      <div class="ab-card ab-card--pad bo-msg-bubble ab-stack-2 ${isGuest ? 'bo-msg-bubble--guest' : 'bo-msg-bubble--property'}">
                        <div class="ab-spread">
                          <span class="ab-badge ${isGuest ? 'ab-badge--info' : isHotel ? 'ab-badge--success' : 'ab-badge--brand'}">
                            ${esc(m.sender_name || m.sender_type)}
                          </span>
                          <span class="ab-caption ab-muted">${fmtDateTime(m.created_at)}</span>
                        </div>
                        ${m.category ? `<span class="ab-tag">${esc(humanize(m.category))}</span>` : ''}
                        <p class="ab-body-sm">${esc(m.message_text)}</p>
                      </div>
                    `;
                  }).join('')
              }
            </div>

            <!-- Message Composer -->
            <form id="bo-msg-composer" class="ab-stack-3" novalidate>
              <div class="ab-searchgrid ab-searchgrid--2col">
                <div class="ab-field">
                  <label for="bom-cat">Category</label>
                  <select class="ab-select" id="bom-cat" name="category">
                    ${MSG_CATEGORIES.map(([v, l]) => `<option value="${v}">${esc(l)}</option>`).join('')}
                  </select>
                </div>
                <div class="ab-field">
                  <label for="bom-sender">Sender Persona</label>
                  <select class="ab-select" id="bom-sender" name="sender_type">
                    <option value="OPERATOR">Operator on behalf of Guest</option>
                    <option value="GUEST">Guest</option>
                  </select>
                </div>
              </div>
              <div class="ab-field">
                <label for="bom-text">Message Content</label>
                <textarea class="ab-input" id="bom-text" name="message_text" rows="3" placeholder="Type message to hotel..." required></textarea>
              </div>
              <div class="ab-btnrow ab-btnrow--end">
                <button type="submit" class="ab-btn ab-btn--brand">
                  ${icon('send')}<span>Send Message</span>
                </button>
              </div>
            </form>
          </div>
        </div>`;

    const composer = $('#bo-msg-composer', host);
    composer.addEventListener('submit', async (e) => {
      e.preventDefault();
      const text = String($('#bom-text', composer).value).trim();
      const cat = $('#bom-cat', composer).value;
      const sender = $('#bom-sender', composer).value;

      if (!text) {
        toast('Message text cannot be empty', 'warning');
        return;
      }

      try {
        await api.sendMessage(itinID, {
          message_text: text,
          category: cat,
          sender_type: sender,
          sender_name: sender === 'OPERATOR' ? 'ArabiaBeds Operator' : `${b.guest?.first_name || 'Guest'} ${b.guest?.last_name || ''}`,
        });
        toast('Message sent to property', 'success');
        $('#bom-text', composer).value = '';
        await loadMessagingThread(host, itinID, suppliers);
      } catch (err) {
        toast(err.message || 'Failed to send message', 'danger');
      }
    });
  } catch (err) {
    host.innerHTML = errorState('Could not load message thread', err.message);
  }
}

/* ==========================================================================
   4. Webhook Telemetry & Simulator Tab
   ========================================================================== */

async function renderWebhooksTab(mount, ctx, suppliers) {
  mount.innerHTML = `
    <div class="ab-stack-6">
      <!-- Webhook Simulator Panel -->
      <div class="ab-card ab-card--pad bo-panel--tint">
        <div class="ab-stack-3">
          <div class="ab-pagehead-row">
            <div>
              <h3>Simulate a supplier push</h3>
            </div>
            <span class="ab-badge ab-badge--brand">Operator Mode</span>
          </div>
          <p class="ab-body-sm ab-muted">
            Dispatch a simulated webhook payload to test asynchronous HCN assignment or status transition rules.
          </p>
          <form id="bo-sim-form" class="ab-stack-3" novalidate>
            <div class="ab-searchgrid">
              <div class="ab-field">
                <label for="sim-event">Event Type</label>
                <select class="ab-select" id="sim-event" name="event_type">
                  <option value="itinerary.supplier.confirm">Supplier Confirmation (Assigns HCN)</option>
                  <option value="itinerary.booking.status_change">Booking Status Change (Cancel/Confirm)</option>
                  <option value="itinerary.refund.processed">Refund Processed</option>
                </select>
              </div>
              <div class="ab-field">
                <label for="sim-itin">Itinerary ID</label>
                <input class="ab-input ab-mono" id="sim-itin" name="itinerary_id" placeholder="10123456789" required>
              </div>
              <div class="ab-field" id="sim-hcn-field">
                <label for="sim-hcn">Property HCN</label>
                <input class="ab-input ab-mono" id="sim-hcn" name="property_hcn" placeholder="EXP-SIM-99218">
              </div>
              <div class="ab-field ab-searchsubmit">
                <span class="ab-field-label" aria-hidden="true">&nbsp;</span>
                <button type="submit" class="ab-btn ab-btn--brand ab-grow">
                  ${icon('play')}<span>Fire Simulated Event</span>
                </button>
              </div>
            </div>
          </form>
        </div>
      </div>

      <!-- Push Notifications Log Stream -->
      <section>
        <div class="ab-pagehead-row ab-mb-3">
          <h3>Webhook journal</h3>
          <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" id="bo-reload-webhooks">
            ${icon('rotate-ccw')}<span>Refresh Log</span>
          </button>
        </div>
        <div id="bo-webhooks-list-host"></div>
      </section>
    </div>`;

  // Hook simulator form
  const simForm = $('#bo-sim-form', mount);
  simForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    const eventType = $('#sim-event', simForm).value;
    const itinID = String($('#sim-itin', simForm).value).trim();
    const hcn = String($('#sim-hcn', simForm).value).trim();

    if (!itinID) {
      toast('Itinerary ID is required for simulation', 'warning');
      return;
    }

    try {
      const res = await api.simulate({
        event_type: eventType,
        itinerary_id: itinID,
        property_hcn: hcn,
      });
      toast(`Simulated event fired: status ${res.status || 'OK'}`, 'success');
      await loadWebhooksJournal($('#bo-webhooks-list-host', mount));
    } catch (err) {
      toast(err.message || 'Simulation failed', 'danger');
    }
  });

  $('#bo-reload-webhooks', mount).addEventListener('click', () => {
    loadWebhooksJournal($('#bo-webhooks-list-host', mount));
  });

  await loadWebhooksJournal($('#bo-webhooks-list-host', mount));
}

async function loadWebhooksJournal(host) {
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(5, ['100%', '85%', '90%', '75%', '80%'])}</div>`;
  try {
    const res = await api.notifications({ limit: 25 });
    const notifs = res.notifications || [];

    if (notifs.length === 0) {
      host.innerHTML = emptyState('No webhook events logged', 'Inbound push deliveries will appear here.');
      return;
    }

    host.innerHTML = `
      <div class="ab-card ab-card--pad">
        <div class="ab-tablewrap">
          <table class="ab-table">
            <thead>
              <tr>
                <th>Event Type</th>
                <th>Endpoint</th>
                <th>Status</th>
                <th>Property HCN</th>
                <th>Received At</th>
                <th class="ab-num">Inspect</th>
              </tr>
            </thead>
            <tbody>
              ${notifs.map((n) => `
                <tr>
                  <td data-label="Event Type"><span class="ab-td-strong">${esc(n.event_type || 'unknown')}</span></td>
                  <td data-label="Endpoint"><span class="ab-mono ab-caption">${esc(n.endpoint || '—')}</span></td>
                  <td data-label="Status">
                    <span class="ab-badge ${n.status === 'VERIFIED' ? 'ab-badge--success' : n.status === 'REJECTED' ? 'ab-badge--danger' : 'ab-badge--warning'}">
                      ${esc(n.status)}
                    </span>
                  </td>
                  <td data-label="Property HCN">${n.property_hcn ? `<span class="ab-badge ab-badge--brand">${esc(n.property_hcn)}</span>` : '<span class="ab-muted">—</span>'}</td>
                  <td class="ab-nowrap ab-caption" data-label="Received At">${fmtDateTime(n.created_at || n.received_at)}</td>
                  <td class="ab-num" data-label="Inspect">
                    <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-wh-raw="${esc(JSON.stringify(n))}">
                      ${icon('code')}<span>JSON</span>
                    </button>
                  </td>
                </tr>
              `).join('')}
            </tbody>
          </table>
        </div>
      </div>`;

    $$('[data-wh-raw]', host).forEach((btn) => {
      btn.addEventListener('click', () => {
        const data = JSON.parse(btn.dataset.whRaw);
        openOverlay({
          title: `Webhook Event: ${data.event_type || 'Payload'}`,
          body: `<div class="ab-stack-3">${jsonView(data)}</div>`,
          size: 'md',
        });
      });
    });
  } catch (err) {
    host.innerHTML = errorState('Failed to load webhook notifications', err.message);
  }
}

/* ==========================================================================
   5. Price Disputes Tab
   A supplier confirmed a booking above the price we created it at (the
   price-change policy, 2026-11-09). The booking stood; operations contest
   the difference with the supplier and settle the dispute here, once.
   ========================================================================== */

const DISPUTE_STATUSES = [
  { value: 'open', label: 'Open' },
  { value: 'resolved', label: 'Resolved' },
  { value: 'rejected', label: 'Rejected' },
  { value: '', label: 'All' },
];

function disputeBadge(status) {
  const variant = status === 'open' ? 'ab-badge--warning' : status === 'resolved' ? 'ab-badge--success' : 'ab-badge--danger';
  return `<span class="ab-badge ${variant}">${esc(humanize(status || ''))}</span>`;
}

async function renderDisputesTab(mount, suppliers) {
  mount.innerHTML = `
    <section class="ab-stack-4">
      <div class="ab-pagehead-row">
        <div>
          <h3>Price disputes</h3>
          <p class="ab-body-sm ab-muted">Bookings a supplier confirmed above the price we created them at. The client paid its quoted price; contest the difference with the supplier, then settle the dispute.</p>
        </div>
        <div class="ab-field">
          <label for="bo-dispute-status">Status</label>
          <select class="ab-select" id="bo-dispute-status">
            ${DISPUTE_STATUSES.map((s) => `<option value="${esc(s.value)}"${s.value === 'open' ? ' selected' : ''}>${esc(s.label)}</option>`).join('')}
          </select>
        </div>
      </div>
      <div id="bo-disputes-host"></div>
    </section>`;

  const host = $('#bo-disputes-host', mount);
  const select = $('#bo-dispute-status', mount);
  const reload = () => loadDisputes(host, select.value, suppliers, reload);
  select.addEventListener('change', reload);
  await reload();
}

async function loadDisputes(host, status, suppliers, reload) {
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '85%', '90%', '75%'])}</div>`;
  try {
    const res = await api.backoffice.priceDisputes({ status, limit: 100 });
    const disputes = res.disputes || [];
    if (disputes.length === 0) {
      host.innerHTML = emptyState('No price disputes', status === 'open'
        ? 'Every supplier confirmed at the price we created the booking at.'
        : 'No dispute has this status.', 'check');
      return;
    }
    host.innerHTML = `
      <div class="ab-card ab-card--pad">
        <div class="ab-tablewrap">
          <table class="ab-table">
            <thead>
              <tr>
                <th>Itinerary</th>
                <th>Supplier booking</th>
                <th class="ab-num">Created at</th>
                <th class="ab-num">Confirmed at</th>
                <th class="ab-num">Difference</th>
                <th>Status</th>
                <th>Opened</th>
                <th class="ab-num">Actions</th>
              </tr>
            </thead>
            <tbody>
              ${disputes.map((d) => `
                <tr>
                  <td data-label="Itinerary">
                    <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-mono" data-dispute-itin="${esc(d.itinerary_id)}">${esc(d.itinerary_id)}</button>
                  </td>
                  <td data-label="Supplier booking">
                    <span class="ab-td-strong">${esc(d.supplier_code)}</span>
                    <span class="ab-mono ab-caption">${esc(d.supplier_ref_id || '—')}</span>
                  </td>
                  <td class="ab-num" data-label="Created at">${esc(fmtMoney(d.expected_amount, d.currency))}</td>
                  <td class="ab-num" data-label="Confirmed at">${esc(fmtMoney(d.booked_amount, d.currency))}</td>
                  <td class="ab-num" data-label="Difference"><span class="ab-td-strong">${esc(fmtMoney(Number(d.booked_amount) - Number(d.expected_amount), d.currency))}</span></td>
                  <td data-label="Status">
                    ${disputeBadge(d.status)}
                    ${d.resolved_by ? `<span class="ab-caption">${esc(d.resolved_by)} · ${esc(fmtDateTime(d.resolved_at))}</span>` : ''}
                    ${d.notes ? `<span class="ab-caption ab-muted">${esc(d.notes)}</span>` : ''}
                    ${d.sf_case_number ? `<span class="ab-caption">SF Case ${esc(d.sf_case_number)}${d.sf_state === 'disputed' ? ' · Dispute filed' : d.sf_state === 'case_only' ? ' · no SF booking' : ' · waiting for SF booking'}</span>` : (d.sf_last_error ? `<span class="ab-caption ab-muted">SF: ${esc(d.sf_last_error)}</span>` : '')}
                  </td>
                  <td class="ab-nowrap ab-caption" data-label="Opened">${esc(fmtDateTime(d.created_at))}</td>
                  <td class="ab-num" data-label="Actions">
                    ${d.status === 'open' ? `<button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-dispute-settle="${esc(String(d.id))}">${icon('check')}<span>Settle</span></button>` : '<span class="ab-muted">—</span>'}
                  </td>
                </tr>
              `).join('')}
            </tbody>
          </table>
        </div>
        ${res.total > disputes.length ? `<p class="ab-caption ab-muted">Showing the newest ${fmtNumber(disputes.length)} of ${fmtNumber(res.total)}.</p>` : ''}
      </div>`;

    $$('[data-dispute-itin]', host).forEach((btn) => {
      btn.addEventListener('click', () => openBookingDrawer(btn.dataset.disputeItin, suppliers));
    });
    $$('[data-dispute-settle]', host).forEach((btn) => {
      const dispute = disputes.find((d) => String(d.id) === btn.dataset.disputeSettle);
      btn.addEventListener('click', () => openSettleDisputeDialog(dispute, reload));
    });
  } catch (err) {
    host.innerHTML = errorState('Failed to load price disputes', err.message);
  }
}

/* ==========================================================================
   Partner Push: outbound webhook deliveries of every partner (PROD-251)
   ========================================================================== */

const PUSH_STATUSES = [
  { value: 'failed', label: 'Failed (gave up)' },
  { value: 'pending', label: 'Pending / retrying' },
  { value: 'delivered', label: 'Delivered' },
  { value: '', label: 'All' },
];

function pushBadge(status) {
  const variant = status === 'delivered' ? 'ab-badge--success' : status === 'pending' ? 'ab-badge--warning' : 'ab-badge--danger';
  return `<span class="ab-badge ${variant}">${esc(humanize(status || ''))}</span>`;
}

async function renderPushTab(mount, suppliers) {
  mount.innerHTML = `
    <section class="ab-stack-4">
      <div class="ab-pagehead-row">
        <div>
          <h3>Partner push</h3>
          <p class="ab-body-sm ab-muted">Booking events (created, confirmed, HCN, cancelled, updated) we POST to each partner's webhook. A delivery is retried for about a day; a failed one never reached the partner — redeliver it once the partner's endpoint works.</p>
        </div>
        <div class="ab-field">
          <label for="bo-push-status">Status</label>
          <select class="ab-select" id="bo-push-status">
            ${PUSH_STATUSES.map((s) => `<option value="${esc(s.value)}"${s.value === 'failed' ? ' selected' : ''}>${esc(s.label)}</option>`).join('')}
          </select>
        </div>
      </div>
      <div id="bo-push-host"></div>
    </section>`;
  const host = $('#bo-push-host', mount);
  const select = $('#bo-push-status', mount);
  const reload = () => loadPushDeliveries(host, select.value, suppliers, reload);
  select.addEventListener('change', reload);
  await reload();
}

async function loadPushDeliveries(host, status, suppliers, reload) {
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '85%', '90%', '75%'])}</div>`;
  try {
    const res = await api.backoffice.webhookDeliveries({ status, limit: 100 });
    const rows = res.deliveries || [];
    if (rows.length === 0) {
      host.innerHTML = emptyState('No deliveries', status === 'failed'
        ? 'Every partner push reached its endpoint.'
        : 'No delivery has this status.', 'check');
      return;
    }
    host.innerHTML = `
      <div class="ab-card ab-card--pad">
        <div class="ab-tablewrap">
          <table class="ab-table">
            <thead>
              <tr>
                <th>Event</th>
                <th>Itinerary</th>
                <th>Partner</th>
                <th>Status</th>
                <th class="ab-num">Attempts</th>
                <th>Last result</th>
                <th>Created</th>
                <th class="ab-num">Actions</th>
              </tr>
            </thead>
            <tbody>
              ${rows.map((d) => `
                <tr>
                  <td data-label="Event"><span class="ab-td-strong">${esc(d.event_type)}</span><span class="ab-mono ab-caption">${esc(d.event_id)}</span></td>
                  <td data-label="Itinerary">${d.itinerary_id ? `<button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-mono" data-push-itin="${esc(d.itinerary_id)}">${esc(d.itinerary_id)}</button>` : '<span class="ab-muted">—</span>'}</td>
                  <td class="ab-mono" data-label="Partner">${esc(d.client)}</td>
                  <td data-label="Status">${pushBadge(d.status)}${d.next_attempt_at ? `<span class="ab-caption">next ${esc(fmtDateTime(d.next_attempt_at))}</span>` : ''}</td>
                  <td class="ab-num" data-label="Attempts">${esc(String(d.attempts))}</td>
                  <td data-label="Last result"><span class="ab-caption">${esc(d.last_status_code ? `HTTP ${d.last_status_code}` : '')} ${esc(d.last_error || '')}</span></td>
                  <td class="ab-nowrap ab-caption" data-label="Created">${esc(fmtDateTime(d.created_at))}</td>
                  <td class="ab-num" data-label="Actions">
                    ${d.status === 'failed' ? `<button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-push-redeliver="${esc(String(d.id))}">${icon('refresh')}<span>Redeliver</span></button>` : '<span class="ab-muted">—</span>'}
                  </td>
                </tr>
              `).join('')}
            </tbody>
          </table>
        </div>
        ${res.total > rows.length ? `<p class="ab-caption ab-muted">Showing the newest ${fmtNumber(rows.length)} of ${fmtNumber(res.total)}.</p>` : ''}
      </div>`;
    $$('[data-push-itin]', host).forEach((btn) => {
      btn.addEventListener('click', () => openBookingDrawer(btn.dataset.pushItin, suppliers));
    });
    $$('[data-push-redeliver]', host).forEach((btn) => {
      btn.addEventListener('click', async () => {
        btn.disabled = true;
        try {
          await api.backoffice.redeliverWebhook(btn.dataset.pushRedeliver);
          toast('Delivery queued again', 'success');
          reload();
        } catch (err) {
          btn.disabled = false;
          toast(`Redeliver failed: ${err.message}`, 'error');
        }
      });
    });
  } catch (err) {
    host.innerHTML = errorState('Failed to load partner push deliveries', err.message);
  }
}

function openSettleDisputeDialog(dispute, onDone) {
  const overlay = openOverlay({
    title: `Settle price dispute — ${dispute.itinerary_id}`,
    body: `
      <form id="bo-settle-form" class="ab-stack-4" novalidate>
        <div class="ab-card ab-card--pad bo-inset">
          <p class="ab-body-sm">
            <span class="ab-mono">${esc(dispute.supplier_code)}</span> confirmed
            <strong>${esc(fmtMoney(dispute.booked_amount, dispute.currency))}</strong>; the booking was created at
            <strong>${esc(fmtMoney(dispute.expected_amount, dispute.currency))}</strong>.
          </p>
        </div>
        <div class="ab-field">
          <label for="bo-settle-status">Outcome</label>
          <select class="ab-select" id="bo-settle-status" name="status">
            <option value="resolved">Resolved — the supplier corrected its price</option>
            <option value="rejected">Rejected — the supplier stands by its price</option>
          </select>
        </div>
        <div class="ab-field">
          <label for="bo-settle-notes">Notes</label>
          <textarea class="ab-textarea" id="bo-settle-notes" name="notes" rows="3" maxlength="2000" placeholder="What the supplier answered"></textarea>
        </div>
        <div class="bo-modal-actions">
          <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
          <button type="submit" class="ab-btn ab-btn--brand" id="bo-settle-submit">${icon('check')}<span>Settle dispute</span></button>
        </div>
      </form>`,
  });
  const form = $('#bo-settle-form', overlay.body);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const submit = $('#bo-settle-submit', form);
    submit.disabled = true;
    try {
      await api.backoffice.resolvePriceDispute(dispute.id, {
        status: $('#bo-settle-status', form).value,
        notes: $('#bo-settle-notes', form).value.trim(),
      });
      toast('Price dispute settled', 'success');
      overlay.close();
      if (onDone) onDone();
    } catch (err) {
      submit.disabled = false;
      toast(err.message || 'Failed to settle the price dispute', 'danger');
    }
  });
}

/* ==========================================================================
   6. Change Requests Tab
   A partner's soft change of a booking (guest name, special request, other)
   that the supplier could not apply online was e-mailed to it (product
   decision 2026-11-09). Operations read the supplier's answer and settle the
   request here, once: finalized (a lead-guest name or special request is
   written onto the booking) or rejected. The partner is pushed the outcome.
   ========================================================================== */

const CHANGE_REQUEST_STATUSES = [
  { value: 'in_progress', label: 'In progress' },
  { value: 'finalized', label: 'Finalized' },
  { value: 'rejected', label: 'Rejected' },
  { value: '', label: 'All' },
];

function changeRequestBadge(status) {
  const variant = status === 'in_progress' ? 'ab-badge--warning' : status === 'finalized' ? 'ab-badge--success' : 'ab-badge--danger';
  return `<span class="ab-badge ${variant}">${esc(humanize(status || ''))}</span>`;
}

function emailBadge(cr) {
  if (cr.channel === 'supplier_api') return '<span class="ab-badge ab-badge--info">Supplier API</span>';
  const status = cr.email_status || 'pending';
  const variant = status === 'sent' ? 'ab-badge--success' : status === 'failed' ? 'ab-badge--danger' : 'ab-badge--warning';
  return `<span class="ab-badge ${variant}">E-mail ${esc(humanize(status))}</span>`;
}

function changeRequestSummary(cr) {
  const room = cr.room_index != null ? ` · room ${esc(String(Number(cr.room_index) + 1))}` : '';
  if (cr.type === 'guest_name') {
    return `<span class="ab-td-strong">Guest name</span>${room}<span class="ab-caption">${esc(`${cr.guest_first_name || ''} ${cr.guest_last_name || ''}`.trim())}</span>`;
  }
  if (cr.type === 'special_request') {
    return `<span class="ab-td-strong">Special request</span>${room}<span class="ab-caption">${esc(cr.special_request || '')}</span>`;
  }
  return `<span class="ab-td-strong">Other</span>${room}`;
}

async function renderChangeRequestsTab(mount, suppliers) {
  mount.innerHTML = `
    <section class="ab-stack-4">
      <div class="ab-pagehead-row">
        <div>
          <h3>Change requests</h3>
          <p class="ab-body-sm ab-muted">Soft changes partners asked for that the supplier could not apply online. The supplier was e-mailed; once it answers, finalize or reject the request — the partner is told the outcome.</p>
        </div>
        <div class="ab-field">
          <label for="bo-cr-status">Status</label>
          <select class="ab-select" id="bo-cr-status">
            ${CHANGE_REQUEST_STATUSES.map((s) => `<option value="${esc(s.value)}"${s.value === 'in_progress' ? ' selected' : ''}>${esc(s.label)}</option>`).join('')}
          </select>
        </div>
      </div>
      <div id="bo-cr-host"></div>
    </section>`;

  const host = $('#bo-cr-host', mount);
  const select = $('#bo-cr-status', mount);
  const reload = () => loadChangeRequests(host, select.value, suppliers, reload);
  select.addEventListener('change', reload);
  await reload();
}

async function loadChangeRequests(host, status, suppliers, reload) {
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '85%', '90%', '75%'])}</div>`;
  try {
    const res = await api.backoffice.changeRequests({ status, limit: 100 });
    const rows = res.change_requests || [];
    if (rows.length === 0) {
      host.innerHTML = emptyState('No change requests', status === 'in_progress'
        ? 'Nothing is waiting for a supplier answer.'
        : 'No change request has this status.', 'check');
      return;
    }
    host.innerHTML = `
      <div class="ab-card ab-card--pad">
        <div class="ab-tablewrap">
          <table class="ab-table">
            <thead>
              <tr>
                <th>Itinerary</th>
                <th>Change</th>
                <th>Supplier</th>
                <th>Delivery</th>
                <th>Status</th>
                <th>Filed</th>
                <th class="ab-num">Actions</th>
              </tr>
            </thead>
            <tbody>
              ${rows.map((cr) => `
                <tr>
                  <td data-label="Itinerary">
                    <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-mono" data-cr-itin="${esc(cr.itinerary_id)}">${esc(cr.itinerary_id)}</button>
                    <span class="ab-mono ab-caption">${esc(cr.change_request_id)}</span>
                  </td>
                  <td data-label="Change">
                    ${changeRequestSummary(cr)}
                    ${cr.message ? `<span class="ab-caption ab-muted">${esc(cr.message)}</span>` : ''}
                  </td>
                  <td data-label="Supplier"><span class="ab-mono">${esc(cr.supplier_code || '—')}</span></td>
                  <td data-label="Delivery">
                    ${emailBadge(cr)}
                    ${(cr.email_recipients || []).length ? `<span class="ab-caption">${esc(cr.email_recipients.join(', '))}</span>` : ''}
                    ${cr.email_error ? `<span class="ab-caption ab-muted">${esc(cr.email_error)}</span>` : ''}
                    ${cr.supplier_error ? `<span class="ab-caption ab-muted">API: ${esc(cr.supplier_error)}</span>` : ''}
                  </td>
                  <td data-label="Status">
                    ${changeRequestBadge(cr.status)}
                    ${cr.resolved_by ? `<span class="ab-caption">${esc(cr.resolved_by)} · ${esc(fmtDateTime(cr.resolved_at))}</span>` : ''}
                    ${cr.resolution_note ? `<span class="ab-caption ab-muted">${esc(cr.resolution_note)}</span>` : ''}
                  </td>
                  <td class="ab-nowrap ab-caption" data-label="Filed">${esc(fmtDateTime(cr.created_at))}</td>
                  <td class="ab-num" data-label="Actions">
                    ${cr.status === 'in_progress' ? `
                      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-cr-resend="${esc(cr.change_request_id)}">${icon('send')}<span>Resend</span></button>
                      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-cr-settle="${esc(cr.change_request_id)}">${icon('check')}<span>Settle</span></button>`
                      : '<span class="ab-muted">—</span>'}
                  </td>
                </tr>
              `).join('')}
            </tbody>
          </table>
        </div>
        ${res.total > rows.length ? `<p class="ab-caption ab-muted">Showing ${fmtNumber(rows.length)} of ${fmtNumber(res.total)}.</p>` : ''}
      </div>`;

    $$('[data-cr-itin]', host).forEach((btn) => {
      btn.addEventListener('click', () => openBookingDrawer(btn.dataset.crItin, suppliers));
    });
    $$('[data-cr-resend]', host).forEach((btn) => {
      btn.addEventListener('click', async () => {
        btn.disabled = true;
        try {
          const out = await api.backoffice.resendChangeRequest(btn.dataset.crResend);
          const st = (out.change_request && out.change_request.email_status) || '';
          toast(st === 'sent' ? 'Supplier e-mail sent again' : `Supplier e-mail ${humanize(st || 'not sent')}`, st === 'sent' ? 'success' : 'info');
          reload();
        } catch (err) {
          btn.disabled = false;
          toast(err.message || 'Failed to resend the supplier e-mail', 'danger');
        }
      });
    });
    $$('[data-cr-settle]', host).forEach((btn) => {
      const cr = rows.find((r) => r.change_request_id === btn.dataset.crSettle);
      btn.addEventListener('click', () => openSettleChangeRequestDialog(cr, reload));
    });
  } catch (err) {
    host.innerHTML = errorState('Failed to load change requests', err.message);
  }
}

function openSettleChangeRequestDialog(cr, onDone) {
  const writes = (cr.room_index == null || Number(cr.room_index) === 0) && (cr.type === 'guest_name' || cr.type === 'special_request');
  const overlay = openOverlay({
    title: `Settle change request — ${cr.itinerary_id}`,
    body: `
      <form id="bo-cr-form" class="ab-stack-4" novalidate>
        <div class="ab-card ab-card--pad bo-inset">
          <p class="ab-body-sm">${changeRequestSummary(cr)}</p>
          ${cr.message ? `<p class="ab-caption ab-muted">${esc(cr.message)}</p>` : ''}
          ${writes ? '<p class="ab-caption">Finalizing writes this change onto the booking record.</p>' : ''}
        </div>
        <div class="ab-field">
          <label for="bo-cr-outcome">Outcome</label>
          <select class="ab-select" id="bo-cr-outcome" name="status">
            <option value="finalized">Finalized — the supplier applied the change</option>
            <option value="rejected">Rejected — the supplier cannot apply it</option>
          </select>
        </div>
        <div class="ab-field">
          <label for="bo-cr-note">Note to the partner</label>
          <textarea class="ab-textarea" id="bo-cr-note" name="note" rows="3" maxlength="2000" placeholder="What the supplier answered"></textarea>
        </div>
        <div class="bo-modal-actions">
          <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
          <button type="submit" class="ab-btn ab-btn--brand" id="bo-cr-submit">${icon('check')}<span>Settle request</span></button>
        </div>
      </form>`,
  });
  const form = $('#bo-cr-form', overlay.body);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const submit = $('#bo-cr-submit', form);
    submit.disabled = true;
    try {
      await api.backoffice.resolveChangeRequest(cr.change_request_id, {
        status: $('#bo-cr-outcome', form).value,
        note: $('#bo-cr-note', form).value.trim(),
      });
      toast('Change request settled', 'success');
      overlay.close();
      if (onDone) onDone();
    } catch (err) {
      submit.disabled = false;
      toast(err.message || 'Failed to settle the change request', 'danger');
    }
  });
}

/* ==========================================================================
   Amendments (PROD-248): partner changes made by rebooking. The ones that
   need a human: the original could not be cancelled (the guest holds two
   bookings), or the change waits for its replacement's confirmation.
   ========================================================================== */

const AMENDMENT_STATUSES = [
  { value: 'attention', label: 'Needs attention' },
  { value: 'new_booked_old_cancel_unknown', label: 'Original not cancelled' },
  { value: 'awaiting_new_confirmation', label: 'Awaiting confirmation' },
  { value: 'completed', label: 'Completed' },
  { value: 'failed', label: 'Failed' },
  { value: '', label: 'All' },
];

function amendmentBadge(status) {
  const variant = status === 'completed' ? 'ab-badge--success'
    : status === 'failed' ? 'ab-badge--info'
      : status === 'new_booked_old_cancel_unknown' ? 'ab-badge--danger' : 'ab-badge--warning';
  const label = status === 'new_booked_old_cancel_unknown' ? 'Original not cancelled' : humanize(status || '');
  return `<span class="ab-badge ${variant}">${esc(label)}</span>`;
}

async function renderAmendmentsTab(mount, suppliers) {
  mount.innerHTML = `
    <section class="ab-stack-4">
      <div class="ab-pagehead-row">
        <div>
          <h3>Amendments</h3>
          <p class="ab-body-sm ab-muted">Partner changes made by booking the new stay first and cancelling the original after. "Original not cancelled" means the guest holds two bookings: cancel or settle the original at the supplier (a Salesforce case is opened for each).</p>
        </div>
        <div class="ab-field">
          <label for="bo-am-status">Status</label>
          <select class="ab-select" id="bo-am-status">
            ${AMENDMENT_STATUSES.map((s) => `<option value="${esc(s.value)}"${s.value === 'attention' ? ' selected' : ''}>${esc(s.label)}</option>`).join('')}
          </select>
        </div>
      </div>
      <div id="bo-am-host"></div>
    </section>`;
  const host = $('#bo-am-host', mount);
  const select = $('#bo-am-status', mount);
  const reload = () => loadAmendments(host, select.value, suppliers);
  select.addEventListener('change', reload);
  await reload();
}

async function loadAmendments(host, status, suppliers) {
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '85%', '90%', '75%'])}</div>`;
  try {
    const res = await api.backoffice.bookingChanges({ status, limit: 100 });
    const rows = res.changes || [];
    if (rows.length === 0) {
      host.innerHTML = emptyState('No amendments', status === 'attention'
        ? 'Nothing needs an operator.'
        : 'No amendment has this status.', 'check');
      return;
    }
    host.innerHTML = `
      <div class="ab-card ab-card--pad">
        <div class="ab-tablewrap">
          <table class="ab-table">
            <thead>
              <tr>
                <th>Original</th>
                <th>Replacement</th>
                <th>Client</th>
                <th class="ab-num">Sold / new</th>
                <th>Status</th>
                <th>Requested</th>
              </tr>
            </thead>
            <tbody>
              ${rows.map((c) => `
                <tr>
                  <td data-label="Original">
                    <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-mono" data-am-itin="${esc(c.old_itinerary_id)}">${esc(c.old_itinerary_id)}</button>
                    <span class="ab-mono ab-caption">${esc(c.change_id)}</span>
                  </td>
                  <td data-label="Replacement">
                    ${c.new_itinerary_id
    ? `<button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-mono" data-am-itin="${esc(c.new_itinerary_id)}">${esc(c.new_itinerary_id)}</button>`
    : '<span class="ab-muted">—</span>'}
                  </td>
                  <td data-label="Client"><span class="ab-mono">${esc(c.client_id || 'portal')}</span></td>
                  <td class="ab-num" data-label="Sold / new">
                    ${c.old_total != null ? esc(fmtMoney(c.old_total, c.old_currency)) : '—'}
                    <span class="ab-caption">${c.new_total != null ? esc(fmtMoney(c.new_total, c.new_currency)) : '—'}</span>
                  </td>
                  <td data-label="Status">
                    ${amendmentBadge(c.status)}
                    ${c.error_message ? `<span class="ab-caption ab-muted">${esc(c.error_message)}</span>` : ''}
                  </td>
                  <td class="ab-nowrap ab-caption" data-label="Requested">${esc(fmtDateTime(c.created_at))}</td>
                </tr>
              `).join('')}
            </tbody>
          </table>
        </div>
        ${res.total > rows.length ? `<p class="ab-caption ab-muted">Showing ${fmtNumber(rows.length)} of ${fmtNumber(res.total)}.</p>` : ''}
      </div>`;
    $$('[data-am-itin]', host).forEach((btn) => {
      btn.addEventListener('click', () => openBookingDrawer(btn.dataset.amItin, suppliers));
    });
  } catch (err) {
    host.innerHTML = errorState('Failed to load amendments', err.message);
  }
}
