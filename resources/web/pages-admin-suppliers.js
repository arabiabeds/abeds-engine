/* ============================================================================
   pages-admin-suppliers.js — the supplier registry (contract §4.10)
   ----------------------------------------------------------------------------
     /admin/suppliers        this service's own supplier list (tab "Suppliers")
     /admin/suppliers?tab=accounts  every supplier account of the Organization
     /admin/suppliers/:id    supplier detail: identity, commercial terms,
                             adapter profiles, supplier accounts and
                             capabilities
     /admin/adapters         the global adapter drivers and their schemas

   Supplier identity is operator-only (CanViewSuppliers); the server gates the
   routes, this module only renders. Lazily imported by app.js.
   ========================================================================== */

import {
  $, api, esc, icon, fmtNumber, fmtDateTime, sectionHead, skeletonLines, pageHead, emptyState,
  errorState, openConfirm, openOverlay, alertStrip, toast, humanize,
} from './core.js';
import { navigate } from './router.js';
import { run } from './pages-admin.js';

/**
 * The display label and description of every supplier capability. Its keys
 * are the back-office's CAPABILITY_DEFINITIONS (pages-backoffice.js), which
 * capability.Known pins; TestCapabilityLabelsMatchTheBackofficeList pins
 * this list against that one.
 */
const CAPABILITY_LABELS = [
  { key: 'hotel_messaging', label: 'Hotel Messaging Center', desc: 'Guest ↔ Hotel 2-way messaging and thread category routing' },
  { key: 'property_notifications', label: 'Property Operational Notifications', desc: 'Real-time check-in instructions, key codes, and parking notes' },
  { key: 'price_hold_quote', label: 'Price Hold & Quote Lock', desc: 'Pre-booking rate validation and deterministic price lock tokens' },
  { key: 'cancel_penalty_quote', label: 'Pre-Cancel Penalty Calculation', desc: 'Live cancellation penalties and refund estimation quote endpoint' },
  { key: 'webhook_telemetry', label: 'Webhook Telemetry Stream', desc: 'Inbound supplier push notifications journal and payload inspection' },
  { key: 'webhook_simulation', label: 'Webhook Push Simulator', desc: 'Interactive simulator to fire and test mock supplier events' },
  { key: 'hcn_management', label: 'Hotel Confirmation Number Ops', desc: 'Manual HCN entry, override, and sync with partner reservations' },
  { key: 'guest_editing', label: 'Post-Booking Guest Editing', desc: 'Inline modification of guest names, contacts, and special instructions' },
  { key: 'partial_cancellation', label: 'Partial Cancellation', desc: 'Cancel some rooms of a multi-room booking and keep the rest; only suppliers that support it (iOL today)' },
];

/* ==========================================================================
   /admin/suppliers
   ========================================================================== */

/** The Suppliers | Accounts tab bar (the same `ab-seg` tablist as /admin/mapping). */
function supplierTabsHTML(currentTab) {
  const tab = (key, ico, label) => `
      <button type="button" role="tab" data-tab="${key}" class="${currentTab === key ? 'is-active' : ''}" aria-selected="${currentTab === key}">
        ${icon(ico, 'ab-i--sm')}<span>${label}</span>
      </button>`;
  return `<div class="ab-seg" role="tablist" aria-label="Supplier sections" id="supplier-tabs">
      ${tab('suppliers', 'package', 'Suppliers')}
      ${tab('accounts', 'key', 'Accounts')}
    </div>`;
}

export async function pageAdminSuppliers(ctx) {
  const currentTab = ctx.query && ctx.query.tab === 'accounts' ? 'accounts' : 'suppliers';
  const head = pageHead('Suppliers', {
    lead: 'Manage supplier registries, adapter drivers, capabilities, and inventory mapping.',
    actions: `
          <a href="/admin/mapping" class="ab-btn ab-btn--outline">${icon('shuffle')}<span>Hotel mapping</span></a>
          <a href="/admin/imports" class="ab-btn ab-btn--outline">${icon('upload')}<span>Bulk import</span></a>
        `,
  });
  const wireTabs = () => $('#supplier-tabs', ctx.view).addEventListener('click', (e) => {
    const btn = e.target.closest('button[data-tab]');
    if (!btn || btn.dataset.tab === currentTab) return;
    navigate(btn.dataset.tab === 'accounts' ? '/admin/suppliers?tab=accounts' : '/admin/suppliers');
  });
  if (currentTab === 'accounts') {
    ctx.view.innerHTML = `
    <div class="ab-stack-4">
      ${head}
      ${supplierTabsHTML(currentTab)}
      <div id="sup-accounts">${skeletonLines(3)}</div>
    </div>`;
    wireTabs();
    await loadAllAccounts(ctx, $('#sup-accounts', ctx.view));
    return;
  }
  ctx.view.innerHTML = `
    <div class="ab-stack-4">
      ${head}
      ${supplierTabsHTML(currentTab)}
      <div class="ab-card ab-card--pad">
        <form class="ab-admin-search" id="sup-form">
          <div class="ab-field ab-grow">
            <label for="sup-name">Name</label>
            <input class="ab-input" id="sup-name" name="name" required maxlength="200" autocomplete="off"
                   placeholder="Supplier name">
          </div>
          <div class="ab-field ab-grow">
            <label for="sup-code">Code</label>
            <input class="ab-input" id="sup-code" name="code" maxlength="200" autocomplete="off"
                   placeholder="Optional supplier code">
          </div>
          <div class="ab-field">
            <label for="sup-priority">Priority</label>
            <input class="ab-input" id="sup-priority" name="priority" type="number" step="1"
                   placeholder="Optional">
          </div>
          <button type="submit" class="ab-btn ab-btn--brand">${icon('plus')}<span>Add supplier</span></button>
        </form>
        <p class="ab-caption ab-muted" style="margin-top:var(--space-2)">Lower values win when offers tie across suppliers.</p>
      </div>
      <div id="sup-list">${skeletonLines(3)}</div>
    </div>`;

  const listEl = $('#sup-list', ctx.view);
  wireTabs();

  async function load() {
    listEl.innerHTML = skeletonLines(3);
    try {
      const res = await api.admin.suppliers();
      if (ctx.isStale()) return;
      render(res.suppliers || []);
    } catch (err) {
      listEl.innerHTML = errorState(err, { retryLabel: 'Load suppliers again' });
      const retry = $('[data-retry]', listEl);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render(suppliers) {
    if (!suppliers.length) {
      listEl.innerHTML = emptyState({
        icon: 'package',
        title: 'No suppliers yet',
        body: 'Add one above. Code and priority are optional.',
      });
      return;
    }
    listEl.innerHTML = `
      ${sectionHead('Suppliers', `${fmtNumber(suppliers.length)} total`)}
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr>
            <th>Supplier</th><th>Code</th><th class="ab-num">Priority</th><th>Capabilities</th><th>Updated</th><th>Status</th><th></th>
          </tr></thead>
          <tbody>
            ${suppliers
              .map((s) => {
                const enabledCapabilities = Object.values(s.capabilities || {}).filter((enabled) => enabled === true).length;
                const importHref = s.code
                  ? `/admin/imports?supplier=${esc(encodeURIComponent(s.code))}`
                  : '';
                return `<tr data-supplier="${esc(s.id)}" data-name="${esc(s.name)}" data-status="${esc(s.status)}">
                  <td class="ab-td-strong" data-label="Supplier">${esc(s.name)}</td>
                  <td data-label="Code">${s.code ? esc(s.code) : '<span class="ab-muted">No code</span>'}</td>
                  <td class="ab-num" data-label="Priority">${esc(s.priority ?? '—')}</td>
                  <td data-label="Capabilities">${esc(enabledCapabilities)} of ${esc(CAPABILITY_LABELS.length)} enabled</td>
                  <td data-label="Updated">${fmtDateTime(s.updated_at)}</td>
                  <td data-label="Status"><span class="ab-status ab-status--${s.status === 'active' ? 'success' : 'neutral'}">${esc(s.status)}</span></td>
                  <td>
                    <div class="ab-btnrow" style="justify-content:flex-end">
                      <a href="/admin/suppliers/${esc(s.id)}" class="ab-btn ab-btn--sm ab-btn--outline" data-configure>${icon('pencil')}<span>Configure</span></a>
                      <details class="ab-menu">
                        <summary class="ab-btn ab-btn--sm ab-btn--ghost ab-btn--icon" aria-label="More actions">${icon('more-horizontal')}</summary>
                        <div class="ab-menu-list">
                          ${
                            importHref
                              ? `<a class="ab-menu-item" data-import href="${importHref}">${icon('upload')}<span>Import mappings</span></a>`
                              : '<span class="ab-menu-item ab-menu-item--muted">Add a code to import mappings.</span>'
                          }
                          <button type="button" class="ab-menu-item" data-toggle>
                            ${icon(s.status === 'active' ? 'eye-off' : 'eye')}<span>${s.status === 'active' ? 'Deactivate' : 'Activate'}</span>
                          </button>
                          <button type="button" class="ab-menu-item ab-menu-item--danger" data-delete>${icon('trash')}<span>Delete</span></button>
                        </div>
                      </details>
                    </div>
                  </td>
                </tr>`;
              })
              .join('')}
          </tbody>
        </table>
      </div>`;
  }

  listEl.addEventListener('click', async (e) => {
    const row = e.target.closest('[data-supplier]');
    if (!row) return;
    const id = row.dataset.supplier;
    const name = row.dataset.name || 'supplier';
    const status = row.dataset.status;

    if (e.target.closest('[data-toggle]')) {
      const next = status === 'active' ? 'inactive' : 'active';
      const ok = await run(() => api.admin.updateSupplier(id, { status: next }), `Supplier is now ${next}.`);
      if (ok) load();
      return;
    }
    if (e.target.closest('[data-delete]')) {
      openConfirm({
        title: 'Delete supplier',
        body: `Deleting “${name}” removes this supplier from the registry. This action cannot be undone. Database references to this supplier can reject deletion.`,
        confirmLabel: 'Delete supplier',
        onConfirm: async () => {
          const ok = await run(() => api.admin.deleteSupplier(id), 'Supplier deleted.');
          if (ok) load();
        },
      });
    }
  });

  $('#sup-form', ctx.view).addEventListener('submit', async (e) => {
    e.preventDefault();
    const nameInput = $('#sup-name', ctx.view);
    const codeInput = $('#sup-code', ctx.view);
    const priorityInput = $('#sup-priority', ctx.view);
    const name = nameInput.value.trim();
    const code = codeInput.value.trim();
    const priority = priorityInput.value.trim();
    if (!name) return;
    const payload = { name };
    if (code) payload.code = code;
    if (priority) payload.priority = Number(priority);
    try {
      const created = await api.admin.createSupplier(payload);
      toast(`Supplier “${name}” added.`);
      if (created && created.id) {
        navigate(`/admin/suppliers/${created.id}`);
      } else {
        nameInput.value = '';
        codeInput.value = '';
        priorityInput.value = '';
        load();
      }
    } catch (err) {
      toast((err && err.message) || 'Failed to add supplier.', 'danger');
    }
  });

  await load();
}

/* ==========================================================================
   /admin/suppliers/:id — Supplier Detail
   ========================================================================== */

const BUILTIN_READY_ADAPTERS = [
  { id: 1, code: 'expedia', name: 'Expedia', state: 'ready' },
  { id: 2, code: 'juniper', name: 'Juniper', state: 'ready' },
  { id: 3, code: 'juniper_dm', name: 'Juniper (DM API) — Own Integration', state: 'ready' },
  { id: 4, code: 'hyperguest', name: 'HyperGuest', state: 'ready' },
  { id: 5, code: 'iol', name: 'iOL X (Illusions Online)', state: 'ready' },
];

const ADAPTER_SCHEMAS = {
  expedia: {
    name: 'Expedia Rapid',
    defaultEndpoint: 'https://api.ean.com',
    secretFields: [
      {
        key: 'api_key',
        label: 'API Key',
        type: 'text',
        placeholder: 'e.g. 1a2b3c4d5e...',
        hint: 'Expedia Rapid API key provided in your partner portal.',
        required: true,
      },
      {
        key: 'shared_secret',
        label: 'Shared Secret',
        type: 'password',
        placeholder: '••••••••',
        hint: 'HMAC signature secret key.',
        required: true,
      },
    ],
    configFields: [
      {
        key: 'language',
        label: 'Default Language',
        type: 'text',
        placeholder: 'en-US',
        default: 'en-US',
        hint: 'Content and offer language code (e.g. en-US, ar-SA).',
      },
      {
        key: 'timeout_ms',
        label: 'Request Timeout (ms)',
        type: 'number',
        placeholder: '5000',
        default: 5000,
        hint: 'Maximum HTTP wait time in milliseconds.',
      },
      {
        key: 'sales_channel',
        label: 'Sales channel',
        type: 'text',
        placeholder: 'website',
        default: 'website',
        hint: 'sales_channel on every Shopping call, as Expedia assigned it to this profile (e.g. agent_tool for a B2B agent-facing profile).',
      },
      {
        key: 'sales_environment',
        label: 'Sales environment',
        type: 'text',
        placeholder: 'hotel_only',
        default: 'hotel_only',
        hint: 'sales_environment on every Shopping call: hotel_only or hotel_package.',
      },
      {
        key: 'rate_option',
        label: 'Rate option',
        type: 'text',
        placeholder: 'e.g. member',
        hint: 'rate_option on every Shopping call; comma-separate several. member fetches member-only (MOD) rates. Leave empty to send none.',
      },
      {
        key: 'billing_terms',
        label: 'Billing terms',
        type: 'text',
        placeholder: 'e.g. EAC',
        hint: 'billing_terms on every Shopping call, when Expedia assigned one to this profile.',
      },
      {
        key: 'payment_terms',
        label: 'Payment terms',
        type: 'text',
        placeholder: 'e.g. B2B_B2B_SA_PKG_MOD_DIRECT',
        hint: 'payment_terms on every Shopping call, when Expedia assigned one to this profile.',
      },
      {
        key: 'partner_point_of_sale',
        label: 'Partner point of sale',
        type: 'text',
        placeholder: 'e.g. B2B_B2B_SA_PKG_MOD_DIRECT',
        hint: 'partner_point_of_sale on every Shopping call, when Expedia assigned one to this profile.',
      },
      {
        key: 'country_code',
        label: 'Point-of-sale country',
        type: 'text',
        placeholder: 'e.g. AE (empty = US)',
        hint: 'Two-letter country sent as country_code on a search whose agency or client has no country of its own.',
      },
      {
        key: 'rate_plan_count',
        label: 'Rate plans per hotel',
        type: 'text',
        placeholder: '250 (empty = 250)',
        hint: 'rate_plan_count on every Shopping call: a whole number from 1 to 250. Empty sends 250, Expedia\'s maximum; lower it only to reduce response size.',
      },
      {
        key: 'billing_contact_given_name',
        label: 'Payor given name',
        type: 'text',
        placeholder: 'e.g. the paying company or its billing contact',
        hint: 'Name of the payor in the billing contact of every booking, always sent with the billing address below (a guest address never replaces it). Leave both name fields empty to send the lead guest\'s name; fill both or neither.',
      },
      {
        key: 'billing_contact_family_name',
        label: 'Payor family name',
        type: 'text',
        placeholder: '',
        hint: 'Second part of the payor name. Expedia requires both parts.',
      },
      {
        key: 'contact_email',
        label: 'Company e-mail',
        type: 'text',
        placeholder: 'e.g. booking@company.com',
        hint: 'E-mail sent on every booking in place of the guest\'s. Empty sends the guest\'s e-mail (or booking@arabiabeds.com when the guest gave none).',
      },
      {
        key: 'billing_address_line1',
        label: 'Billing address line',
        type: 'text',
        placeholder: 'e.g. Office 1204, Business Bay Tower',
        hint: 'Affiliate billing address for live bookings (affiliate-collect payments); Expedia bills this account on account, never the guest.',
      },
      {
        key: 'billing_address_city',
        label: 'Billing city',
        type: 'text',
        placeholder: 'e.g. Dubai',
      },
      {
        key: 'billing_address_state_province_code',
        label: 'Billing state/province',
        type: 'text',
        placeholder: 'optional',
      },
      {
        key: 'billing_address_postal_code',
        label: 'Billing postal code',
        type: 'text',
        placeholder: 'optional',
      },
      {
        key: 'billing_address_country_code',
        label: 'Billing country code',
        type: 'text',
        placeholder: 'e.g. AE',
      },
    ],
  },
  juniper: {
    name: 'Juniper',
    defaultEndpoint: '',
    endpointHint: 'DM signature: use the DM service URL (blank uses the deployment default). Direct: use the HTTPS URL ending in /JP/Operations/AvailTransactions.asmx (not WebServiceJP.asmx or a WSDL URL).',
    secretFields: [
      {
        key: 'username',
        label: 'Email / User',
        type: 'text',
        placeholder: 'e.g. agency_user@domain.com',
        hint: 'Juniper Hotel WebService user email or username.',
        required: true,
      },
      {
        key: 'password',
        label: 'Password',
        type: 'password',
        placeholder: '••••••••',
        hint: 'Juniper Hotel WebService password.',
        required: true,
      },
      {
        key: 'jp_code',
        label: 'Agency Code / JPCode',
        type: 'text',
        placeholder: 'e.g. JP12345',
        hint: 'Assigned Juniper agency / customer code.',
      },
    ],
    configFields: [
      {
        key: 'connection_mode',
        label: 'Connection mode',
        default: 'dm_signature',
        options: [
          { value: 'dm_signature', label: 'DM signature (existing connection)' },
          { value: 'direct', label: 'Direct Hotel Pull API (UAT or live)' },
        ],
        hint: 'Direct uses this profile’s login; rules and booking calls use the CheckTransactions.asmx and BookTransactions.asmx services beside the availability endpoint. No DM customer ID is required.',
      },
      {
        key: 'shared_hotel_codes',
        label: 'Hotel codes shared with our engine',
        default: 'false',
        options: [
          { value: 'false', label: 'No (UAT, or unverified) — rows go through the ordinary matcher' },
          { value: 'true', label: 'Yes (live seller on Juniper’s shared hotel database) — JPCode is a 1.0 join' },
        ],
        hint: 'Direct suppliers only. Yes makes the content sweep write source_refs.juniper = JPCode on every row, which the matcher treats as decisive evidence. Leave No unless the identity of the codes has been verified.',
      },
      {
        key: 'currency',
        label: 'Default Currency',
        type: 'text',
        placeholder: 'USD',
        default: 'USD',
        hint: 'Default booking and availability currency code (ISO 3-letter).',
      },
      {
        key: 'language',
        label: 'Default Language',
        type: 'text',
        placeholder: 'en',
        default: 'en',
        hint: 'Response language code (e.g. en, es, ar).',
      },
      {
        key: 'timeout_ms',
        label: 'Request Timeout (ms)',
        type: 'number',
        placeholder: '10000',
        default: 10000,
        hint: 'Maximum HTTP wait time in milliseconds.',
      },
    ],
  },
  hyperguest: {
    name: 'HyperGuest',
    defaultEndpoint: 'https://hg-static.hyperguest.com',
    secretFields: [
      {
        key: 'api_token',
        label: 'API Token (Bearer)',
        type: 'password',
        placeholder: '••••••••',
        hint: 'The bearer token HyperGuest issued for this account. The static content feed (hotels.json, property-static.json) and the search/booking APIs all take it.',
        required: true,
      },
      {
        key: 'card_number',
        label: 'Payment card number',
        type: 'password',
        placeholder: '•••• •••• •••• ••••',
        hint: 'The agency card HyperGuest charges the net amount to on every booking (payment type credit_card). Leave empty for a payment type that needs no card.',
      },
      {
        key: 'card_cvv',
        label: 'Card CVV',
        type: 'password',
        placeholder: '•••',
      },
      {
        key: 'card_expiry_month',
        label: 'Card expiry month',
        type: 'text',
        placeholder: 'MM',
      },
      {
        key: 'card_expiry_year',
        label: 'Card expiry year',
        type: 'text',
        placeholder: 'YYYY',
      },
      {
        key: 'card_holder',
        label: 'Card holder name',
        type: 'text',
        placeholder: 'First Last',
        hint: 'Sent to HyperGuest as {first, last}: the first word is the first name, the rest the last name.',
      },
    ],
    configFields: [
      {
        key: 'customer_nationality',
        label: 'Customer nationality',
        type: 'text',
        placeholder: 'SA',
        default: 'SA',
        hint: 'ISO 3166-1 alpha-2 sent as customerNationality on every search and pre-book; it decides which rates HyperGuest shows.',
      },
      {
        key: 'payment_type',
        label: 'Payment type',
        type: 'text',
        placeholder: 'credit_card',
        default: 'credit_card',
        hint: 'paymentDetails.type on create. credit_card (the certified type) charges the card above.',
      },
      {
        key: 'guest_title',
        label: 'Guest title fallback',
        type: 'text',
        placeholder: 'MR',
        default: 'MR',
        hint: 'HyperGuest requires a title on every guest; used when the booking sends no guest.title.',
      },
      {
        key: 'default_guest_birth_date',
        label: 'Guest birth date fallback',
        type: 'text',
        placeholder: 'YYYY-MM-DD',
        hint: 'HyperGuest requires a birth date on every guest. Used for an adult when the booking sends no guest.birth_date; leave empty to refuse such bookings instead.',
      },
      {
        key: 'search_base_url',
        label: 'Search API base URL',
        type: 'text',
        placeholder: 'https://search-api.hyperguest.io/2.0',
        hint: 'Override only for a sandbox host. The endpoint field above is the static content host, not this.',
      },
      {
        key: 'booking_base_url',
        label: 'Booking API base URL',
        type: 'text',
        placeholder: 'https://book-api.hyperguest.com/2.0',
      },
    ],
  },
  iol: {
    name: 'iOL X (Illusions Online)',
    defaultEndpoint: 'https://api.iwtxconnect.com',
    secretFields: [
      {
        key: 'code',
        label: 'Profile Code',
        type: 'text',
        placeholder: 'Profile code',
        required: true,
        hint: 'The agency profile code iOL issued; sent in the Profile block of every request.',
      },
      {
        key: 'password',
        label: 'Password',
        type: 'password',
        placeholder: '••••••••',
        required: true,
      },
    ],
    configFields: [
      {
        key: 'customer_nationality',
        label: 'Guest nationality',
        type: 'text',
        placeholder: 'SA',
        default: 'SA',
        hint: 'ISO 3166-1 alpha-2 sent as Nationality on every search, availability and book.',
      },
      {
        key: 'token_prefix',
        label: 'Token number prefix',
        type: 'text',
        placeholder: 'arabiabeds-test',
        default: 'arabiabeds-test',
        hint: 'Start of every TokenNumber. iOL asked for the company name plus alphanumerics while testing; letters, digits and hyphens.',
      },
      {
        key: 'is_test',
        label: 'Test profile',
        type: 'checkbox',
        default: false,
        hint: 'Must be ticked for test credentials. Unticked, a TEST booking is cancelled at once and the create fails. An OK on a test profile is a real booking and is cancelled at once.',
      },
      {
        key: 'adult_age',
        label: 'Adult age',
        type: 'number',
        placeholder: '30',
        hint: 'Age sent for every adult (19-99); empty uses 30.',
      },
    ],
  },
  juniper_dm: {
    name: 'Juniper (DM API) — Own Integration',
    defaultEndpoint: '',
    secretFields: [
      {
        key: 'username',
        label: 'Username (DM User)',
        type: 'text',
        placeholder: 'e.g. arabia_beds_dm_user',
        hint: 'Direct connectivity or Direct Management service username for internal inventory.',
        required: true,
      },
      {
        key: 'password',
        label: 'Password (DM Password)',
        type: 'password',
        placeholder: '••••••••',
        hint: 'Service authentication password.',
        required: true,
      },
      {
        key: 'customer_id',
        label: 'Customer ID / Market Code',
        type: 'text',
        placeholder: 'e.g. 12345',
        hint: 'Customer or market identifier for DM queries.',
      },
    ],
    configFields: [
      {
        key: 'timeout_ms',
        label: 'Request Timeout (ms)',
        type: 'number',
        placeholder: '5000',
        default: 5000,
        hint: 'Maximum HTTP wait time in milliseconds.',
      },
    ],
  },
};

function getAdapterSchema(code) {
  const norm = String(code || '').toLowerCase().trim().replace('-', '_');
  if (ADAPTER_SCHEMAS[norm]) return ADAPTER_SCHEMAS[norm];
  if (norm === 'iol' || norm.startsWith('iol_')) return ADAPTER_SCHEMAS.iol;
  if (norm.includes('hyperguest')) return ADAPTER_SCHEMAS.hyperguest;
  if (norm.includes('dm') || norm.includes('arabiabeds')) return ADAPTER_SCHEMAS.juniper_dm;
  if (norm.includes('juniper')) return ADAPTER_SCHEMAS.juniper;
  if (norm.includes('expedia')) return ADAPTER_SCHEMAS.expedia;
  return {
    name: humanize(code || 'Adapter'),
    defaultEndpoint: '',
    secretFields: [
      {
        key: 'api_key',
        label: 'API Key / Token',
        type: 'text',
        placeholder: 'Enter API key or token',
        hint: 'Authentication key for this protocol driver.',
        required: true,
      },
      {
        key: 'shared_secret',
        label: 'Secret / Password',
        type: 'password',
        placeholder: '••••••••',
        hint: 'Secret or password if required.',
      },
    ],
    configFields: [
      {
        key: 'timeout_ms',
        label: 'Request Timeout (ms)',
        type: 'number',
        placeholder: '5000',
        default: 5000,
        hint: 'Maximum HTTP wait time in milliseconds.',
      },
    ],
  };
}

/** Supplier detail §1: name, code, status and priority. */
function supplierIdentitySectionHTML(supplier) {
  return `<!-- 1. Identity Section -->
        <section class="ab-card ab-stack-4" id="supplier-identity-section">
          <div class="ab-card-head">
            <h2>Identity & Profile</h2>
            <span class="ab-status ab-status--${supplier.status === 'active' ? 'success' : 'neutral'}">${esc(supplier.status)}</span>
          </div>
          <div class="ab-card-body">
            <form id="supplier-identity-form" class="ab-stack-4">
              <div class="ab-searchgrid">
                <div class="ab-field">
                  <label for="sup-name">Supplier Name</label>
                  <input class="ab-input" id="sup-name" name="name" value="${esc(supplier.name || '')}" required maxlength="200" autocomplete="off">
                </div>
                <div class="ab-field">
                  <label for="sup-code">Supplier Code</label>
                  <input class="ab-input" id="sup-code" name="code" value="${esc(supplier.code || '')}" maxlength="200" autocomplete="off" placeholder="Optional supplier code">
                </div>
                <div class="ab-field">
                  <label for="sup-status">Status</label>
                  <select class="ab-select" id="sup-status" name="status">
                    <option value="active"${supplier.status === 'active' ? ' selected' : ''}>Active</option>
                    <option value="inactive"${supplier.status === 'inactive' ? ' selected' : ''}>Inactive</option>
                  </select>
                </div>
                <div class="ab-field">
                  <label for="sup-priority">Priority</label>
                  <input class="ab-input" id="sup-priority" name="priority" type="number" step="1" value="${esc(supplier.priority ?? 0)}" required>
                  <p class="ab-caption ab-muted">Lower values win when offers tie across suppliers.</p>
                </div>
              </div>
              <div class="ab-btnrow">
                <button type="submit" class="ab-btn ab-btn--brand">${icon('check')}<span>Save Profile</span></button>
              </div>
            </form>
          </div>
        </section>`;
}

/** Supplier detail §2: the commercial terms form. */
function supplierTermsSectionHTML(supplier, terms) {
  return `<!-- 2. Commercial Terms Section -->
        <section class="ab-card ab-stack-4" id="supplier-commercial-terms-section">
          <div class="ab-card-head">
            <h2>Commercial terms</h2>
            <span class="ab-caption ab-muted">Payment methods, billing cycles, credit limit, and settlement notes.</span>
          </div>
          <div class="ab-card-body">
            <form id="supplier-commercial-terms-form" class="ab-stack-4">
              <div class="ab-searchgrid">
                <div class="ab-field">
                  <label for="term-payment-type">Payment Type</label>
                  <select class="ab-select" id="term-payment-type" name="payment_type" required>
                    <option value="bank_transfer"${terms.payment_type === 'bank_transfer' ? ' selected' : ''}>Bank Transfer</option>
                    <option value="credit_card"${terms.payment_type === 'credit_card' ? ' selected' : ''}>Credit Card</option>
                    <option value="virtual_card"${terms.payment_type === 'virtual_card' ? ' selected' : ''}>Virtual Card</option>
                    <option value="direct_debit"${terms.payment_type === 'direct_debit' ? ' selected' : ''}>Direct Debit</option>
                    <option value="prepaid"${terms.payment_type === 'prepaid' ? ' selected' : ''}>Prepaid</option>
                    <option value="postpaid"${terms.payment_type === 'postpaid' ? ' selected' : ''}>Postpaid</option>
                  </select>
                </div>
                <div class="ab-field">
                  <label for="term-payment-period">Payment Period</label>
                  <select class="ab-select" id="term-payment-period" name="payment_period" required>
                    <option value="daily"${terms.payment_period === 'daily' ? ' selected' : ''}>Daily</option>
                    <option value="weekly"${terms.payment_period === 'weekly' ? ' selected' : ''}>Weekly</option>
                    <option value="biweekly"${terms.payment_period === 'biweekly' ? ' selected' : ''}>Biweekly</option>
                    <option value="monthly"${terms.payment_period === 'monthly' ? ' selected' : ''}>Monthly</option>
                    <option value="custom"${terms.payment_period === 'custom' ? ' selected' : ''}>Custom</option>
                  </select>
                </div>
                <div class="ab-field">
                  <label for="term-invoice-period">Invoice Period</label>
                  <select class="ab-select" id="term-invoice-period" name="invoice_period" required>
                    <option value="daily"${terms.invoice_period === 'daily' ? ' selected' : ''}>Daily</option>
                    <option value="weekly"${terms.invoice_period === 'weekly' ? ' selected' : ''}>Weekly</option>
                    <option value="biweekly"${terms.invoice_period === 'biweekly' ? ' selected' : ''}>Biweekly</option>
                    <option value="monthly"${terms.invoice_period === 'monthly' ? ' selected' : ''}>Monthly</option>
                    <option value="custom"${terms.invoice_period === 'custom' ? ' selected' : ''}>Custom</option>
                  </select>
                </div>
                <div class="ab-field">
                  <label for="term-currency">Currency</label>
                  <input class="ab-input" id="term-currency" name="currency" maxlength="3" pattern="[A-Z]{3}" value="${esc(terms.currency || 'USD')}" placeholder="USD" required>
                </div>
                <div class="ab-field">
                  <label for="term-credit-limit">Credit Limit</label>
                  <input class="ab-input" id="term-credit-limit" name="credit_limit" type="number" min="0" step="any" value="${terms.credit_limit != null ? esc(terms.credit_limit) : ''}" placeholder="Unlimited">
                  <p class="ab-caption ab-muted">Blank means unlimited. Display only -- never blocks a booking. Used: ${esc((supplier.credit_used_usd ?? 0).toFixed(2))} USD${supplier.credit_available_usd != null ? ` &middot; Available: ${esc(supplier.credit_available_usd.toFixed(2))} USD` : (terms.credit_limit != null ? ' &middot; Available: unknown (no exchange rate)' : '')}</p>
                </div>
              </div>
              <div class="ab-field">
                <label for="term-custom-explanation">Custom Period Explanation</label>
                <textarea class="ab-textarea" id="term-custom-explanation" name="custom_period_explanation" rows="2" placeholder="Required when Payment or Invoice period is set to Custom">${esc(terms.custom_period_explanation || '')}</textarea>
              </div>
              <div class="ab-field">
                <label for="term-internal-note">Internal Settlement Note</label>
                <textarea class="ab-textarea" id="term-internal-note" name="internal_note" rows="2" placeholder="Internal commercial and settlement notes">${esc(terms.internal_note || '')}</textarea>
              </div>
              <div class="ab-btnrow">
                <button type="submit" class="ab-btn ab-btn--brand">${icon('check')}<span>Save Commercial Terms</span></button>
              </div>
            </form>
          </div>
        </section>`;
}

/** Supplier detail §3: the attached adapter profiles and the attach-new form. */
function supplierProfilesSectionHTML(profiles, readyAdapters, unattachedAdapters, defaultSelectedAdapter) {
  return `<!-- 3. Adapter Profiles Section -->
        <section class="ab-card ab-stack-4" id="supplier-profiles-section">
          <div class="ab-card-head">
            <h2>Integration profiles</h2>
            <span class="ab-caption ab-muted">Endpoint configurations and encrypted credentials for ready protocol drivers.</span>
          </div>
          <div class="ab-card-body ab-stack-6">
            ${profiles.length ? `<div class="ab-stack-4">
              ${profiles.map((p) => {
                const adapter = readyAdapters.find(a => String(a.id) === String(p.adapter_id)) || { name: p.adapter_code, code: p.adapter_code };
                const schema = getAdapterSchema(adapter.code || p.adapter_code);
                return `
                  <div class="ab-card ab-card--pad ab-stack-4" style="background:var(--surface-tint)" id="profile-card-${esc(p.adapter_id)}">
                    <div style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:var(--space-2)">
                      <div class="ab-inline">
                        <strong class="ab-td-strong">${esc(adapter.name || schema.name || p.adapter_code)}</strong>
                        <span class="ab-badge ab-badge--outline">${esc(p.adapter_code)}</span>
                        ${p.configured ? `<span class="ab-badge ab-badge--success">${icon('shield')}<span>Encrypted Secret Configured</span></span>` : '<span class="ab-badge ab-badge--warning">No Secret Set</span>'}
                      </div>
                      <div class="ab-inline">
                        <label class="ab-inline" style="font-size:var(--fs-sm); cursor:pointer">
                          <input type="checkbox" id="profile-enabled-${esc(p.adapter_id)}" ${p.enabled ? 'checked' : ''} style="width:16px; height:16px">
                          <span>Active</span>
                        </label>
                      </div>
                    </div>

                    <div class="ab-searchgrid">
                      <div class="ab-field" style="grid-column: span 2">
                        <label for="profile-endpoint-${esc(p.adapter_id)}">Endpoint URL</label>
                        <input class="ab-input" id="profile-endpoint-${esc(p.adapter_id)}" value="${esc(p.endpoint || schema.defaultEndpoint || '')}" placeholder="${esc(schema.defaultEndpoint || 'https://api.supplier.com')}">
                        ${schema.endpointHint ? `<p class="ab-caption ab-muted">${esc(schema.endpointHint)}</p>` : ''}
                      </div>
                    </div>

                    <div class="ab-stack-2" style="border-top:1px solid var(--border-subtle); padding-top:var(--space-3)">
                      <div class="ab-inline" style="justify-content:space-between; flex-wrap:wrap; gap:var(--space-2)">
                        <strong style="font-size:var(--fs-sm)">Authentication &amp; Credentials</strong>
                        ${p.configured ? `<span class="ab-caption" style="color:var(--success-700)">${icon('check-circle', 'ab-i--xs')} Stored securely with AES-GCM encryption</span>` : ''}
                      </div>
                      <div class="ab-searchgrid">
                        ${schema.secretFields.map(sf => `
                          <div class="ab-field">
                            <label for="profile-sec-${esc(p.adapter_id)}-${esc(sf.key)}">${esc(sf.label)}${sf.required ? ' *' : ''}</label>
                            <input class="ab-input" id="profile-sec-${esc(p.adapter_id)}-${esc(sf.key)}" data-sec-key="${esc(sf.key)}" type="${sf.type}" autocomplete="new-password" placeholder="${p.configured ? 'Configured (leave blank to keep)' : esc(sf.placeholder)}">
                            ${sf.hint ? `<p class="ab-caption ab-muted">${esc(sf.hint)}</p>` : ''}
                          </div>
                        `).join('')}
                      </div>
                      ${p.configured ? `
                        <label class="ab-inline" style="font-size:var(--fs-xs); cursor:pointer; color:var(--danger-700); margin-top:var(--space-1)">
                          <input type="checkbox" id="profile-remove-secret-${esc(p.adapter_id)}">
                          <span>Remove stored credentials for this adapter</span>
                        </label>` : ''}
                    </div>

                    <div class="ab-stack-2" style="border-top:1px solid var(--border-subtle); padding-top:var(--space-3)">
                      <strong style="font-size:var(--fs-sm)">Driver Configuration Settings</strong>
                      <div class="ab-searchgrid">
                        ${schema.configFields.map(cf => {
                          const val = p.configuration && p.configuration[cf.key] !== undefined ? p.configuration[cf.key] : (cf.default ?? '');
                          return `
                            <div class="ab-field">
                              <label for="profile-cfg-${esc(p.adapter_id)}-${esc(cf.key)}">${esc(cf.label)}</label>
                              ${profileConfigControl(cf, `profile-cfg-${p.adapter_id}-${cf.key}`, 'data-cfg-key', val)}
                              ${cf.hint ? `<p class="ab-caption ab-muted">${esc(cf.hint)}</p>` : ''}
                            </div>
                          `;
                        }).join('')}
                      </div>
                    </div>

                    <div class="ab-btnrow" style="justify-content:flex-end">
                      <button type="button" class="ab-btn ab-btn--brand ab-btn--sm" id="btn-save-profile-${esc(p.adapter_id)}" data-save-profile="${esc(p.adapter_id)}" data-adapter-code="${esc(p.adapter_code)}">${icon('check')}<span>Save Profile</span></button>
                    </div>
                  </div>
                `;
              }).join('')}
            </div>` : '<p class="ab-body-sm ab-muted">No adapter profiles attached yet. Attach a ready driver below.</p>'}

            <!-- Attach New Profile -->
            ${unattachedAdapters.length ? `
              <div class="ab-card ab-card--pad ab-stack-4">
                <h3 style="font-size:var(--fs-sm)">Attach an adapter profile</h3>
                <p class="ab-caption ab-muted">Attach an additional ready adapter to this supplier. Only ready protocol drivers can be configured.</p>
                <div class="ab-field">
                  <label for="new-profile-adapter">Ready Adapter</label>
                  <select class="ab-select" id="new-profile-adapter">
                    ${unattachedAdapters.map((a) => `<option value="${esc(a.id)}" data-code="${esc(a.code)}"${defaultSelectedAdapter && String(defaultSelectedAdapter.id) === String(a.id) ? ' selected' : ''}>${esc(a.name)} (${esc(a.code)})</option>`).join('')}
                  </select>
                </div>
                <div id="new-profile-dynamic-fields" class="ab-stack-4"></div>
                <div class="ab-btnrow" style="justify-content:space-between; align-items:center">
                  <label class="ab-inline" style="font-size:var(--fs-sm); cursor:pointer">
                    <input type="checkbox" id="new-profile-enabled" checked style="width:16px; height:16px">
                    <span>Enable profile for runtime queries</span>
                  </label>
                  <button type="button" class="ab-btn ab-btn--brand" id="btn-add-profile">${icon('plus')}<span>Attach Adapter</span></button>
                </div>
              </div>
            ` : readyAdapters.length ? `
              <div class="ab-card ab-card--pad">
                <p class="ab-caption ab-muted" style="margin:0">${icon('check-circle', 'ab-i--xs')} All available protocol adapters are configured for this supplier.</p>
              </div>
            ` : `
              <div class="ab-card ab-card--pad">
                <p class="ab-caption ab-muted" style="margin:0">No ready adapter drivers found on this platform.</p>
              </div>
            `}
          </div>
        </section>`;
}

/** Supplier detail §4: one toggle per CAPABILITY_LABELS entry. */
function supplierCapabilitiesSectionHTML(caps) {
  return `<!-- 4. Capabilities Section -->
        <section class="ab-card ab-stack-4" id="supplier-capabilities-section">
          <div class="ab-card-head">
            <h2>Capabilities</h2>
            <span class="ab-caption ab-muted">Toggle extended features. Disabled features are hidden and skipped by runtime.</span>
          </div>
          <div class="ab-card-body">
            <form id="supplier-capabilities-form" class="ab-stack-4">
              <div class="ab-stack" style="gap:var(--space-3)">
                ${CAPABILITY_LABELS.map((capability) => {
                  const active = caps[capability.key] === true;
                  return `
                    <label class="ab-card ab-card--pad" style="display:flex; align-items:flex-start; gap:var(--space-3); cursor:pointer; background:${active ? 'var(--surface-tint)' : 'var(--surface-card)'}">
                      <input type="checkbox" name="${esc(capability.key)}" ${active ? 'checked' : ''} style="margin-top:3px; width:18px; height:18px; accent-color:var(--indigo-600)">
                      <div class="ab-stack" style="gap:2px">
                        <span class="ab-td-strong">${esc(capability.label)}</span>
                        <span class="ab-caption ab-muted">${esc(capability.desc)}</span>
                      </div>
                    </label>
                  `;
                }).join('')}
              </div>
              <div class="ab-btnrow">
                <button type="submit" class="ab-btn ab-btn--brand">${icon('check')}<span>Save Capabilities</span></button>
              </div>
            </form>
          </div>
        </section>`;
}

/** Supplier detail §5: delete the supplier. */
function supplierDangerZoneSectionHTML() {
  return `<!-- 5. Danger Zone Section -->
        <section class="ab-card ab-stack-4" id="supplier-danger-zone-section" style="border-color:var(--danger-500)">
          <div class="ab-card-head" style="background:var(--danger-100)">
            <h2 style="color:var(--danger-700)">Danger zone</h2>
          </div>
          <div class="ab-card-body ab-stack-4">
            <p class="ab-body-sm ab-muted">Deleting this supplier removes its commercial terms and adapter profiles. Database references to this supplier can reject deletion.</p>
            <div>
              <button type="button" class="ab-btn ab-btn--danger" id="btn-delete-supplier">${icon('trash')}<span>Delete supplier</span></button>
            </div>
          </div>
        </section>`;
}

/* --------------------------------------------------------------------------
   Supplier accounts (contract §4.10 "Supplier accounts", migration 0093)
   -------------------------------------------------------------------------- */

/**
 * The profile that takes accounts: the server says so on each profile
 * (`takes_accounts`), so the card is shown, and the list read, only for a
 * supplier with such a profile; any other supplier (or an answer without the
 * field) makes no extra call.
 */
const accountProfileOf = (profiles) => profiles.find((p) => p.takes_accounts === true);

/** The section shell; its body is filled by renderAccounts once the list is read. */
function supplierAccountsSectionHTML() {
  return `<!-- 3c. Supplier Accounts Section -->
        <section class="ab-card ab-stack-4" id="supplier-accounts-section">
          <div class="ab-card-head">
            <h2>Supplier accounts</h2>
            <span class="ab-caption ab-muted">Extra logins under this supplier's profile. Which client or agency uses one is chosen on its Supplier access dialog.</span>
          </div>
          <div class="ab-card-body ab-stack-4" id="supplier-accounts-body">${skeletonLines(2)}</div>
        </section>`;
}

function accountRuntimeHTML(rt) {
  if (!rt) return '<span class="ab-status ab-status--neutral" title="Its profile is disabled or the supplier is inactive">Not running</span>';
  if (rt.built) return '<span class="ab-status ab-status--success">Built</span>';
  return `<span class="ab-status ab-status--danger">Not built</span>
    <p class="ab-caption" style="color:var(--danger-700)">Reason: ${esc(rt.error || 'not given')}.</p>`;
}

function accountSubjectHTML(a) {
  if (a.client) return `<a href="/admin/clients">${esc(a.client.name || `Client ${a.client.id}`)}</a> <span class="ab-caption ab-muted">client</span>`;
  if (a.retail_agency) return `<a href="/admin/retail">${esc(a.retail_agency.name || `Agency ${a.retail_agency.id}`)}</a> <span class="ab-caption ab-muted">retail agency</span>`;
  return '<span class="ab-muted">Not assigned</span>';
}

/** The subjects a supplier serves with no account: they still book on its main login. */
function unboundListHTML(unbound) {
  if (!unbound.length) return '<p class="ab-caption ab-muted">None: every client and agency this supplier serves has an account.</p>';
  return `<p class="ab-caption ab-muted">Served by this supplier with no account chosen. Their supplier access cannot be saved again until one is.</p>
        <ul class="ab-stack-1" style="margin:0; padding-left:var(--space-5)">${unbound.map((u) => `<li data-unbound="${esc(u.kind)}:${esc(u.id)}">
          <a href="${u.kind === 'client' ? '/admin/clients' : '/admin/retail'}">${esc(u.name || `${u.kind} ${u.id}`)}</a>
          <span class="ab-caption ab-muted">${u.kind === 'client' ? 'client' : 'retail agency'}${u.status && u.status !== 'active' ? ` · ${esc(u.status)}` : ''}</span>
        </li>`).join('')}</ul>`;
}

/** The credential inputs of an account form: the adapter schema's own secret fields. */
const accountSecretFields = (adapterCode) => getAdapterSchema(adapterCode).secretFields
  .map((sf) => ({ key: sf.key, label: sf.label, type: sf.type }));

/**
 * /admin/suppliers?tab=accounts: every account of the Organization in one
 * table, Edit through the supplier card's own dialog, then per supplier the
 * subjects still on its main login. Accounts are created on a supplier's card
 * (a create here would need a supplier and profile picker).
 */
async function loadAllAccounts(ctx, el) {
  el.innerHTML = skeletonLines(3);
  let res;
  try {
    res = await api.admin.supplierAccounts.listAll();
  } catch (err) {
    if (ctx.isStale()) return;
    el.innerHTML = errorState(err, { retryLabel: 'Load accounts again' });
    $('[data-retry]', el)?.addEventListener('click', () => loadAllAccounts(ctx, el));
    return;
  }
  if (ctx.isStale()) return;
  const accounts = res.accounts || [];
  const groups = res.unbound_subjects || [];
  if (!accounts.length) {
    el.innerHTML = emptyState({
      icon: 'key',
      title: 'No supplier accounts yet',
      body: 'Accounts are created on a supplier’s card, under Suppliers.',
    });
    return;
  }
  el.innerHTML = `<div class="ab-stack-6">
    <div>
      ${sectionHead('Supplier accounts', `${fmtNumber(accounts.length)} total`)}
      <div class="ab-tablewrap">
        <table class="ab-table" id="all-accounts-table">
          <thead><tr><th>Supplier</th><th>Code</th><th>Name</th><th>Assigned to</th><th>Enabled</th><th>State</th><th></th></tr></thead>
          <tbody>${accounts.map((a) => `<tr data-account="${esc(a.id)}">
            <td data-label="Supplier"><a href="/admin/suppliers/${esc(a.supplier_id)}">${esc(a.supplier_name || a.supplier_code)}</a></td>
            <td data-label="Code"><span class="ab-mono">${esc(a.code)}</span></td>
            <td class="ab-td-strong" data-label="Name">${esc(a.name)}</td>
            <td data-label="Assigned to">${accountSubjectHTML(a)}</td>
            <td data-label="Enabled"><span class="ab-status ab-status--${a.enabled ? 'success' : 'neutral'}">${a.enabled ? 'enabled' : 'disabled'}</span></td>
            <td data-label="State">${accountRuntimeHTML(a.runtime)}</td>
            <td><div class="ab-btnrow" style="justify-content:flex-end">
              <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-edit-account="${esc(a.id)}">${icon('pencil')}<span>Edit</span></button>
            </div></td>
          </tr>`).join('')}</tbody>
        </table>
      </div>
    </div>
    ${groups.length ? `<section class="ab-stack-4" id="all-accounts-unbound">
      ${sectionHead('Still on the main login', 'Per supplier')}
      ${groups.map((g) => `<div class="ab-card ab-card--pad ab-stack-2" data-unbound-supplier="${esc(g.supplier_id)}">
        <strong style="font-size:var(--fs-sm)">${esc(g.supplier_name || g.supplier_code)}</strong>
        ${unboundListHTML(g.subjects || [])}
      </div>`).join('')}
    </section>` : ''}
  </div>`;
  el.querySelectorAll('[data-edit-account]').forEach((btn) => btn.addEventListener('click', () => {
    const a = accounts.find((x) => String(x.id) === btn.dataset.editAccount);
    if (!a) return;
    openAccountDialog({
      supplierId: a.supplier_id,
      profile: { adapter_id: a.adapter_id },
      account: a,
      secretFields: accountSecretFields(a.adapter_code),
      onSaved: () => loadAllAccounts(ctx, el),
    });
  }));
}

/** The account table and the subjects still on the main login. */
function supplierAccountsBodyHTML(res) {
  const accounts = (res && res.accounts) || [];
  const unbound = (res && res.unbound_subjects) || [];
  const table = accounts.length ? `<div class="ab-tablewrap">
      <table class="ab-table" id="supplier-accounts-table">
        <thead><tr>
          <th>Account</th><th>Used by</th><th>Credentials</th><th>Status</th><th>Runtime</th><th>Last change</th><th></th>
        </tr></thead>
        <tbody>${accounts.map((a) => `<tr data-account="${esc(a.id)}">
          <td class="ab-td-strong" data-label="Account">${esc(a.name)}<br><span class="ab-caption ab-muted ab-mono">${esc(a.code)}</span></td>
          <td data-label="Used by">${accountSubjectHTML(a)}</td>
          <td data-label="Credentials"><span class="ab-mono ab-caption">${esc((a.secret_keys || []).join(', ') || 'none')}</span></td>
          <td data-label="Status"><span class="ab-status ab-status--${a.enabled ? 'success' : 'neutral'}">${a.enabled ? 'enabled' : 'disabled'}</span></td>
          <td data-label="Runtime">${accountRuntimeHTML(a.runtime)}</td>
          <td data-label="Last change" class="ab-caption">${esc(fmtDateTime(a.updated_at))}${a.updated_by ? `<br><span class="ab-muted">${esc(a.updated_by)}</span>` : ''}</td>
          <td><div class="ab-btnrow" style="justify-content:flex-end">
            <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-edit-account="${esc(a.id)}">${icon('pencil')}<span>Edit</span></button>
          </div></td>
        </tr>`).join('')}</tbody>
      </table>
    </div>` : '<p class="ab-body-sm ab-muted">No accounts yet. Every client and agency books on the main login.</p>';
  const rest = accounts.length ? `<div class="ab-stack-2" id="supplier-accounts-unbound">
      <strong style="font-size:var(--fs-sm)">Still on the main login</strong>
      ${unboundListHTML(unbound)}
    </div>` : '';
  return `${table}
    <div class="ab-btnrow"><button type="button" class="ab-btn ab-btn--outline" id="btn-add-account">${icon('plus')}<span>Add account</span></button></div>
    ${rest}`;
}

/**
 * The create / edit dialog. Credentials are write-only: never prefilled, and
 * on edit an all-empty set keeps the stored one. secretFields are the
 * profile schema's own credential fields.
 */
function openAccountDialog({ supplierId, profile, account, secretFields, onSaved }) {
  const editing = !!account;
  const stored = editing ? (account.secret_keys || []) : [];
  const overlay = openOverlay({
    title: editing ? `Edit account ${account.code}` : 'New supplier account',
    wide: true,
    body: `<form class="ab-stack-4" id="acc-form" novalidate>
      <div class="ab-searchgrid">
        <div class="ab-field">
          <label for="acc-code">Code${editing ? '' : ' *'}</label>
          ${editing
            ? `<input class="ab-input ab-mono" id="acc-code" value="${esc(account.code)}" readonly>
               <p class="ab-caption ab-muted">The code never changes.</p>`
            : `<input class="ab-input ab-mono" id="acc-code" maxlength="64" autocomplete="off" placeholder="e.g. deluxetur" data-autofocus>
               <p class="ab-caption ab-muted">1-64 characters: a-z, 0-9, _ or -.</p>`}
        </div>
        <div class="ab-field">
          <label for="acc-name">Name *</label>
          <input class="ab-input" id="acc-name" maxlength="200" autocomplete="off" value="${editing ? esc(account.name) : ''}" placeholder="e.g. Deluxetur login"${editing ? ' data-autofocus' : ''}>
        </div>
      </div>
      <label class="ab-check"><input type="checkbox" id="acc-enabled" ${!editing || account.enabled ? 'checked' : ''}>
        <span class="ab-check-label"><span><b>Enabled</b><br><span class="ab-caption ab-muted">A disabled account stays assigned, but bookings through it fail. Accounts are disabled, never deleted.</span></span></span></label>
      <div class="ab-stack-2" style="border-top:1px solid var(--border-subtle); padding-top:var(--space-3)">
        <strong style="font-size:var(--fs-sm)">Credentials</strong>
        <p class="ab-caption ab-muted">Enter only the fields that differ from the supplier's main credentials (usually the login and the password); the rest come from the main profile.</p>
        ${editing ? `<p class="ab-caption ab-muted">Stored: <span class="ab-mono">${esc(stored.join(', ') || 'none')}</span>. Leave every field empty to keep them; entering any field replaces the stored set, so enter every field that differs again.</p>` : ''}
        <div class="ab-searchgrid">
          ${secretFields.map((sf) => `<div class="ab-field">
            <label for="acc-sec-${esc(sf.key)}">${esc(sf.label)}</label>
            <input class="ab-input" id="acc-sec-${esc(sf.key)}" data-acc-sec="${esc(sf.key)}" type="${sf.type === 'password' ? 'password' : 'text'}" autocomplete="new-password" placeholder="${editing ? 'Leave blank to keep' : 'Same as the main profile'}">
          </div>`).join('')}
        </div>
      </div>
      <div id="acc-error"></div>
    </form>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--brand" id="acc-save">${icon(editing ? 'check' : 'plus')}<span>${editing ? 'Save account' : 'Add account'}</span></button>`,
  });
  const surface = overlay.surface;
  const errBox = $('#acc-error', surface);
  const saveBtn = $('#acc-save', surface);

  function showError(message, field) {
    errBox.innerHTML = alertStrip(message, 'danger');
    surface.querySelectorAll('.is-invalid').forEach((el) => el.classList.remove('is-invalid'));
    const targets = field === 'secret' ? [...surface.querySelectorAll('[data-acc-sec]')]
      : field === 'account' ? [$('#acc-code', surface), $('#acc-name', surface)].filter((el) => el && !el.readOnly)
        : field ? [$(`#acc-${field}`, surface)].filter(Boolean) : [];
    targets.forEach((el) => el.classList.add('is-invalid'));
  }

  saveBtn.addEventListener('click', async () => {
    const code = $('#acc-code', surface).value.trim();
    const name = $('#acc-name', surface).value.trim();
    const enabled = $('#acc-enabled', surface).checked;
    const secret = {};
    surface.querySelectorAll('[data-acc-sec]').forEach((input) => {
      const v = input.value.trim();
      if (v) secret[input.dataset.accSec] = v;
    });
    const hasSecret = Object.keys(secret).length > 0;
    if (!editing && !/^[a-z0-9_-]{1,64}$/.test(code)) return showError('Enter a code of 1-64 characters: a-z, 0-9, _ or -.', 'code');
    if (!name) return showError('Enter a name.', 'name');
    if (!editing && !hasSecret) return showError('Enter at least the credentials that differ from the main profile.', 'secret');
    const payload = editing ? { name, enabled } : { code, name, enabled, adapter_id: profile.adapter_id };
    if (hasSecret) payload.secret = secret;
    saveBtn.disabled = true;
    try {
      if (editing) await api.admin.supplierAccounts.update(supplierId, account.id, payload);
      else await api.admin.supplierAccounts.create(supplierId, payload);
      toast(editing ? 'Account saved.' : `Account “${code}” added.`);
      overlay.close();
      onSaved();
    } catch (err) {
      showError((err && err.message) || 'The request failed.', err && err.field);
      saveBtn.disabled = false;
    }
  });
}

function profileConfigControl(field, id, dataAttribute, value) {
  const attrs = `id="${esc(id)}" ${dataAttribute}="${esc(field.key)}"`;
  if (field.options) {
    // A stored value may be JSON true/false (written through the API) or the
    // string the form itself saves ("true"); option values are strings. A
    // strict match would select nothing for a boolean, the browser would show
    // the first option, and the next save would silently write it back.
    // An unknown stored value keeps its own option rather than collapsing
    // onto the first one for the same reason.
    const current = String(value ?? '');
    const known = field.options.some(option => String(option.value) === current);
    const options = known || current === ''
      ? field.options
      : [...field.options, { value: current, label: `${current} (stored value)` }];
    return `<select class="ab-select" ${attrs}>${options.map(option =>
      `<option value="${esc(option.value)}"${String(option.value) === current ? ' selected' : ''}>${esc(option.label)}</option>`
    ).join('')}</select>`;
  }
  if (field.type === 'checkbox') {
    return `<input ${attrs} type="checkbox"${(value === true || value === 'true') ? ' checked' : ''}>`;
  }
  return `<input class="ab-input" ${attrs} type="${esc(field.type)}" value="${esc(value)}" placeholder="${esc(field.placeholder || '')}">`;
}

/** The attach-profile form's endpoint, credential and driver fields for one adapter schema. */
function newProfileFieldsHTML(schema) {
  return `
        <div class="ab-searchgrid">
          <div class="ab-field" style="grid-column: span 2">
            <label for="new-profile-endpoint">Endpoint URL</label>
            <input class="ab-input" id="new-profile-endpoint" value="${esc(schema.defaultEndpoint || '')}" placeholder="${esc(schema.defaultEndpoint || 'https://api.supplier.com')}">
            ${schema.endpointHint ? `<p class="ab-caption ab-muted">${esc(schema.endpointHint)}</p>` : ''}
          </div>
        </div>

        <div class="ab-stack-2" style="border-top:1px solid var(--border-subtle); padding-top:var(--space-3)">
          <strong style="font-size:var(--fs-sm)">Authentication &amp; Credentials</strong>
          <div class="ab-searchgrid">
            ${schema.secretFields.map(sf => `
              <div class="ab-field">
                <label for="new-profile-sec-${esc(sf.key)}">${esc(sf.label)}${sf.required ? ' *' : ''}</label>
                <input class="ab-input" id="new-profile-sec-${esc(sf.key)}" data-new-sec-key="${esc(sf.key)}" type="${sf.type}" autocomplete="new-password" placeholder="${esc(sf.placeholder)}">
                ${sf.hint ? `<p class="ab-caption ab-muted">${esc(sf.hint)}</p>` : ''}
              </div>
            `).join('')}
          </div>
        </div>

        <div class="ab-stack-2" style="border-top:1px solid var(--border-subtle); padding-top:var(--space-3)">
          <strong style="font-size:var(--fs-sm)">Driver Configuration Settings</strong>
          <div class="ab-searchgrid">
            ${schema.configFields.map(cf => `
              <div class="ab-field">
                <label for="new-profile-cfg-${esc(cf.key)}">${esc(cf.label)}</label>
                ${profileConfigControl(cf, `new-profile-cfg-${cf.key}`, 'data-new-cfg-key', cf.default ?? '')}
                ${cf.hint ? `<p class="ab-caption ab-muted">${esc(cf.hint)}</p>` : ''}
              </div>
            `).join('')}
          </div>
        </div>
      `;
}

export async function pageAdminSupplierDetail(ctx) {
  const supplierId = ctx.params[0];
  ctx.view.innerHTML = `<div class="ab-stack-6" id="supplier-detail-root">${skeletonLines(6)}</div>`;
  const root = $('#supplier-detail-root', ctx.view);

  async function load() {
    root.innerHTML = skeletonLines(6);
    try {
      const [supplier, adaptersRes] = await Promise.all([
        api.admin.supplier(supplierId),
        api.admin.adapters().catch(() => ({ total: 0, adapters: [] })),
      ]);
      if (ctx.isStale()) return;
      render(supplier, adaptersRes.adapters || []);
    } catch (err) {
      root.innerHTML = errorState(err, { retryLabel: 'Load supplier again' });
      const retry = $('[data-retry]', root);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render(supplier, allAdapters) {
    let readyAdapters = (allAdapters || []).filter((a) => a.state === 'ready');
    if (!readyAdapters.length) {
      readyAdapters = [...BUILTIN_READY_ADAPTERS];
    }
    const terms = supplier.commercial_terms || {};
    const profiles = supplier.profiles || [];
    const caps = supplier.capabilities || {};
    const accountProfile = accountProfileOf(profiles);
    const unattachedAdapters = readyAdapters.filter(a => !profiles.some(p => String(p.adapter_id) === String(a.id)));
    const matchingCode = (supplier.code || supplier.name || '').toLowerCase();
    let defaultSelectedAdapter = unattachedAdapters[0];
    if (matchingCode.includes('arabiabeds') || matchingCode.includes('dm')) {
      defaultSelectedAdapter = unattachedAdapters.find(a => (a.code || '').toLowerCase().includes('dm')) || unattachedAdapters[0];
    } else if (matchingCode.includes('juniper')) {
      defaultSelectedAdapter = unattachedAdapters.find(a => (a.code || '').toLowerCase() === 'juniper') || unattachedAdapters[0];
    } else if (matchingCode.includes('expedia')) {
      defaultSelectedAdapter = unattachedAdapters.find(a => (a.code || '').toLowerCase().includes('expedia')) || unattachedAdapters[0];
    } else if (matchingCode === 'iol' || matchingCode.startsWith('iol')) {
      defaultSelectedAdapter = unattachedAdapters.find(a => (a.code || '').toLowerCase() === 'iol') || unattachedAdapters[0];
    }

    const actions = `
      <a href="/admin/suppliers" class="ab-btn ab-btn--outline">
        ${icon('arrow-left')}<span>Back to suppliers</span>
      </a>
      <a href="/admin/mapping" class="ab-btn ab-btn--outline">
        ${icon('shuffle')}<span>Hotel mapping</span>
      </a>
      ${supplier.code ? `<a href="/admin/imports?supplier=${esc(encodeURIComponent(supplier.code))}" class="ab-btn ab-btn--outline">
        ${icon('upload')}<span>Import mappings</span>
      </a>` : ''}
    `;

    root.innerHTML = `
      <div class="ab-stack-6">
        ${pageHead(supplier.name || 'Supplier detail', {
          lead: `Configure profile, commercial terms, integration profiles, capabilities, and danger zone for ${supplier.name || 'this supplier'}.`,
          actions,
        })}

        ${supplierIdentitySectionHTML(supplier)}

        ${supplierTermsSectionHTML(supplier, terms)}

        ${supplierProfilesSectionHTML(profiles, readyAdapters, unattachedAdapters, defaultSelectedAdapter)}

        ${accountProfile ? supplierAccountsSectionHTML() : ''}

        ${supplierCapabilitiesSectionHTML(caps)}

        ${supplierDangerZoneSectionHTML()}
      </div>
    `;

    // 3c. Supplier accounts: read after the page renders, so a slow or failed
    // list never holds up the rest of the screen.
    async function loadAccounts() {
      const body = $('#supplier-accounts-body', root);
      if (!body) return;
      body.innerHTML = skeletonLines(2);
      let res;
      try {
        res = await api.admin.supplierAccounts.list(supplierId);
      } catch (err) {
        if (ctx.isStale() || !body.isConnected) return;
        body.innerHTML = errorState(err, { retryLabel: 'Load accounts again' });
        $('[data-retry]', body)?.addEventListener('click', loadAccounts);
        return;
      }
      if (ctx.isStale() || !body.isConnected) return;
      const accounts = res.accounts || [];
      body.innerHTML = supplierAccountsBodyHTML(res);
      const secretFields = accountSecretFields(accountProfile.adapter_code);
      const open = (account) => openAccountDialog({ supplierId, profile: accountProfile, account, secretFields, onSaved: loadAccounts });
      $('#btn-add-account', body)?.addEventListener('click', () => open(null));
      body.querySelectorAll('[data-edit-account]').forEach((btn) => {
        btn.addEventListener('click', () => open(accounts.find((a) => String(a.id) === btn.dataset.editAccount)));
      });
    }
    if (accountProfile) loadAccounts();

    // Dynamic fields for new adapter profile
    function updateNewProfileFields() {
      const select = $('#new-profile-adapter', root);
      const container = $('#new-profile-dynamic-fields', root);
      if (!select || !container) return;
      const selectedOpt = select.options[select.selectedIndex];
      const adapterCode = selectedOpt ? selectedOpt.dataset.code : '';
      const schema = getAdapterSchema(adapterCode);

      container.innerHTML = newProfileFieldsHTML(schema);
    }

    if (unattachedAdapters.length) {
      $('#new-profile-adapter', root)?.addEventListener('change', updateNewProfileFields);
      updateNewProfileFields();
    }

    // 1. Identity Form Submit
    $('#supplier-identity-form', root)?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const name = $('#sup-name', root).value.trim();
      const code = $('#sup-code', root).value.trim();
      const status = $('#sup-status', root).value;
      const priority = Number($('#sup-priority', root).value);
      if (!name) return;
      const ok = await run(() => api.admin.updateSupplier(supplierId, { name, code, status, priority }), 'Supplier identity saved.');
      if (ok) load();
    });

    // 2. Commercial Terms Form Submit
    $('#supplier-commercial-terms-form', root)?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const payment_type = $('#term-payment-type', root).value;
      const payment_period = $('#term-payment-period', root).value;
      const invoice_period = $('#term-invoice-period', root).value;
      const currency = $('#term-currency', root).value.trim().toUpperCase();
      const creditLimitRaw = $('#term-credit-limit', root).value.trim();
      const credit_limit = creditLimitRaw === '' ? null : Number(creditLimitRaw);
      const custom_period_explanation = $('#term-custom-explanation', root).value.trim();
      const internal_note = $('#term-internal-note', root).value.trim();

      const payload = {
        payment_type,
        payment_period,
        invoice_period,
        currency,
        credit_limit,
        custom_period_explanation,
        internal_note,
      };

      const ok = await run(() => api.admin.saveCommercialTerms(supplierId, payload), 'Commercial terms saved.');
      if (ok) load();
    });

    // 3. Save Existing Profiles
    root.querySelectorAll('[data-save-profile]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const adapterId = btn.dataset.saveProfile;
        const card = $(`#profile-card-${adapterId}`, root);
        if (!card) return;

        const endpointInput = $(`#profile-endpoint-${adapterId}`, card);
        const removeSecretCheckbox = $(`#profile-remove-secret-${adapterId}`, card);
        const enabledCheckbox = $(`#profile-enabled-${adapterId}`, card);

        const endpoint = endpointInput ? endpointInput.value.trim() : '';
        const enabled = enabledCheckbox ? enabledCheckbox.checked : true;
        const removeSecret = removeSecretCheckbox ? removeSecretCheckbox.checked : false;

        const existingProfile = profiles.find(p => String(p.adapter_id) === String(adapterId));
        const configuration = { ...(existingProfile?.configuration || {}) };

        card.querySelectorAll('[data-cfg-key]').forEach(input => {
          const key = input.dataset.cfgKey;
          const val = input.value.trim();
          if (input.type === 'checkbox') {
            configuration[key] = input.checked;
          } else if (input.type === 'number') {
            configuration[key] = val !== '' ? Number(val) : 0;
          } else {
            configuration[key] = val;
          }
        });

        const payload = {
          enabled,
          endpoint,
          configuration,
        };

        if (removeSecret) {
          payload.remove_secret = true;
        }

        const secret = {};
        let hasSecret = false;
        card.querySelectorAll('[data-sec-key]').forEach(input => {
          const key = input.dataset.secKey;
          const val = input.value.trim();
          if (val) {
            secret[key] = val;
            hasSecret = true;
          }
        });

        if (hasSecret) {
          payload.secret = secret;
        }

        const ok = await run(() => api.admin.saveSupplierProfile(supplierId, adapterId, payload), 'Adapter profile saved.');
        if (ok) load();
      });
    });

    // 3b. Add New Profile
    $('#btn-add-profile', root)?.addEventListener('click', async () => {
      const adapterSelect = $('#new-profile-adapter', root);
      const adapterId = adapterSelect ? adapterSelect.value : '';
      if (!adapterId) {
        toast('Select a ready adapter.', 'warning');
        return;
      }

      const selectedOpt = adapterSelect.options[adapterSelect.selectedIndex];
      const adapterCode = selectedOpt ? selectedOpt.dataset.code : '';
      const schema = getAdapterSchema(adapterCode);

      const endpointInput = $('#new-profile-endpoint', root);
      const enabledCheckbox = $('#new-profile-enabled', root);

      const endpoint = endpointInput ? endpointInput.value.trim() : '';
      const enabled = enabledCheckbox ? enabledCheckbox.checked : true;

      const configuration = {};
      root.querySelectorAll('[data-new-cfg-key]').forEach(input => {
        const key = input.dataset.newCfgKey;
        const val = input.value.trim();
        if (input.type === 'checkbox') {
          configuration[key] = input.checked;
        } else if (input.type === 'number') {
          configuration[key] = val !== '' ? Number(val) : 0;
        } else {
          configuration[key] = val;
        }
      });

      const secret = {};
      let hasSecret = false;
      root.querySelectorAll('[data-new-sec-key]').forEach(input => {
        const key = input.dataset.newSecKey;
        const val = input.value.trim();
        if (val) {
          secret[key] = val;
          hasSecret = true;
        }
      });

      // Validate required secret fields on new profile attachment
      for (const sf of schema.secretFields) {
        if (sf.required && !secret[sf.key]) {
          toast(`Please provide ${sf.label}.`, 'warning');
          $(`#new-profile-sec-${sf.key}`, root)?.focus();
          return;
        }
      }

      const payload = {
        enabled,
        endpoint,
        configuration,
      };

      if (hasSecret) {
        payload.secret = secret;
      }

      const ok = await run(() => api.admin.saveSupplierProfile(supplierId, adapterId, payload), 'Adapter profile attached.');
      if (ok) load();
    });
    // 4. Capabilities Form Submit
    $('#supplier-capabilities-form', root)?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const capabilities = {};
      CAPABILITY_LABELS.forEach((capability) => {
        const input = $(`input[name="${capability.key}"]`, root);
        capabilities[capability.key] = input ? input.checked : false;
      });
      const ok = await run(() => api.admin.updateSupplierCapabilities(supplierId, capabilities), 'Supplier capabilities saved.');
      if (ok) load();
    });

    // 5. Danger Zone Delete
    $('#btn-delete-supplier', root)?.addEventListener('click', () => {
      openConfirm({
        title: 'Delete supplier',
        body: `Deleting “${supplier.name}” removes this supplier from the registry. This action cannot be undone. Database references to this supplier can reject deletion.`,
        confirmLabel: 'Delete supplier',
        onConfirm: async () => {
          const ok = await run(() => api.admin.deleteSupplier(supplierId), 'Supplier deleted.');
          if (ok) navigate('/admin/suppliers');
        },
      });
    });
  }

  await load();
}

/* ==========================================================================
   /admin/adapters — Global Adapters (operator only, gated on CanViewSuppliers)
   ========================================================================== */

export async function pageAdminAdapters(ctx) {
  ctx.view.innerHTML = `
    <div class="ab-stack-4">
      ${pageHead('Adapters', {
        lead: 'Global adapter protocol drivers and schemas. Ready adapters are available automatically to all organizations without per-tenant deployment.',
      })}
      <div id="adapter-list">${skeletonLines(3)}</div>
    </div>`;

  const listEl = $('#adapter-list', ctx.view);

  async function load() {
    listEl.innerHTML = skeletonLines(3);
    try {
      const res = await api.admin.adapters();
      if (ctx.isStale()) return;
      render(res.adapters || []);
    } catch (err) {
      listEl.innerHTML = errorState(err, { retryLabel: 'Load adapters again' });
      const retry = $('[data-retry]', listEl);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render(adapters) {
    if (!adapters.length) {
      listEl.innerHTML = emptyState({
        icon: 'server',
        title: 'No adapters configured',
        body: 'Platform-global adapter drivers will appear here once registered.',
      });
      return;
    }

    listEl.innerHTML = `
      ${sectionHead('Adapters', `${fmtNumber(adapters.length)} total`)}
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr>
            <th>Adapter</th><th>Code</th><th>State</th><th>Driver Key</th><th>Schema Version</th><th>Updated</th>
          </tr></thead>
          <tbody>
            ${adapters
              .map((a) => {
                const isReady = a.state === 'ready';
                return `<tr>
                  <td class="ab-td-strong" data-label="Adapter">${esc(a.name)}</td>
                  <td data-label="Code"><code>${esc(a.code)}</code></td>
                  <td data-label="State"><span class="ab-status ab-status--${isReady ? 'success' : 'neutral'}">${esc(a.state)}</span></td>
                  <td data-label="Driver Key"><code>${esc(a.driver_key)}</code></td>
                  <td data-label="Schema Version">v${esc(a.schema_version)}</td>
                  <td data-label="Updated">${fmtDateTime(a.updated_at || a.created_at)}</td>
                </tr>`;
              })
              .join('')}
          </tbody>
        </table>
      </div>`;
  }

  await load();
}
