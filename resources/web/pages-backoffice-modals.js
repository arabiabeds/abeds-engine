/* ============================================================================
   pages-backoffice-modals.js — the back-office line modals
   ----------------------------------------------------------------------------
   The three dialogs the booking drawer opens on a booking line: rebook (switch
   supplier), add a line, and override a line's HCN. Each takes an onDone
   callback the drawer uses to reload itself. Loaded with pages-backoffice.js.
   ========================================================================== */

import { $, api, esc, icon, fmtMoney, openOverlay, toast } from './core.js';
import { fxKnown, fmtConverted } from './pages-backoffice.js';

/**
 * Returns available supplier options straight from GET /api/v1/admin/suppliers
 * (loadSuppliersMatrix's result) and nothing else. An empty list -- including
 * a failed fetch, which loadSuppliersMatrix swallows into [] -- means an empty
 * (or disabled) select, never a hardcoded fallback: a fabricated supplier
 * would be written to the ledger as a supplier_code with no supplier_id. See
 * the two callers below for how each select renders that case.
 */
function getAvailableSuppliers(suppliers) {
  const list = suppliers || [];
  return list.map((s) => ({
    id: s.id,
    name: s.name || s.code,
    code: (s.code || s.name || '').toLowerCase().replace(/[^a-z0-9_-]/g, ''),
    capabilities: s.capabilities || {},
  }));
}

/** The rebook form: the source line, the safety notice, the target supplier and the new line's cost. */
function rebookFormHTML(lineNum, line, booking, availableSuppliers, currentSupplierCode) {
  return `
    <form id="rebook-modal-form" class="ab-stack-4" novalidate>
      <div class="ab-card ab-card--pad bo-callout bo-callout--brand">
        <div class="ab-pagehead-row ab-pagehead-row--center">
          <div>
            <strong>Rebooking Source: Line #${lineNum}</strong>
            <p class="ab-caption ab-muted">Current Supplier: <span class="ab-badge ab-badge--outline">${esc(line.supplier_code || 'expedia')}</span> &middot; Cost: ${fmtMoney(line.cost, line.cost_currency || 'USD')}</p>
          </div>
          <span class="ab-badge ab-badge--brand">${esc(booking.itinerary_id)}</span>
        </div>
      </div>

      <!-- Safety Banner -->
      <div class="ab-card ab-card--pad bo-callout bo-callout--success">
        <div class="ab-inline-3 ab-inline--start">
          ${icon('shield', 'ab-i--sm')}
          <div class="ab-stack-1">
            <strong class="ab-success">Safe Create-Then-Cancel Guarantee</strong>
            <p class="ab-caption ab-muted">
              Once the new booking is successfully confirmed with the selected supplier, the existing line will be automatically cancelled. The booking is never left unfulfilled.
            </p>
          </div>
        </div>
      </div>

      <div class="ab-searchgrid">
        <div class="ab-field ab-field--full">
          <label for="rb-supplier">Target Supplier</label>
          <select class="ab-input" id="rb-supplier" name="supplier_code" required ${availableSuppliers.length === 0 ? 'disabled' : ''}>
            ${availableSuppliers.length === 0
              ? '<option value="" disabled selected>No suppliers configured</option>'
              : availableSuppliers.map((s) => {
                  const code = s.code || s.name.toLowerCase();
                  const isCurrent = code === currentSupplierCode;
                  return `<option value="${esc(code)}" ${isCurrent ? 'selected' : ''}>${esc(s.name)} (${esc(code)})</option>`;
                }).join('')}
          </select>
        </div>

        <div class="ab-field">
          <label for="rb-room-name">Room Name</label>
          <input class="ab-input" id="rb-room-name" name="room_name" value="${esc(line.room_name || booking.room_name || 'Deluxe Room')}" required>
        </div>

        <div class="ab-field">
          <label for="rb-room-id">Room ID / Code (Optional)</label>
          <input class="ab-input" id="rb-room-id" name="room_id" value="${esc(line.room_id || 'room-1')}">
        </div>

        <div class="ab-field">
          <label for="rb-rate-plan">Rate Plan ID</label>
          <input class="ab-input" id="rb-rate-plan" name="rate_plan_id" value="${esc(line.rate_plan_id || 'BAR-PUBLIC')}">
        </div>

        <div class="ab-field">
          <label for="rb-board-type">Board Type</label>
          <select class="ab-input" id="rb-board-type" name="board_type">
            <option value="RO" ${(line.board_type || 'RO') === 'RO' ? 'selected' : ''}>RO - Room Only</option>
            <option value="BB" ${line.board_type === 'BB' ? 'selected' : ''}>BB - Bed &amp; Breakfast</option>
            <option value="HB" ${line.board_type === 'HB' ? 'selected' : ''}>HB - Half Board</option>
            <option value="FB" ${line.board_type === 'FB' ? 'selected' : ''}>FB - Full Board</option>
            <option value="AI" ${line.board_type === 'AI' ? 'selected' : ''}>AI - All Inclusive</option>
          </select>
        </div>

        <div class="ab-field">
          <label for="rb-cost">New Supplier Cost</label>
          <input class="ab-input ab-mono" id="rb-cost" name="cost" type="number" step="0.01" min="0.01" value="${line.cost || ''}" required placeholder="0.00">
        </div>

        <div class="ab-field">
          <label for="rb-currency">Cost Currency</label>
          <select class="ab-input" id="rb-currency" name="cost_currency">
            <option value="USD" ${(line.cost_currency || 'USD') === 'USD' ? 'selected' : ''}>USD ($)</option>
            <option value="EUR" ${line.cost_currency === 'EUR' ? 'selected' : ''}>EUR (€)</option>
            <option value="SAR" ${line.cost_currency === 'SAR' ? 'selected' : ''}>SAR (Base)</option>
            <option value="GBP" ${line.cost_currency === 'GBP' ? 'selected' : ''}>GBP (£)</option>
            <option value="AED" ${line.cost_currency === 'AED' ? 'selected' : ''}>AED</option>
          </select>
        </div>
      </div>

      <!-- Live SAR Calculation Preview -->
      <div id="rb-sar-preview-box" class="ab-card ab-card--pad bo-sar-preview">
        <div class="ab-pagehead-row ab-pagehead-row--center">
          <span class="ab-caption">
            ${icon('calculator', 'ab-i--xs')} <strong>Live Base SAR Calculation:</strong>
          </span>
          <span class="ab-badge ab-badge--brand" id="rb-sar-preview-val">
            ${fmtConverted(line.cost || 0, line.cost_currency || 'USD', 'SAR')} (Base)
          </span>
        </div>
      </div>

      <div class="ab-field">
        <label for="rb-reason">Rebook Reason</label>
        <input class="ab-input" id="rb-reason" name="rebook_reason" list="rb-reasons-list" value="Price drop yield optimization" required placeholder="Reason for switching supplier / rebooking">
        <datalist id="rb-reasons-list">
          <option value="Price drop yield optimization">
          <option value="Supplier allotment / inventory issue">
          <option value="Customer room upgrade">
          <option value="Emergency failover">
          <option value="Manual rate renegotiation">
        </datalist>
      </div>

      <div class="bo-modal-actions">
        <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
        <button type="submit" class="ab-btn ab-btn--brand" id="rb-submit-btn">
          ${icon('rotate-ccw')}<span>Confirm &amp; Execute Rebook</span>
        </button>
      </div>
    </form>
  `;
}

/**
 * Rebook / Switch Supplier Modal
 */
export function openRebookModal(booking, line, suppliers, onDone) {
  const availableSuppliers = getAvailableSuppliers(suppliers);
  const currentSupplierCode = (line.supplier_code || booking.supplier_code || 'expedia').toLowerCase();
  const lineNum = line.line_number || line.id;

  const body = rebookFormHTML(lineNum, line, booking, availableSuppliers, currentSupplierCode);

  const overlay = openOverlay({
    title: `Rebook / Switch Supplier — Line #${lineNum}`,
    body,
    wide: true,
  });

  const form = $('#rebook-modal-form', overlay.body);
  const costInput = $('#rb-cost', form);
  const currencySelect = $('#rb-currency', form);
  const sarPreviewVal = $('#rb-sar-preview-val', form);

  const submitBtnRef = $('#rb-submit-btn', form);

  // An unsupported currency disables the submit rather than previewing a wrong
  // number: the server would refuse the write anyway, and the operator needs to
  // know which currency is the problem before typing a cost into it.
  function updateSARPreview() {
    const cost = parseFloat(costInput.value) || 0;
    const currency = currencySelect.value || 'USD';
    const known = fxKnown(currency);
    if (sarPreviewVal) {
      sarPreviewVal.textContent = known
        ? `${fmtConverted(cost, currency, 'SAR')} (Base)`
        : `No exchange rate configured for ${currency}`;
    }
    if (submitBtnRef) {
      submitBtnRef.disabled = !known;
      submitBtnRef.title = known ? '' : `Rebooking in ${currency} needs an exchange rate in own_portal.fx_rates`;
    }
  }

  costInput.addEventListener('input', updateSARPreview);
  currencySelect.addEventListener('change', updateSARPreview);
  updateSARPreview();

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const cost = parseFloat(costInput.value);
    if (!cost || cost <= 0) {
      toast('Please enter a valid positive cost', 'warning');
      return;
    }
    if (!fxKnown(currencySelect.value)) {
      toast(`No exchange rate is configured for ${currencySelect.value}`, 'danger');
      return;
    }
    const supplierCode = $('#rb-supplier', form).value.trim();
    const payload = {
      from_line_id: line.id,
      supplier_code: supplierCode,
      room_name: $('#rb-room-name', form).value.trim(),
      room_id: $('#rb-room-id', form).value.trim() || undefined,
      rate_plan_id: $('#rb-rate-plan', form).value.trim() || undefined,
      board_type: $('#rb-board-type', form).value,
      cost,
      cost_currency: currencySelect.value,
      rebook_reason: $('#rb-reason', form).value.trim(),
    };

    const submitBtn = $('#rb-submit-btn', form);
    if (submitBtn) submitBtn.disabled = true;

    try {
      await api.backoffice.rebookLine(booking.itinerary_id, payload);
      toast(`Line rebooked to ${supplierCode} successfully`, 'success');
      overlay.close();
      if (onDone) onDone();
    } catch (err) {
      if (submitBtn) submitBtn.disabled = false;
      toast(err.message || 'Rebooking failed', 'danger');
    }
  });
}

/** The add-line form: supplier, room, cost and HCN of a new fulfilment line. */
function addLineFormHTML(booking, availableSuppliers) {
  return `
    <form id="add-line-modal-form" class="ab-stack-4" novalidate>
      <div class="ab-card ab-card--pad bo-inset">
        <p class="ab-body-sm">
          Add an additional supplier fulfillment line to itinerary <span class="ab-mono ab-td-strong">${esc(booking.itinerary_id)}</span> (e.g. multi-room allocation, supplemental package).
        </p>
      </div>

      <div class="ab-searchgrid">
        <div class="ab-field ab-field--full">
          <label for="al-supplier">Fulfillment Supplier</label>
          <select class="ab-input" id="al-supplier" name="supplier_code" required ${availableSuppliers.length === 0 ? 'disabled' : ''}>
            ${availableSuppliers.length === 0
              ? '<option value="" disabled selected>No suppliers configured</option>'
              : availableSuppliers.map((s) => {
                  const code = s.code || s.name.toLowerCase();
                  return `<option value="${esc(code)}">${esc(s.name)} (${esc(code)})</option>`;
                }).join('')}
          </select>
        </div>

        <div class="ab-field">
          <label for="al-room-name">Room Name</label>
          <input class="ab-input" id="al-room-name" name="room_name" value="${esc(booking.room_name || 'Superior Room')}" required>
        </div>

        <div class="ab-field">
          <label for="al-room-id">Room ID / Code (Optional)</label>
          <input class="ab-input" id="al-room-id" name="room_id" value="${esc(booking.room_id || 'r-2')}">
        </div>

        <div class="ab-field">
          <label for="al-rate-plan">Rate Plan ID</label>
          <input class="ab-input" id="al-rate-plan" name="rate_plan_id" value="${esc(booking.rate_plan_id || 'BAR-DEFAULT')}">
        </div>

        <div class="ab-field">
          <label for="al-board-type">Board Type</label>
          <select class="ab-input" id="al-board-type" name="board_type">
            <option value="RO" selected>RO - Room Only</option>
            <option value="BB">BB - Bed &amp; Breakfast</option>
            <option value="HB">HB - Half Board</option>
            <option value="FB">FB - Full Board</option>
            <option value="AI">AI - All Inclusive</option>
          </select>
        </div>

        <div class="ab-field">
          <label for="al-room-count">Room Count</label>
          <input class="ab-input" id="al-room-count" name="room_count" type="number" min="1" max="50" value="1" required>
        </div>

        <div class="ab-field">
          <label for="al-cost">Supplier Cost</label>
          <input class="ab-input ab-mono" id="al-cost" name="cost" type="number" step="0.01" min="0.01" required placeholder="0.00">
        </div>

        <div class="ab-field">
          <label for="al-currency">Cost Currency</label>
          <select class="ab-input" id="al-currency" name="cost_currency">
            <option value="USD" selected>USD ($)</option>
            <option value="EUR">EUR (€)</option>
            <option value="SAR">SAR (Base)</option>
            <option value="GBP">GBP (£)</option>
            <option value="AED">AED</option>
          </select>
        </div>
      </div>

      <!-- Live SAR Preview -->
      <div id="al-sar-preview-box" class="ab-card ab-card--pad bo-sar-preview">
        <div class="ab-pagehead-row ab-pagehead-row--center">
          <span class="ab-caption">
            ${icon('calculator', 'ab-i--xs')} <strong>Live Base SAR Calculation:</strong>
          </span>
          <span class="ab-badge ab-badge--brand" id="al-sar-preview-val">
            — (Base)
          </span>
        </div>
      </div>

      <div class="bo-modal-actions">
        <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
        <button type="submit" class="ab-btn ab-btn--brand" id="al-submit-btn">
          ${icon('plus')}<span>Add Fulfillment Line</span>
        </button>
      </div>
    </form>
  `;
}

/**
 * Add Line Modal
 */
export function openAddLineModal(booking, suppliers, onDone) {
  const availableSuppliers = getAvailableSuppliers(suppliers);

  const body = addLineFormHTML(booking, availableSuppliers);

  const overlay = openOverlay({
    title: `Add Fulfillment Line — Itinerary ${booking.itinerary_id}`,
    body,
    wide: true,
  });

  const form = $('#add-line-modal-form', overlay.body);
  const costInput = $('#al-cost', form);
  const currencySelect = $('#al-currency', form);
  const sarPreviewVal = $('#al-sar-preview-val', form);

  const submitBtnRef = $('#al-submit-btn', form);

  // Same rule as the rebook modal: no rate, no submit.
  function updateSARPreview() {
    const cost = parseFloat(costInput.value) || 0;
    const currency = currencySelect.value || 'USD';
    const known = fxKnown(currency);
    if (sarPreviewVal) {
      sarPreviewVal.textContent = known
        ? `${fmtConverted(cost, currency, 'SAR')} (Base)`
        : `No exchange rate configured for ${currency}`;
    }
    if (submitBtnRef) {
      submitBtnRef.disabled = !known;
      submitBtnRef.title = known ? '' : `Adding a line in ${currency} needs an exchange rate in own_portal.fx_rates`;
    }
  }

  costInput.addEventListener('input', updateSARPreview);
  currencySelect.addEventListener('change', updateSARPreview);
  updateSARPreview();

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const cost = parseFloat(costInput.value);
    if (!cost || cost <= 0) {
      toast('Please enter a valid positive cost', 'warning');
      return;
    }
    if (!fxKnown(currencySelect.value)) {
      toast(`No exchange rate is configured for ${currencySelect.value}`, 'danger');
      return;
    }
    const supplierCode = $('#al-supplier', form).value.trim();
    const payload = {
      supplier_code: supplierCode,
      room_name: $('#al-room-name', form).value.trim() || 'Standard Room',
      room_id: $('#al-room-id', form).value.trim() || undefined,
      rate_plan_id: $('#al-rate-plan', form).value.trim() || undefined,
      board_type: $('#al-board-type', form).value || 'RO',
      room_count: parseInt($('#al-room-count', form).value, 10) || 1,
      cost,
      cost_currency: currencySelect.value || 'USD',
    };

    const submitBtn = $('#al-submit-btn', form);
    if (submitBtn) submitBtn.disabled = true;

    try {
      await api.backoffice.addLine(booking.itinerary_id, payload);
      toast('Fulfillment line added successfully', 'success');
      overlay.close();
      if (onDone) onDone();
    } catch (err) {
      if (submitBtn) submitBtn.disabled = false;
      toast(err.message || 'Failed to add line', 'danger');
    }
  });
}

/** The line-HCN override form. */
function editLineHCNFormHTML(line, lineNum) {
  return `
    <form id="edit-line-hcn-form" class="ab-stack-4" novalidate>
      <div class="ab-card ab-card--pad bo-inset">
        <p class="ab-body-sm">
          Update Hotel Confirmation Number (HCN) for <strong>Line #${lineNum}</strong> (<span class="ab-mono">${esc(line.supplier_code || 'supplier')}</span>).
        </p>
      </div>

      <div class="ab-field">
        <label for="elh-input">Hotel Confirmation Number (HCN)</label>
        <div class="ab-inputwrap">
          ${icon('hash')}
          <input class="ab-input ab-mono" id="elh-input" name="hcn" type="text" placeholder="e.g. JUN-CONF-98765" value="${esc(line.hcn || '')}" required>
        </div>
      </div>

      <div class="bo-modal-actions">
        <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
        <button type="submit" class="ab-btn ab-btn--brand" id="elh-submit-btn">
          ${icon('save')}<span>Save Line HCN</span>
        </button>
      </div>
    </form>
  `;
}

/**
 * Line HCN Quick-Edit Modal
 */
export function openEditLineHCNModal(booking, line, onDone) {
  const lineNum = line.line_number || line.id;
  const body = editLineHCNFormHTML(line, lineNum);

  const overlay = openOverlay({
    title: `Edit HCN — Line #${lineNum}`,
    body,
  });

  const form = $('#edit-line-hcn-form', overlay.body);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const newHCN = $('#elh-input', form).value.trim();
    const submitBtn = $('#elh-submit-btn', form);
    if (submitBtn) submitBtn.disabled = true;

    try {
      await api.backoffice.updateLineHCN(booking.itinerary_id, line.id, newHCN);
      toast(`Line #${lineNum} HCN updated to "${newHCN || 'None'}"`, 'success');
      overlay.close();
      if (onDone) onDone();
    } catch (err) {
      if (submitBtn) submitBtn.disabled = false;
      toast(err.message || 'Failed to update Line HCN', 'danger');
    }
  });
}
