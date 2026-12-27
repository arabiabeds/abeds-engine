/* ============================================================================
   pages-backoffice-drawer.js — the Booking Inspector / Ops drawer
   ----------------------------------------------------------------------------
   One booking, cross-tenant: its lines, the financial ledger, HCN, guest
   details, property notifications, cancellation (whole, or room by room —
   pages-backoffice-rooms.js) and the raw JSON. Every
   section is a pure render*(…) builder; attachDrawerEvents() wires them.
   Loaded with pages-backoffice.js, never from an eager module.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtMoney, fmtDateRange, fmtDateTime, nightsBetween, humanize, dataStrip,
  fmtParty, bookingPassengerRows, fmtBoard, bookingAdults, bookingChildrenAges, rateTermsHTML,
  skeletonLines, errorState, alertStrip, statusPill, openOverlay, openConfirm, toast, jsonView,
  isPartlyCancelled, BED_NOTE, refundBadge,
} from './core.js';
import { navigate } from './router.js';
import { resolveSupplierCaps, loadFXRates, convertAmount, calcPreviewSAR } from './pages-backoffice.js';
import { openRebookModal, openAddLineModal, openEditLineHCNModal } from './pages-backoffice-modals.js';
import {
  roomCancelGate, renderRoomsSection, attachRoomsSection, openRoomCancelDialog, roomCancelError,
  refundSplit, wholeCancelConfirmText, wholeCancelResultText,
} from './pages-backoffice-rooms.js';

/* ==========================================================================
   Booking Inspector / Ops Drawer (Modal Overlay)
   ========================================================================== */

/**
 * The booking inspector. Imported only by pages-backoffice.js, which opens it
 * from its bookings table and from the ?itinerary= deep link. An import from an
 * eager module would pull the whole back-office back into the graph app.js
 * keeps it out of (see `lazyPage`).
 */
export async function openBookingDrawer(itineraryID, suppliers) {
  const container = document.createElement('div');
  container.className = 'ab-stack-4';
  container.innerHTML = skeletonLines(6, ['100%', '80%', '95%', '70%', '85%', '60%']);

  const overlay = openOverlay({
    title: `Itinerary ${itineraryID}`,
    body: container,
    wide: true,
  });
  try {
    const [res] = await Promise.all([api.backoffice.booking(itineraryID), loadFXRates()]);
    const b = res.booking || res;
    // A multi-room booking's room cancellations (in flight, unknown, settled):
    // what the Rooms card and the "Cancel rooms" gate read. null = unreadable.
    let rcRows = [];
    if ((b.rooms || []).length > 1) {
      try {
        rcRows = (await api.backoffice.bookingRoomCancellations(b.itinerary_id || itineraryID)).room_cancellations || [];
      } catch (err) {
        console.warn('Failed to load room cancellations', err);
        rcRows = null;
      }
    }
    const model = drawerModel(b, suppliers, rcRows);
    container.innerHTML = renderDrawerShell(b, model, suppliers);
    attachDrawerEvents(container, b, model, suppliers, overlay);
  } catch (err) {
    container.innerHTML = errorState('Could not retrieve booking details', err.message);
  }
}

/**
 * Everything the drawer's sections and its event handlers both need, derived
 * once from the booking: the resolved supplier capabilities, the fulfillment
 * lines and the SAR ledger totals. Pure — no DOM, no fetch — so a section
 * renderer (and the numbers it prints) can be reasoned about on its own.
 */
function drawerModel(b, suppliers, rcRows = []) {
  const capsResult = resolveSupplierCaps(b.supplier_code, suppliers);
  const lines = b.lines || [];
  const activeLines = lines.filter((l) => l.is_active !== false && l.status !== 'CANCELLED');
  // calcPreviewSAR is null for a currency with no rate, so the fallbacks are
  // explicit: a missing rate contributes nothing rather than NaN.
  const totalActiveCostSAR = activeLines.reduce((sum, l) => sum + (l.cost_sar || calcPreviewSAR(l.cost, l.cost_currency) || 0), 0);
  const saleSAR = b.sale_sar || calcPreviewSAR(b.total_amount, b.currency) || 0;
  const marginSAR = saleSAR - totalActiveCostSAR;
  const model = {
    caps: capsResult.capabilities,
    supplierName: capsResult.supplier.name || 'Expedia',
    nights: b.nights || nightsBetween(b.checkin_date, b.checkout_date),
    lines,
    totalActiveCostSAR,
    saleSAR,
    marginSAR,
    marginPct: saleSAR > 0 ? ((marginSAR / saleSAR) * 100).toFixed(1) : '0.0',
    rcRows,
  };
  model.roomCancel = roomCancelGate(b, model, rcRows);
  return model;
}

/**
 * The drawer's markup: one function per section, composed here. The sections are
 * pure string builders over (booking, model), so a change to one cannot reach
 * another and none of them can bind an event or issue a fetch by accident —
 * which is what the 583-line original made easy.
 */
function renderDrawerShell(b, m, suppliers) {
  return `
      <div class="ab-stack-6">
        ${renderDrawerHead(b, m)}
        ${renderRoomsSection(b, m.rcRows, m.roomCancel)}
        ${renderLinesSection(b, m, suppliers)}
        ${renderHCNSection(b, m)}
        ${renderGuestSection(b, m)}
        ${renderRateTermsSection(b)}
        ${renderNotificationsSection(m)}
        ${renderCancellationSection(b, m)}
        ${renderRawJSONSection(b)}
      </div>`;
}

/** Banner, booking/supplier reference codes and the capability pill. */
function renderDrawerHead(b, m) {
  const { caps, supplierName, nights } = m;
  return `
        <!-- Header Banner & Status Strip -->
        <div class="ab-pagehead-row ab-pagehead-row--top">
          <div class="ab-stack-1">
            <p class="ab-eyebrow">${esc(supplierName)} Reservation</p>
            <h2>${esc(b.property_name || b.property_id)}</h2>
            <p class="ab-body-sm ab-muted">
              ${esc(b.room_name || 'Standard Room')} &middot; ${fmtDateRange(b.checkin_date, b.checkout_date)} (${nights} nights, ${esc(fmtParty(bookingAdults(b), bookingChildrenAges(b)))})
            </p>${drawerBedHTML(b)}
          </div>
          <div class="ab-stack-2 ab-items-end">
            ${b.create_follow_up ? statusPill('CONFIRMING') : statusPill(b.status)}
            ${b.refundability || b.refundable != null ? refundBadge(b.refundability, b.refundable) : ''}
            <span class="ab-badge ab-badge--outline">${isPartlyCancelled(b) ? 'Sold' : 'Rate'}: ${fmtMoney(b.total_amount, b.currency)}</span>
            ${isPartlyCancelled(b) && b.active_total_amount != null
              ? `<span class="ab-badge ab-badge--warning" data-active-total>Remaining (live rooms): ${fmtMoney(b.active_total_amount, b.currency)}</span>`
              : ''}
            <a class="ab-btn ab-btn--sm ab-btn--outline" href="/admin/sessions?itinerary_id=${encodeURIComponent(b.itinerary_id)}" data-link>${icon('activity')}<span>Session log</span></a>
          </div>
        </div>

        <!-- Booking Codes & Supplier References Card -->
        <div class="ab-card ab-card--pad bo-panel--sunken">
          ${dataStrip([
            { label: 'Booking / Itinerary Code', html: `<span class="ab-mono">${esc(b.itinerary_id)}</span>`, big: true },
            { label: 'Agency / Client Reference', html: `<span class="ab-mono">${esc(b.affiliate_reference_id || b.client_id || b.booking_id || '—')}</span>` },
            { label: 'Master HCN', html: `<span class="ab-mono">${
              b.hcn
                ? `<span class="ab-badge ab-badge--success">${icon('check', 'ab-i--xs')} ${esc(b.hcn)}</span>`
                : `<span class="ab-badge ab-badge--warning">${icon('alert-circle', 'ab-i--xs')} No Master HCN</span>`
            }</span>` },
            { label: 'Primary Supplier', html: `<span class="ab-badge ab-badge--outline">${esc(supplierName)}</span>` },
          ])}
        </div>

        ${renderCreateFollowUp(b)}

        ${b.on_behalf ? `<div class="ab-alert" role="note" data-on-behalf>
          ${icon('user', 'ab-i--md')}
          <span><strong class="ab-alert-title">Booked on behalf of an agency</strong>
            <span data-on-behalf-line>Booked for ${esc(b.on_behalf.agency_name)} by operator ${esc(b.on_behalf.operator)}</span>,
            <span data-on-behalf-owner>attached to ${esc(b.on_behalf.owner_name)}</span>.</span>
        </div>` : ''}

        ${(b.operator_actions || []).length ? `<div class="ab-alert" role="note" data-operator-actions>
          ${icon('user', 'ab-i--md')}
          <div><strong class="ab-alert-title">Operator actions on the agency's booking</strong>
            ${b.operator_actions.map((a) => `<div data-operator-action>${esc(operatorActionText(a))}</div>`).join('')}</div>
        </div>` : ''}

        <!-- Capability Matrix Indicator Pill -->
        <div class="ab-card ab-card--pad bo-dashed">
          <div class="ab-pagehead-row ab-pagehead-row--center">
            <span class="ab-caption">
              <strong>${esc(supplierName)} Capabilities:</strong>
              ${caps.hotel_messaging ? '<span class="ab-badge ab-badge--success">Messaging</span> ' : ''}
              ${caps.property_notifications ? '<span class="ab-badge ab-badge--info">Notifs</span> ' : ''}
              ${caps.hcn_management ? '<span class="ab-badge ab-badge--brand">HCN Ops</span> ' : ''}
              ${caps.cancel_penalty_quote ? '<span class="ab-badge ab-badge--warning">Penalty Quote</span> ' : ''}
              ${caps.guest_editing ? '<span class="ab-badge ab-badge--success">Guest Edit</span> ' : ''}
              ${caps.partial_cancellation ? '<span class="ab-badge ab-badge--info">Partial Cancel</span> ' : ''}
            </span>
          </div>
        </div>`;
}

/** A BOOKING row whose unknown create outcome is being confirmed with the
    supplier (Expedia TR7): when it came back unknown, the next retrieve, the
    retrieves made and our reference at the supplier. Empty otherwise. */
function renderCreateFollowUp(b) {
  const f = b.create_follow_up;
  if (!f) return '';
  return `<div class="ab-alert ab-alert--warning" role="note" data-create-follow-up>
          ${icon('clock', 'ab-i--md')}
          <div><strong class="ab-alert-title">Being confirmed with the supplier</strong>
            <span>The supplier's answer to the create was unknown. It is retrieved up to three times within 90 seconds; nothing is cancelled or booked again automatically.</span>
            ${dataStrip([
              { label: 'Unknown since', value: f.create_unknown_at ? fmtDateTime(f.create_unknown_at) : 'Create still in flight' },
              { label: 'Next retrieve', value: f.next_retrieve_at ? fmtDateTime(f.next_retrieve_at) : '—' },
              { label: 'Retrieves made', value: String(Number(f.retrieves_made) || 0) },
              { label: 'Supplier reference', html: `<span class="ab-mono" data-follow-up-ref>${esc(f.lookup_key || '—')}</span>` },
            ])}
          </div>
        </div>`;
}

/** The fulfillment ledger: every line, plus the financial footer. */
function renderLinesSection(b, m, suppliers) {
  const { lines } = m;
  return `
        <!-- Fulfillment Lines Section -->
        <div class="ab-card ab-card--pad">
          <div class="ab-stack-4">
            <div class="ab-pagehead-row ab-pagehead-row--center">
              <div>
                <h4 class="ab-heading-icon">
                  ${icon('layers', 'ab-i--sm')} Fulfillment Lines
                </h4>
                <p class="ab-caption ab-muted">Multi-supplier fulfillment ledger, room allocations and rebooking traces.</p>
              </div>
              <div class="ab-btnrow">
                <span class="ab-badge ab-badge--outline">${lines.length} ${lines.length === 1 ? 'Line' : 'Lines'}</span>
                <button type="button" class="ab-btn ab-btn--brand ab-btn--sm" id="bo-add-line-btn">
                  ${icon('plus')}<span>Add New Line</span>
                </button>
              </div>
            </div>

            ${lines.length === 0
              ? `<div class="ab-card ab-card--pad ab-muted bo-inset bo-inset--center">
                  <p class="ab-body-sm">No fulfillment lines attached. Click <strong>Add New Line</strong> to assign a supplier.</p>
                </div>`
              : `<div class="ab-stack">
                  ${lines.map((line, idx) => renderLineCard(line, idx, b, suppliers)).join('')}
                </div>`
            }

            ${renderFinancialLedger(b, m)}
          </div>
        </div>`;
}

/** One fulfillment line: supplier, HCN, rebook lineage, costs and actions. */
function renderLineCard(line, idx, b, suppliers) {
  const lineNum = line.line_number || (idx + 1);
  const lineCaps = resolveSupplierCaps(line.supplier_code, suppliers);
  const lineSupplierName = lineCaps.supplier.name || line.supplier_code || 'Expedia';
  const isActive = line.is_active !== false && line.status !== 'CANCELLED';
  const costSAR = line.cost_sar || calcPreviewSAR(line.cost, line.cost_currency) || 0;
  const costUSD = line.cost_usd || convertAmount(line.cost, line.cost_currency, 'USD') || 0;
  const costEUR = line.cost_eur || convertAmount(line.cost, line.cost_currency, 'EUR') || 0;
  // A multi-room line says so in its header, without reading the details strip.
  const roomCount = Number(line.room_count) || ((b.lines || []).length === 1 ? (b.rooms || []).length : 0);

  return `
    <div class="ab-card ab-card--pad bo-line-card ${!isActive ? 'bo-line-card--inactive' : ''}">
      <div class="ab-stack">
        <!-- Line Header -->
        <div class="ab-pagehead-row ab-pagehead-row--center">
          <div class="ab-inline ab-wrap">
            <span class="ab-badge ab-badge--brand">Line #${lineNum}</span>
            ${roomCount > 1 ? `<span class="ab-badge ab-badge--info" data-line-rooms>${icon('bed', 'ab-i--xs')} ${roomCount} rooms</span>` : ''}
            <span class="ab-badge ab-badge--outline">${esc(lineSupplierName)}</span>
            ${line.supplier_account_code
              ? `<span class="ab-badge ab-badge--outline" data-line-account title="Booked through this supplier account (not the supplier's main login)">${icon('key', 'ab-i--xs')} Account: <span class="ab-mono">${esc(line.supplier_account_code)}</span></span>`
              : ''
            }
            ${line.supplier_ref_id
              ? `<span class="ab-badge ab-badge--outline" title="Supplier Booking Reference">${icon('tag', 'ab-i--xs')} Supplier Ref: <span class="ab-mono">${esc(line.supplier_ref_id)}</span></span>`
              : ''
            }
            ${isActive
              ? `<span class="ab-badge ab-badge--success">${icon('check', 'ab-i--xs')} Active &bull; Confirmed</span>`
              : `<span class="ab-badge ab-badge--outline">${icon('x', 'ab-i--xs')} Inactive &bull; ${esc(line.status || 'Cancelled')}</span>`
            }
          </div>

          <!-- Line HCN Badge & Quick Edit -->
          <div class="ab-inline">
            ${line.hcn
              ? `<span class="ab-badge ab-badge--brand" title="Hotel Confirmation Number (Line HCN)">${icon('hash', 'ab-i--xs')} Line HCN: <strong class="ab-mono">${esc(line.hcn)}</strong></span>`
              : `<span class="ab-badge ab-badge--warning" title="No Line HCN">${icon('alert-circle', 'ab-i--xs')} No Line HCN</span>`
            }
            <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-edit-line-hcn="${line.id}" title="Edit Line HCN">
              ${icon('edit-2')}<span>Edit HCN</span>
            </button>
          </div>
        </div>

        <!-- Rebook Lineage Strip -->
        ${line.rebooked_from_line_id
          ? `<div class="ab-card ab-card--pad bo-callout bo-callout--brand bo-callout--sm">
              <span class="ab-caption">
                <strong>🔄 Rebooked from Line #${line.rebooked_from_line_id}</strong>
                ${line.rebook_reason ? `&middot; Reason: <em>${esc(line.rebook_reason)}</em>` : ''}
                ${line.rebooked_by ? `&middot; By: <span class="ab-mono">${esc(line.rebooked_by)}</span>` : ''}
                ${line.rebook_type ? `&middot; Type: <span class="ab-badge ab-badge--outline">${esc(line.rebook_type)}</span>` : ''}
              </span>
            </div>`
          : ''
        }

        <!-- Line Details & Multi-Currency -->
        ${dataStrip([
          // Room and board are two segments: one segment's value is a single
          // ellipsised line, which cut the board off behind a long room name.
          { label: 'Room', value: line.room_name || line.room_id || 'Standard Room', grow: true },
          { label: 'Board', value: fmtBoard(line.board_type) || 'Board not recorded' },
          { label: 'Room Count', value: `${line.room_count || 1} room(s)` },
          { label: 'Original Cost', value: fmtMoney(line.cost, line.cost_currency || 'USD') },
          { label: 'Base SAR Cost', html: `<span class="ab-text-brand">${fmtMoney(costSAR, 'SAR')} (Base)</span>`, big: true },
        ])}

        <!-- Reference Currencies & Actions Footer -->
        <div class="ab-pagehead-row bo-line-foot">
          <span class="ab-caption ab-muted">
            Ref: USD ${fmtMoney(costUSD, 'USD')} &middot; EUR ${fmtMoney(costEUR, 'EUR')}
            ${line.supplier_ref_id ? ` &middot; Ref: <span class="ab-mono">${esc(line.supplier_ref_id)}</span>` : ''}
          </span>

          ${isActive && b.status !== 'CANCELLED'
            ? `<div class="ab-btnrow">
                <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-rebook-line="${line.id}">
                  ${icon('rotate-ccw')}<span>Rebook / Switch Supplier</span>
                </button>
                <button type="button" class="ab-btn ab-btn--danger ab-btn--sm" data-cancel-line="${line.id}">
                  ${icon('x')}<span>Cancel Line</span>
                </button>
              </div>`
            : ''
          }
        </div>
      </div>
    </div>
  `;
}

/** The lines card's footer: revenue, active cost and margin, all in SAR. */
function renderFinancialLedger(b, m) {
  const { totalActiveCostSAR, saleSAR, marginSAR, marginPct } = m;
  return `
    <!-- Financial Summary Ledger Footer -->
    <div class="ab-card ab-card--pad bo-ledger">
      <div class="ab-stack-3">
        <div class="ab-pagehead-row ab-pagehead-row--center">
          <div>
            <h4 class="ab-heading-icon">
              ${icon('pie-chart', 'ab-i--sm')} Multi-Currency Financial Ledger
            </h4>
            <p class="ab-caption ab-muted">Real-time revenue, active cost reconciliation &amp; gross profit in SAR (Base).</p>
          </div>
          <div class="ab-badge ab-badge--lg ${marginSAR >= 0 ? 'ab-badge--success' : 'ab-badge--danger'}">
            <strong>${marginSAR >= 0 ? '+' : ''}${marginPct}% Margin</strong>
          </div>
        </div>
        ${dataStrip([
          {
            label: 'Selling Price (Customer)',
            html: `<span class="ab-strong">${fmtMoney(b.total_amount, b.currency)}</span>${b.currency !== 'SAR' ? ` <span class="ab-caption ab-muted">(${fmtMoney(saleSAR, 'SAR')})</span>` : ''}`,
          },
          { label: 'Total Active Cost (SAR)', html: `<span class="ab-warning">${fmtMoney(totalActiveCostSAR, 'SAR')}</span>` },
          {
            label: 'Gross Profit (SAR Base)',
            html: `<span class="${marginSAR >= 0 ? 'ab-success' : 'ab-danger'}">${fmtMoney(marginSAR, 'SAR')}</span>`,
            big: true,
          },
        ])}
      </div>
    </div>`;
}

/** Master HCN, or the reason the supplier has no HCN operations. */
function renderHCNSection(b, m) {
  const { caps, supplierName } = m;
  return `
        <!-- HCN Management Section (Gated by hcn_management) -->
        ${caps.hcn_management
          ? `<div class="ab-card ab-card--pad">
              <div class="ab-stack-3">
                <div class="ab-pagehead-row">
                  <div>
                    <h4 class="ab-heading-icon">${icon('hash', 'ab-i--sm')} Hotel Confirmation Number (HCN)</h4>
                    <p class="ab-caption ab-muted">Supplier locator reference received from provider or assigned by operator.</p>
                  </div>
                  ${b.hcn
                    ? `<span class="ab-badge ab-badge--success">${icon('check', 'ab-i--xs')} ${esc(b.hcn)}</span>`
                    : `<span class="ab-badge ab-badge--warning">${icon('alert-circle', 'ab-i--xs')} Unassigned</span>`
                  }
                </div>
                <form id="bo-hcn-form" class="ab-btnrow" novalidate>
                  <div class="ab-inputwrap ab-grow">
                    ${icon('hash')}
                    <input class="ab-input ab-mono" id="bo-hcn-input" name="hcn" type="text" placeholder="e.g. EXP-CONF-12345" value="${esc(b.hcn || '')}">
                  </div>
                  <button type="submit" class="ab-btn ab-btn--brand">${icon('save')}<span>Save HCN</span></button>
                </form>
              </div>
            </div>`
          : `<div class="ab-card ab-card--pad ab-muted">
              <p class="ab-body-sm">${icon('info')} HCN management is disabled in ${esc(supplierName)} capabilities.</p>
            </div>`
        }`;
}

/** The hotel's remarks and the itemised taxes the booking was made with
    (rate_terms) -- what a supplier asks to be shown after booking too. ''
    when the supplier stated neither. */
function renderRateTermsSection(b) {
  const html = rateTermsHTML(b, b.currency);
  if (!html) return '';
  return `
        <div class="ab-card ab-card--pad">
          <div class="ab-stack-3">
            <h4 class="ab-heading-icon">${icon('info', 'ab-i--sm')} Hotel Remarks, Taxes &amp; Fees</h4>
            ${html}
          </div>
        </div>`;
}

/** Guest names, contact details and special instructions. */
function renderGuestSection(b, m) {
  const { caps } = m;
  return `
        <!-- Guest Details & Editing (Gated by guest_editing) -->
        <div class="ab-card ab-card--pad">
          <div class="ab-stack-3">
            <div class="ab-pagehead-row">
              <h4 class="ab-heading-icon">${icon('user', 'ab-i--sm')} Guest &amp; Instructions</h4>
              ${!caps.guest_editing ? '<span class="ab-badge ab-badge--outline">Read-Only</span>' : ''}
            </div>
            ${b.status === 'CANCELLED'
              ? alertStrip('This reservation is cancelled. Guest details are locked.', 'neutral')
              : ''
            }
            <div class="ab-kv" id="bo-passengers">
              ${bookingPassengerRows(
                b,
                [b.guest?.first_name || b.customer_first_name, b.guest?.last_name || b.customer_last_name].filter(Boolean).join(' ')
              )
                .map((row) => `<div class="ab-kv-row"><span class="ab-kv-k">${esc(row.label)}</span><span class="ab-kv-v">${esc(row.value)}</span></div>`)
                .join('')}
            </div>
            <form id="bo-guest-form" novalidate ${b.status === 'CANCELLED' || !caps.guest_editing ? 'inert' : ''}>
              <div class="ab-searchgrid">
                <div class="ab-field">
                  <label for="bog-fn">First Name</label>
                  <input class="ab-input" id="bog-fn" name="first_name" value="${esc(b.guest?.first_name || b.customer_first_name || '')}" required>
                </div>
                <div class="ab-field">
                  <label for="bog-ln">Last Name</label>
                  <input class="ab-input" id="bog-ln" name="last_name" value="${esc(b.guest?.last_name || b.customer_last_name || '')}" required>
                </div>
                <div class="ab-field">
                  <label for="bog-email">Email</label>
                  <input class="ab-input" id="bog-email" name="email" type="email" value="${esc(b.guest?.email || b.customer_email || '')}" required>
                </div>
                <div class="ab-field">
                  <label for="bog-phone">Phone</label>
                  <input class="ab-input" id="bog-phone" name="phone" type="tel" value="${esc(b.guest?.phone || b.customer_phone || '')}">
                </div>
                <div class="ab-field ab-field--full">
                  <label for="bog-notes">Special Instructions</label>
                  <textarea class="ab-input" id="bog-notes" name="special_instructions" rows="2">${esc(b.special_instructions || '')}</textarea>
                </div>
              </div>
              ${caps.guest_editing && b.status !== 'CANCELLED'
                ? `<div class="ab-btnrow bo-modal-actions">
                    <button type="submit" class="ab-btn ab-btn--brand">${icon('check')}<span>Update Guest Details</span></button>
                  </div>`
                : ''
              }
            </form>
          </div>
        </div>`;
}

/** Property operational instructions, loaded on demand by the button inside. */
function renderNotificationsSection(m) {
  const { caps } = m;
  return `
        <!-- Property Operational Notifications (Gated by property_notifications) -->
        ${caps.property_notifications
          ? `<div class="ab-card ab-card--pad">
              <div class="ab-stack-3">
                <div class="ab-pagehead-row">
                  <h4 class="ab-heading-icon">${icon('key', 'ab-i--sm')} Property Operational Instructions</h4>
                  <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" id="bo-fetch-notifs-btn">
                    ${icon('rotate-ccw')}<span>Load Notifications</span>
                  </button>
                </div>
                <div id="bo-notifs-list">
                  <p class="ab-body-sm ab-muted">Click to query real-time property instructions (door codes, parking access, check-in guide).</p>
                </div>
              </div>
            </div>`
          : ''
        }`;
}

/** Penalty quote and the cancel control. */
function renderCancellationSection(b, m) {
  const { caps, roomCancel } = m;
  const partly = isPartlyCancelled(b);
  return `
        <!-- Cancellation & Penalty Management (Core + cancel_penalty_quote) -->
        <div class="ab-card ab-card--pad ${b.status === 'CANCELLED' ? 'bo-card--dimmed' : ''}">
          <div class="ab-stack-3">
            <div class="ab-pagehead-row">
              <div>
                <h4 class="ab-heading-icon">${icon('alert-triangle', 'ab-i--sm')} Cancellation Management</h4>
                <p class="ab-caption ab-muted">Check live penalties, quote refund amount and execute cancellation.</p>
              </div>
            </div>
            ${b.status === 'CANCELLED'
              ? `${alertStrip('This itinerary is already CANCELLED.', 'danger')}${retailSettleHTML(b)}`
              : `<div class="ab-stack-3">
                  ${caps.cancel_penalty_quote
                    ? `<div id="bo-penalty-quote-mount">
                        <button type="button" class="ab-btn ab-btn--outline" id="bo-calc-penalty-btn">
                          ${icon('dollar-sign')}<span>Calculate Cancellation Penalties &amp; Refund</span>
                        </button>
                      </div>`
                    : ''
                  }
                  ${partly ? alertStrip('Some rooms are already cancelled. Execute Cancellation cancels the remaining rooms and the booking.', 'neutral') : ''}
                  ${partly ? retailSettleHTML(b) : ''}
                  <div class="ab-btnrow">
                    <button type="button" class="ab-btn ab-btn--danger" id="bo-cancel-booking-btn">
                      ${icon('trash-2')}<span>Execute Cancellation</span>
                    </button>
                    ${roomCancel.show
                      ? `<button type="button" class="ab-btn ab-btn--outline" id="bo-cancel-rooms-btn" data-cancel-rooms${roomCancel.enabled ? '' : ` disabled aria-disabled="true" aria-describedby="bo-cancel-rooms-why"`}>
                          ${icon('bed')}<span>Cancel rooms</span>
                        </button>`
                      : ''}
                  </div>
                  ${roomCancel.show && !roomCancel.enabled
                    ? `<p class="ab-caption ab-muted" id="bo-cancel-rooms-why" data-room-cancel-reason>${icon('info', 'ab-i--xs')} ${esc(roomCancel.reason)}</p>`
                    : ''}
                </div>`
            }
          </div>
        </div>`;
}

/** A retail agency's booking: its agency is owned money once cancelled. */
function isRetailOwned(b) {
  return String(b.client_id || '').startsWith('retail:agency:');
}

/** What an operator is told when the retail side did not settle. */
const RETAIL_SETTLEMENT_NOTE = {
  pending: 'The retail agency has NOT been refunded yet. Use "Settle retail refund" on this booking.',
  review: 'The retail booking is under cancellation review; its refund was not settled.',
};

/** The retry control of the retail settle, on a cancelled or partly cancelled retail booking. */
function retailSettleHTML(b) {
  if (!isRetailOwned(b)) return '';
  return `
              <div class="ab-btnrow">
                <button type="button" class="ab-btn ab-btn--outline" id="bo-retail-settle-btn">
                  ${icon('rotate-ccw')}<span>Settle retail refund</span>
                </button>
              </div>`;
}

/** Shows the retail outcome of a cancel or a retry; true when it settled. */
function reportRetailSettlement(outcome) {
  if (!outcome) return true;
  if (outcome === 'settled') {
    toast('Retail agency refunded and notified', 'success');
    return true;
  }
  toast(RETAIL_SETTLEMENT_NOTE[outcome] || `Retail settlement: ${outcome}`, 'danger');
  return false;
}

function renderRawJSONSection(b) {
  return `
        <!-- Raw JSON Inspector -->
        <details class="ab-card ab-card--pad ab-disclosure">
          <summary class="ab-td-strong">
            ${icon('code')}<span>Inspect Raw Booking JSON</span>
          </summary>
          <div class="ab-mt-3">
            ${jsonView(b)}
          </div>
        </details>`;
}

/** The property's operational notes for this stay, one card per note. */
function propertyNotesHTML(notifs) {
  return `
          <div class="ab-stack-2">
            ${notifs.map((n) => `
              <div class="ab-card ab-card--pad bo-panel--sunken ab-stack-1">
                <div class="ab-pagehead-row">
                  <span class="ab-badge ab-badge--brand">${esc(humanize(n.type))}</span>
                  <span class="ab-caption ab-muted">${fmtDateTime(n.issued_at)}</span>
                </div>
                <strong>${esc(n.title || n.type)}</strong>
                <p class="ab-body-sm">${esc(n.content)}</p>
              </div>
            `).join('')}
          </div>`;
}

/** A timestamp in the zone it was stated in ("3 Dec 2026, 00:00 (UTC+01:00)"):
    a supplier policy reads in its own zone, and converting it to the viewer's
    shows a different hour than the policy text beside it. */
/** "Rooms 1, 3 cancelled by operator ali at ...": one operator action of
 *  booking.operator_actions (room indexes are 0-based on the wire). */
function operatorActionText(a) {
  const rooms = (a.room_indexes || []).map((i) => Number(i) + 1).join(', ');
  const by = `by operator ${a.operator} at ${fmtDateTime(a.created_at)}`;
  switch (a.action) {
    case 'cancel': return `Cancelled ${by}`;
    case 'cancel_rooms': return `Room${(a.room_indexes || []).length > 1 ? 's' : ''} ${rooms} cancelled ${by}`;
    case 'simulated_cancel': return `Cancellation simulated ${by}`;
    case 'settle_room': return `Room ${rooms} cancellation settled ${by}`;
    case 'retry_settlement': return `Retail refund settlement retried ${by}`;
    default: return `${humanize(String(a.action || ''))} ${by}`;
  }
}

function fmtAsStated(iso) {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::\d{2}(?:\.\d+)?)?(Z|[+-]\d{2}:\d{2})$/.exec(String(iso || ''));
  if (!m) return fmtDateTime(iso);
  const month = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][Number(m[2]) - 1];
  const zone = m[6] === 'Z' ? 'UTC' : `UTC${m[6]}`;
  return `${Number(m[3])} ${month} ${m[1]}, ${m[4]}:${m[5]} (${zone})`;
}

/** The quote's deadline cell, as HTML: the deadline the answer states (our
    stored policy's, else the supplier's), in the zone it was stated in; with
    none, "Immediate" when cancelling already costs something and "Not stated
    by supplier" when it does not. */
function quoteDeadline(quote) {
  if (quote.cancel_deadline) return esc(fmtAsStated(quote.cancel_deadline));
  return esc(Number(quote.penalty_amount) > 0 ? 'Immediate' : 'Not stated by supplier');
}

/** A cancellation penalty quote: free or charged, the amounts and the deadline. */
function penaltyQuoteHTML(quote) {
  const split = refundSplit(quote);
  return `
          <div class="ab-card ab-card--pad bo-panel--sunken">
            <div class="ab-pagehead-row">
              <span class="ab-td-strong">Cancellation Penalty Quote</span>
              <span class="ab-badge ${quote.is_free_cancellation ? 'ab-badge--success' : 'ab-badge--danger'}">
                ${quote.is_free_cancellation ? 'Free Cancellation' : 'Penalty Applies'}
              </span>
            </div>
            ${dataStrip([
              { label: 'Penalty Amount', html: `<span class="ab-danger">${fmtMoney(quote.penalty_amount, quote.currency)}</span>` },
              { label: 'Refund Amount', html: `<span class="ab-success">${fmtMoney(quote.refund_amount, quote.currency)}</span>` },
              { label: 'Deadline', html: quoteDeadline(quote) },
            ])}
            <p class="ab-caption ab-muted">${esc(quote.message || '')}</p>
            ${split ? `<p class="ab-caption" data-quote-cumulative>${icon('info', 'ab-i--xs')} Some rooms are already cancelled: these figures are the whole booking's. Cancelling now refunds ${fmtMoney(split.now, quote.currency)} for the remaining rooms; the rooms cancelled earlier refunded ${fmtMoney(split.earlier, quote.currency)}.</p>` : ''}
          </div>`;
}

/**
 * Wire the rendered drawer. Every write reopens the drawer through `reopen`
 * rather than patching the DOM in place, so what the operator sees afterwards is
 * what the server now holds.
 */
function attachDrawerEvents(container, b, m, suppliers, overlay) {
  const { caps, lines } = m;
  const reopen = () => {
    overlay.close();
    openBookingDrawer(b.itinerary_id, suppliers);
  };

  // Hook Fulfillment Lines Actions
  const addLineBtn = $('#bo-add-line-btn', container);
  if (addLineBtn) {
    addLineBtn.addEventListener('click', () => {
      openAddLineModal(b, suppliers, reopen);
    });
  }

  $$('[data-rebook-line]', container).forEach((btn) => {
    btn.addEventListener('click', () => {
      const lineID = btn.dataset.rebookLine;
      const line = lines.find((l) => String(l.id) === lineID);
      if (line) {
        openRebookModal(b, line, suppliers, reopen);
      }
    });
  });

  $$('[data-edit-line-hcn]', container).forEach((btn) => {
    btn.addEventListener('click', () => {
      const lineID = btn.dataset.editLineHcn;
      const line = lines.find((l) => String(l.id) === lineID);
      if (line) {
        openEditLineHCNModal(b, line, reopen);
      }
    });
  });

  $$('[data-cancel-line]', container).forEach((btn) => {
    btn.addEventListener('click', () => {
      const lineID = btn.dataset.cancelLine;
      const line = lines.find((l) => String(l.id) === lineID);
      const lineNum = line ? (line.line_number || line.id) : lineID;
      openConfirm({
        title: `Cancel fulfillment line #${lineNum}`,
        body: `Cancelling line #${lineNum} does not cancel the itinerary: other active `
          + `fulfillment lines on ${b.itinerary_id} remain intact. This cannot be undone.`,
        confirmLabel: `Cancel line #${lineNum}`,
        confirmIcon: 'x',
        irreversible: true,
        onConfirm: async () => {
          try {
            await api.backoffice.cancelLine(b.itinerary_id, lineID);
            toast(`Line #${lineNum} cancelled successfully`, 'success');
            reopen();
          } catch (err) {
            toast(err.message || 'Failed to cancel line', 'danger');
          }
        },
      });
    });
  });

  // Partial cancellation: settle buttons on the Rooms card, and Cancel rooms.
  attachRoomsSection(container, m.rcRows, reopen);
  // Two triggers (the Rooms card header and the Cancellation card), one gate,
  // one dialog.
  if (m.roomCancel.enabled) {
    $$('[data-cancel-rooms]', container).forEach((btn) => {
      btn.addEventListener('click', () => openRoomCancelDialog(b, reopen));
    });
  }

  // 1. Hook HCN Update
  const hcnForm = $('#bo-hcn-form', container);
  if (hcnForm) {
    hcnForm.addEventListener('submit', async (e) => {
      e.preventDefault();
      const newHCN = $('#bo-hcn-input', hcnForm).value;
      try {
        await api.backoffice.updateBookingHCN(b.itinerary_id, newHCN);
        toast(`HCN updated to "${newHCN || 'None'}"`, 'success');
        reopen();
      } catch (err) {
        toast(err.message || 'Failed to update HCN', 'danger');
      }
    });
  }

  // 2. Hook Guest Details Update
  const guestForm = $('#bo-guest-form', container);
  if (guestForm && caps.guest_editing) {
    guestForm.addEventListener('submit', async (e) => {
      e.preventDefault();
      const payload = {
        guest: {
          first_name: $('#bog-fn', guestForm).value,
          last_name: $('#bog-ln', guestForm).value,
          email: $('#bog-email', guestForm).value,
          phone: $('#bog-phone', guestForm).value,
        },
        special_instructions: $('#bog-notes', guestForm).value,
      };
      try {
        await api.updateBooking(b.itinerary_id, payload);
        toast('Guest details updated', 'success');
      } catch (err) {
        toast(err.message || 'Failed to update guest', 'danger');
      }
    });
  }

  // 3. Hook Notifications Load
  const fetchNotifsBtn = $('#bo-fetch-notifs-btn', container);
  if (fetchNotifsBtn) {
    fetchNotifsBtn.addEventListener('click', async () => {
      const host = $('#bo-notifs-list', container);
      host.innerHTML = skeletonLines(3, ['100%', '80%', '90%']);
      try {
        const res = await api.bookingNotifications(b.itinerary_id);
        const notifs = res.notifications || [];
        if (notifs.length === 0) {
          host.innerHTML = `<p class="ab-body-sm ab-muted">No operational notes posted by property for this stay.</p>`;
          return;
        }
        host.innerHTML = propertyNotesHTML(notifs);
      } catch (err) {
        host.innerHTML = errorState('Could not fetch notifications', err.message);
      }
    });
  }

  // 4. Hook Penalty Calculation
  const calcPenaltyBtn = $('#bo-calc-penalty-btn', container);
  if (calcPenaltyBtn) {
    calcPenaltyBtn.addEventListener('click', async () => {
      const mount = $('#bo-penalty-quote-mount', container);
      mount.innerHTML = skeletonLines(2, ['100%', '70%']);
      try {
        const quote = await api.cancelPenalties(b.itinerary_id);
        mount.innerHTML = penaltyQuoteHTML(quote);
      } catch (err) {
        mount.innerHTML = errorState('Failed to calculate penalty quote', err.message);
      }
    });
  }

  // 5. Hook Cancel Execution
  const cancelBtn = $('#bo-cancel-booking-btn', container);
  if (cancelBtn) {
    cancelBtn.addEventListener('click', () => {
      openConfirm({
        title: 'Cancel itinerary',
        body: wholeCancelConfirmText(b, isPartlyCancelled(b)),
        confirmLabel: `Cancel ${b.itinerary_id}`,
        confirmIcon: 'x',
        irreversible: true,
        onConfirm: async () => {
          try {
            const res = await api.cancelBooking(b.itinerary_id);
            toast(wholeCancelResultText(res, isPartlyCancelled(b)), 'success');
            if (!reportRetailSettlement(res.retail_settlement)) {
              // Reopen on the cancelled booking, where the retry control is.
              overlay.close();
              openBookingDrawer(b.itinerary_id, suppliers);
              return;
            }
            overlay.close();
            navigate('/admin/backoffice?tab=bookings');
          } catch (err) {
            // The same operator wording as the Cancel rooms dialog; an unknown
            // outcome holds the rooms, so the drawer reopens on that state.
            const e = roomCancelError(err);
            toast(`${e.title}: ${e.message}`, 'danger');
            if (e.held) reopen();
          }
        },
      });
    });
  }

  // 6. Retry the retail side of a cancelled retail booking (idempotent).
  const settleBtn = $('#bo-retail-settle-btn', container);
  if (settleBtn) {
    settleBtn.addEventListener('click', async () => {
      settleBtn.disabled = true;
      try {
        const res = await api.backoffice.settleRetailCancel(b.itinerary_id);
        reportRetailSettlement(res.retail_settlement);
      } catch (err) {
        toast(err.message || 'Retail settlement failed', 'danger');
      } finally {
        settleBtn.disabled = false;
      }
    });
  }
}

/** The bed type(s) requested on the booking's rooms (Expedia bed options),
    with the request note; '' when no room carries one. */
function drawerBedHTML(b) {
  const beds = (b.rooms || []).map((r) => String(r.bed_type || '').trim());
  if (!beds.some(Boolean)) return '';
  const text = beds.length > 1
    ? beds.map((x, i) => (x ? `Room ${i + 1}: ${x}` : '')).filter(Boolean).join(' · ')
    : beds[0];
  return `<p class="ab-body-sm" data-drawer-bed>Bed type: ${esc(text)}<span class="ab-bed-note">${esc(BED_NOTE)}</span></p>`;
}
