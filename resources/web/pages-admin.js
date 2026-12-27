/* ============================================================================
   pages-admin.js — the operator admin panel hub (contract §4.10)
   ----------------------------------------------------------------------------
   The screens behind /admin, all of them portal-session only, live in three
   lazily imported modules:

     pages-admin.js             /admin                 hub (the tool grid)
                                /admin/organizations   platform-owner context selector
     pages-admin-geography.js   /admin/geography       Geography Mapping — overrides, aliases
     pages-admin-suppliers.js   /admin/suppliers/**    supplier registry, adapters

   This module also owns run(), the admin screens' shared toast-on-failure
   wrapper; the two sibling modules import it from here.

   Geography Mapping is the screen that changes runtime behaviour: an alias
   added there is resolved by POST /api/v1/search, so typing "Mecca" searches
   the region Expedia calls "Makkah", on that region's coordinates.
   ========================================================================== */

import {
  $, api, esc, icon, skeletonLines, pageHead, emptyState, errorState, toast, mayOpen,
  CURRENCIES, setDefaultCurrency,
} from './core.js';

/* ==========================================================================
   Shared chrome
   ========================================================================== */

// `screen` is the /portal/me screen a tile leads to, so the hub filters itself
// from the same answer the nav rail does: a tile for a screen this session
// cannot open would be a second entry point to the same refusal.
const TOOLS = [
  {
    href: '/admin/backoffice',
    screen: 'admin-backoffice',
    icon: 'layers',
    title: 'Booking back-office',
    body: 'Cross-tenant reservation management, HCN assignment, hotel messaging and push telemetry.',
  },
  {
    href: '/admin/mapping',
    screen: 'admin-mapping',
    icon: 'shuffle',
    title: 'Hotel mapping',
    body: 'Review automated matching proposals and manage canonical hotel merges.',
  },
  {
    href: '/admin/imports',
    screen: 'admin-imports',
    icon: 'upload',
    title: 'Bulk mapping import',
    body: 'Upload spreadsheet mappings, review each row, then merge. A merge cannot be undone.',
  },
  {
    href: '/admin/geography',
    screen: 'admin-geography',
    icon: 'globe',
    title: 'Geography mapping',
    body: 'Correct a region imported from Expedia and give it extra names. An alias resolves on search.',
  },
  {
    href: '/admin/suppliers',
    screen: 'admin-suppliers',
    icon: 'package',
    title: 'Suppliers',
    body: 'This service’s own supplier list, independent of every other suppliers table in the platform.',
  },
  {
    href: '/admin/adapters',
    screen: 'admin-adapters',
    icon: 'server',
    title: 'Adapters',
    body: 'Global supplier protocol drivers and schemas across all organizations.',
  },
  {
    href: '/admin/users',
    screen: 'admin-users',
    icon: 'users',
    title: 'Users',
    body: 'Platform operators and organization accounts. Passwords are stored hashed; PORTAL_USERS only seeds the first account.',
  },
  {
    href: '/admin/clients',
    screen: 'admin-clients',
    icon: 'credit-card',
    title: 'Clients',
    body: 'Clients with a USD credit limit, payment history and a hard refusal once credit is exhausted. Blank limit means unlimited.',
  },
  {
    href: '/admin/retail',
    screen: 'admin-retail',
    icon: 'business',
    title: 'Retail agencies',
    body: 'Root retail agencies and their first admin, credit and payments, recovery access to every agency user, and the retail settings.',
  },
  {
    href: '/admin/sessions',
    screen: 'admin-sessions',
    icon: 'activity',
    title: 'Session log',
    body: 'Every search → quote → booking as one session, with each supplier request and response openable. Find a booking’s whole history by itinerary.',
  },
];

/**
 * Wrap an admin action so a failure is a toast rather than an unhandled
 * rejection, and so the caller only has to write the happy path.
 */
export async function run(fn, okMessage) {
  try {
    const result = await fn();
    if (okMessage) toast(okMessage);
    return result;
  } catch (err) {
    toast((err && err.message) || 'The request failed.', 'danger');
    return null;
  }
}

/* ==========================================================================
   /admin — hub
   ========================================================================== */

export async function pageAdmin(ctx) {
  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${pageHead('Admin panel', { lead: 'Operator tools. Everything here is portal-session only and out of reach of a partner API key.' })}
      <div class="ab-admin-tools">
        ${TOOLS.filter((t) => mayOpen(t.screen)).map(
          (t) => `<a class="ab-admin-tool" href="${esc(t.href)}">
            <span class="ab-admin-tool-icon">${icon(t.icon, 'ab-i--lg')}</span>
            <span class="ab-admin-tool-text">
              <span class="ab-admin-tool-title">${esc(t.title)}</span>
              <span class="ab-caption">${esc(t.body)}</span>
            </span>
            ${icon('chevron-right', 'ab-i--md')}
          </a>`
        ).join('')}
        <!-- One <select> does not earn a row of its own: it rides in the tool
             grid as a static cell (no link, so no hover lift). -->
        <div class="ab-admin-tool ab-admin-tool--static" id="org-settings-card">
          <span class="ab-admin-tool-icon">${icon('currency-exchange', 'ab-i--lg')}</span>
          <div class="ab-admin-tool-text">
            <span class="ab-admin-tool-title">Organization settings</span>
            <div class="ab-field">
              <label for="org-default-currency">Default search currency</label>
              <select class="ab-select" id="org-default-currency" disabled></select>
            </div>
            <div class="ab-btnrow" id="org-settings-actions"></div>
          </div>
        </div>
      </div>
    </div>`;

  const canEdit = mayOpen('admin-users');
  const select = $('#org-default-currency', ctx.view);
  const actions = $('#org-settings-actions', ctx.view);

  try {
    const settings = await api.admin.organizationSettings();
    if (ctx.isStale()) return;
    const current = settings.default_currency || 'USD';
    const codes = CURRENCIES.includes(current) ? CURRENCIES : [current, ...CURRENCIES];
    select.innerHTML = codes.map((c) => `<option value="${esc(c)}"${c === current ? ' selected' : ''}>${esc(c)}</option>`).join('');
  } catch (err) {
    if (ctx.isStale()) return;
    select.innerHTML = `<option>USD</option>`;
  }

  if (canEdit) {
    select.disabled = false;
    actions.innerHTML = `<button type="button" class="ab-btn ab-btn--brand" id="org-settings-save">Save</button>`;
    $('#org-settings-save', actions).addEventListener('click', async () => {
      const btn = $('#org-settings-save', actions);
      btn.disabled = true;
      try {
        const code = select.value;
        await api.admin.updateOrganizationSettings({ default_currency: code });
        setDefaultCurrency(code);
        toast('Organization default currency saved.');
      } catch (err) {
        toast((err && err.message) || 'The request failed.', 'danger');
      } finally {
        btn.disabled = false;
      }
    });
  }
}

/* ==========================================================================
   /admin/organizations — platform-owner context selector
   ========================================================================== */

export async function pageAdminOrganizations(ctx) {
  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${pageHead('Choose organization', { lead: 'Select the organization whose admin tools you need to use. Your platform-owner account remains the recorded actor.' })}
      <div class="ab-card ab-card--pad" id="organization-switcher">
        ${skeletonLines(3)}
      </div>
    </div>`;

  let result;
  try {
    result = await api.organizationContext.organizations();
  } catch (err) {
    const card = $('#organization-switcher', ctx.view);
    if (card) {
      card.innerHTML = errorState(err, { retryLabel: 'Reload organizations' });
      $('[data-retry]', card)?.addEventListener('click', () => pageAdminOrganizations(ctx));
    }
    return;
  }
  if (!result || ctx.isStale()) return;
  const organizations = Array.isArray(result.organizations) ? result.organizations : [];
  const active = organizations.filter((organization) => organization.active !== false);
  const card = $('#organization-switcher', ctx.view);
  if (!active.length) {
    card.innerHTML = emptyState({
      icon: 'layers',
      title: 'No active organizations',
      body: 'An active organization is required before admin tools can be opened.',
    });
    return;
  }

  card.innerHTML = `<form class="ab-stack-4" id="organization-context-form">
    <div class="ab-field">
      <label for="organization-context-id">Organization</label>
      <select class="ab-select" id="organization-context-id" name="organization_id" required>
        ${active.map((organization) => {
          const orgId = organization.id || organization.ID;
          const orgName = organization.name || organization.Name || 'Abeds';
          const orgSlug = organization.slug || organization.Slug || 'abeds';
          return `<option value="${esc(orgId)}">${esc(orgName)} · ${esc(orgSlug)}</option>`;
        }).join('')}
      </select>
      <p class="ab-hint">Choose your active organization context.</p>
    </div>
    <div class="ab-btnrow">
      <button class="ab-btn ab-btn--brand" type="submit">Use organization</button>
    </div>
  </form>`;

  $('#organization-context-form', card)?.addEventListener('submit', async (event) => {
    event.preventDefault();
    const id = Number(new FormData(event.currentTarget).get('organization_id'));
    if (!Number.isSafeInteger(id) || id <= 0) return;
    const btn = $('button[type="submit"]', event.currentTarget);
    if (btn) {
      btn.disabled = true;
      btn.textContent = 'Setting organization...';
    }
    try {
      const selected = await api.organizationContext.select(id);
      if (selected) {
        toast('Organization selected.');
        window.location.href = '/admin';
      }
    } catch (err) {
      toast(err.message || 'Failed to select organization', 'error');
      if (btn) {
        btn.disabled = false;
        btn.textContent = 'Use organization';
      }
    }
  });
}
