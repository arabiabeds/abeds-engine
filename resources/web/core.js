/* ============================================================================
   core.js — shared foundation for the arabiabeds partner portal
   ----------------------------------------------------------------------------
   Sections
     01  Constants & vocabularies
     02  Utilities (escaping, DOM helpers, query strings; formatters: format.js)
     03  Icon sprite + icon vocabulary
     04  Small render helpers (stars, status pills, tags, skeletons, states)
     05  API client
     06  Overlays: dialogs, sheets, lightbox, toasts (ui-overlay.js)
   The formatters and the overlays live in their own modules and are
   re-exported here, so every page keeps importing from core.js alone.
   No framework, no build step. Every value interpolated from API data goes
   through esc().
   ========================================================================== */

import { fmtNumber, fmtMoney, humanize } from './format.js';

/* ==========================================================================
   01  Constants & vocabularies
   ========================================================================== */

/** Default search check-in: this many days from today (a display default, not a rule). */
export const DEFAULT_CHECKIN_DAYS = 14;

/** Search page requests the contract maximum. */
export const SEARCH_LIMIT = 250;

/** How many result rows are painted before "show more" appends the next batch. */
export const RESULT_BATCH = 24;

export const CURRENCIES = ['USD', 'EUR', 'GBP', 'AED', 'SAR', 'TRY', 'EGP'];

/** sort value -> label. Every mode in contract §4.4 is offered. */
export const SORTS = [
  ['recommended', 'Recommended'],
  ['price_asc', 'Price: low to high'],
  ['price_desc', 'Price: high to low'],
  ['star_desc', 'Stars: high to low'],
  ['star_asc', 'Stars: low to high'],
  ['rating_desc', 'Guest rating: high to low'],
  ['name_asc', 'Name: A to Z'],
  ['name_desc', 'Name: Z to A'],
  ['distance_asc', 'Distance: nearest first'],
];

/** Message categories from contract §4.6. */
export const MSG_CATEGORIES = [
  ['GENERAL', 'General'],
  ['CHECKIN', 'Check-in'],
  ['ROOM_REQUEST', 'Room request'],
  ['TRANSFER', 'Transfer'],
  ['SPECIAL_REQUEST', 'Special request'],
];

/** Webhook event types from contract §4.7, with the extra fields each one uses. */
export const EVENT_TYPES = [
  {
    value: 'itinerary.supplier.confirm',
    label: 'Supplier confirmation',
    note: 'Writes a hotel confirmation number (HCN) onto the booking.',
    fields: ['property_hcn'],
  },
  {
    value: 'itinerary.booking.status_change',
    label: 'Booking status change',
    note: 'Sets the booking status. CANCELLED cancels the booking.',
    fields: ['status'],
  },
  {
    value: 'itinerary.property.message',
    label: 'Property message',
    note: 'Appends a message from the property to the itinerary thread.',
    fields: ['message_text', 'sender_name'],
  },
  {
    value: 'itinerary.agent.confirm',
    label: 'Agent confirmation',
    note: 'Logged only — no change to the booking.',
    fields: [],
  },
  {
    value: 'itinerary.change',
    label: 'Itinerary change',
    note: 'Logged only — no change to the booking.',
    fields: [],
  },
  {
    value: 'itinerary.cancel',
    label: 'Itinerary cancellation',
    note: 'Cancels the booking.',
    fields: [],
  },
  {
    value: 'itinerary.checkin.instructions',
    label: 'Check-in instructions',
    note: 'Appends a system message with the arrival instructions.',
    fields: ['message_text'],
  },
];

/* ==========================================================================
   01b  Entitlements — the screens GET /portal/me says this session may open
   ----------------------------------------------------------------------------
   Set once at boot from /portal/me's `screens` (auth.PortalScreens), read by
   app.js (nav + route table) and pages-admin.js (the /admin tool grid). It
   lives here rather than in app.js because both of those import core.js and
   app.js imports pages-admin.js — putting it in app.js would be a cycle.

   Not a security boundary: every screen's data keeps its own server guard, and
   these helpers only spare an operator a screen that would answer 403 or 404.
   Fail-closed until the answer arrives, so a gated screen is never assumed
   open.
   ========================================================================== */

let allowedScreens = null;

/** Record the server's answer. A non-array (a failed lookup) clears it. */
export function setAllowedScreens(list) {
  allowedScreens = Array.isArray(list) ? new Set(list) : null;
}

/** The "Search as" picker capability: the server's `can_search_as` from /portal/me
    (an operator with an Organization). Rendered from the answer, never derived
    from the role; false until the answer arrives. */
let searchAsAllowed = false;
export function setCanSearchAs(v) { searchAsAllowed = v === true; }
export const canSearchAs = () => searchAsAllowed;

/** The signed-in username, '' until /portal/me answers. Only a key for what the
    browser remembers per account (the recent searches); never an authorization input. */
let sessionUsername = '';
export function setSessionUser(name) { sessionUsername = String(name || ''); }
export const sessionUser = () => sessionUsername;

/** False while /portal/me has not been read; callers say so instead of refusing. */
export const screensKnown = () => allowedScreens !== null;

/** True when the server listed `screen`. An unnamed screen is ungated. */
export function mayOpen(screen) {
  if (!screen) return true;
  return allowedScreens !== null && allowedScreens.has(screen);
}

/* The rail highlight lives in app.js (it knows the matched route); a page that
   changes only its ?tab= calls repaintNav() so the drawer follows. Registered
   rather than imported, because nothing imports app.js. */
let navRepaint = null;
export function onNavRepaint(fn) { navRepaint = fn; }
export function repaintNav() { if (navRepaint) navRepaint(); }

/** Shared default-currency state: the organization's own default
    search currency, read once at boot from GET /internal/v1/organization-settings.
    'USD' until that read completes -- the same fallback the server applies to
    a fresh own_portal.organizations row. */
let defaultCurrency = 'USD';

/** Record the server's answer. */
export function setDefaultCurrency(code) {
  if (code) defaultCurrency = code;
}

export const searchDefaultCurrency = () => defaultCurrency;

/* ==========================================================================
   02  Utilities
   ========================================================================== */

export const $ = (sel, root = document) => root.querySelector(sel);
export const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

const ESC_MAP = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
/** Escape any API-supplied value before it reaches innerHTML. */
export const esc = (v) =>
  v === null || v === undefined ? '' : String(v).replace(/[&<>"']/g, (c) => ESC_MAP[c]);

/** Build a DOM node from a markup string. */
export function node(markup) {
  const t = document.createElement('template');
  t.innerHTML = markup.trim();
  return t.content.firstElementChild;
}

/** Replace an element's children with markup. */
export function fill(elm, markup) {
  if (elm) elm.innerHTML = markup;
  return elm;
}

export const clamp = (n, lo, hi) => Math.min(hi, Math.max(lo, n));

export function debounce(fn, ms = 300) {
  let t;
  const wrapped = (...args) => {
    clearTimeout(t);
    t = setTimeout(() => fn(...args), ms);
  };
  wrapped.cancel = () => clearTimeout(t);
  return wrapped;
}

/* --- dates, numbers & money (format.js) --------------------------------- */

export {
  todayISO, isoOf, addDays, parseISO, minCheckinISO, nightsBetween, fmtDate, fmtDateRange,
  fmtDateTime, fmtRelative, fmtNumber, fmtMoney, moneyParts, plural, humanize, initial,
  partySize, fmtParty, passengerRows, fmtBoard, bookingAdults, bookingChildrenAges, bookingPassengerRows,
  isRoomCancelled, isPartlyCancelled,
} from './format.js';

/** "SAR 4,687.50 supplier" caption when a rate was converted into the shown
    currency; '' when it was quoted in the shown currency already,
    or the rate/its supplier fields are absent. */
export function supplierPriceNote(rate) {
  if (!rate || !rate.supplier_currency || rate.supplier_currency === rate.currency) return '';
  return `<span class="ab-caption ab-muted ab-num">${esc(fmtMoney(rate.supplier_total_rate, rate.supplier_currency))} supplier</span>`;
}

/** A chosen bed type is a request to the property (Expedia certification AP1). */
/**
 * The refundability badge of a rate, quote or booking (Expedia certification
 * AP2): refundable green with the free-cancellation shield, partially
 * refundable amber with its own icon (never the free-cancellation one: part of
 * its price is never refunded), non-refundable red. `refundability` is the
 * three-way value; without it the boolean decides, as before the field.
 */
export function refundBadge(refundability, refundable) {
  const v = refundability || (refundable ? 'refundable' : 'non_refundable');
  if (v === 'refundable') return `<span class="ab-badge ab-badge--success" data-refund="refundable">${icon('free-cancellation', 'ab-i--sm')}Refundable</span>`;
  if (v === 'partially_refundable') return `<span class="ab-badge ab-badge--warning" data-refund="partially_refundable">${icon('partially-refundable', 'ab-i--sm')}Partially refundable</span>`;
  return `<span class="ab-badge ab-badge--danger" data-refund="non_refundable">${icon('non-refundable', 'ab-i--sm')}Non-refundable</span>`;
}

export const BED_NOTE = "Bed type is a request and is not guaranteed; it depends on the property's availability.";

/**
 * The bed type a quote or booking carries (the supplier's own wording) as one
 * .ab-kv row with the request note under it; '' without one.
 */
export function bedTypeKV(bed, label = 'Bed type') {
  if (!String(bed || '').trim()) return '';
  return `<div class="ab-kv-row" data-bed-type>
      <span class="ab-kv-k">${esc(label)}</span>
      <span class="ab-kv-v">${esc(bed)}<span class="ab-bed-note">${esc(BED_NOTE)}</span></span>
    </div>`;
}

/**
 * The supplier's rate terms (§4.4/§4.5: tax_lines, due_at_property, remarks)
 * as two blocks: the remarks the hotel asks to be shown before and after
 * booking, and the itemised taxes and fees with the amount payable at the
 * property. '' when the supplier stated neither.
 */
export function rateTermsHTML(terms, currency) {
  if (!terms) return '';
  const remarks = (terms.remarks || []).filter((r) => String(r).trim() !== '');
  const lines = terms.tax_lines || [];
  const parts = [];
  if (remarks.length) {
    parts.push(`<div class="ab-alert" role="note" data-rate-remarks>
      ${icon('info', 'ab-i--md')}
      <span><strong class="ab-alert-title">Important information from the hotel</strong>
        <ul class="ab-remarks">${remarks.map((r) => `<li>${esc(r)}</li>`).join('')}</ul></span>
    </div>`);
  }
  // A selection of several rooms itemises each room's taxes under its own
  // heading (a quote's rooms[]); the merged list would repeat every line once
  // per room with nothing to tell them apart.
  const perRoom = (terms.rooms || []).filter((r) => (r.tax_lines || []).length);
  const groups = perRoom.length > 1
    ? perRoom.map((r) => ({ title: `Room ${Number(r.room_index) + 1}${r.room_name ? ` · ${r.room_name}` : ''}`, lines: r.tax_lines }))
    : lines.length ? [{ title: '', lines }] : [];
  const lineRow = (l) => `<div class="ab-kv-row">
          <span class="ab-kv-k">${esc(l.name || humanize(l.kind || 'tax'))}<span class="ab-caption ab-muted"> · ${
            l.included ? 'included in the price' : 'payable at the property'
          }</span></span>
          <span class="ab-kv-v ab-num">${esc(fmtMoney(l.amount, l.currency || currency))}</span>
        </div>`;
  if (groups.length) {
    const due = Number(terms.due_at_property) || 0;
    const first = groups[0].lines[0];
    parts.push(`<div class="ab-kv" data-rate-taxes>
      ${groups
        .map((g) => `${g.title ? `<p class="ab-eyebrow">${esc(g.title)}</p>` : ''}${g.lines.map(lineRow).join('')}`)
        .join('')}
      ${
        due > 0
          ? `<div class="ab-kv-row ab-kv-row--total"><span class="ab-kv-k">Payable at the property</span><span class="ab-kv-v ab-num">${esc(
              fmtMoney(due, (first && first.currency) || currency)
            )}</span></div>`
          : ''
      }
    </div>`);
  }
  return parts.length ? `<div class="ab-stack-3">${parts.join('')}</div>` : '';
}

/**
 * Plain text out of the HTML the content feed puts inside policy and fee
 * strings. Tags are never injected into the DOM — they are converted to bullets
 * and line breaks and then removed, and the result is still escaped by callers.
 */
export function stripHtml(value) {
  if (value === null || value === undefined) return '';
  return String(value)
    .replace(/<\s*li[^>]*>/gi, '\n• ')
    .replace(/<\s*br\s*\/?\s*>/gi, '\n')
    .replace(/<\s*\/\s*(p|div|li|ul|ol|tr|h[1-6])\s*>/gi, '\n')
    .replace(/<[^>]*>/g, ' ')
    .replace(/&nbsp;/gi, ' ')
    .replace(/&amp;/gi, '&')
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/[ \t]+/g, ' ')
    .replace(/\n\s*\n+/g, '\n')
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
    .join('\n')
    .trim();
}

/* --- query strings ------------------------------------------------------ */

export function parseQuery(search = location.search) {
  const out = {};
  new URLSearchParams(search).forEach((v, k) => {
    out[k] = v;
  });
  return out;
}

export function buildQuery(obj) {
  const p = new URLSearchParams();
  Object.keys(obj).forEach((k) => {
    const v = obj[k];
    if (v === undefined || v === null || v === '' || (Array.isArray(v) && !v.length)) return;
    p.set(k, Array.isArray(v) ? v.join(',') : String(v));
  });
  const s = p.toString();
  return s ? `?${s}` : '';
}

export const csvToList = (v) =>
  !v ? [] : String(v).split(',').map((s) => s.trim()).filter(Boolean);

/* ==========================================================================
   03  Icon sprite + icon vocabulary
   ========================================================================== */

let spriteIds = new Set();

let assetManifest = null;

/**
 * The versioned URL for an asset JavaScript fetches by path.
 *
 * The server rewrites the asset references it can see in the HTML to carry
 * ?v=<content hash>, and answers a matching ?v= with a year of `immutable`.
 * It cannot see a path that only exists inside a .js file, so those assets —
 * /icons.svg (61 KB, needed on every page) and the two leaflet files —
 * revalidated on every single visit. The server therefore publishes their
 * hashes in a <meta name="ab-asset-manifest"> it fills in at serve time
 * (internal/server/assets.go), and this reads them.
 *
 * Falls back to the bare path whenever the meta tag is missing or does not
 * list this asset: the request then revalidates exactly as it did before,
 * which is the correct failure mode for a cache hint.
 */
export function assetURL(path) {
  if (assetManifest === null) {
    assetManifest = {};
    try {
      const meta = document.querySelector('meta[name="ab-asset-manifest"]');
      const content = (meta && meta.getAttribute('content')) || '';
      content.split(/\s+/).forEach((pair) => {
        const at = pair.lastIndexOf('=');
        if (at > 0) assetManifest[pair.slice(0, at)] = pair.slice(at + 1);
      });
    } catch (err) {
      // A missing manifest is not an error; it just means no version to add.
    }
  }
  const version = assetManifest[path];
  return version ? `${path}?v=${version}` : path;
}

let leafletPromise = null;

/**
 * Load Leaflet only for dialogs that need a map. The shared promise prevents
 * duplicate stylesheets and script requests when more than one map is opened.
 */
export function ensureLeaflet() {
  if (typeof window !== 'undefined' && window.L) return Promise.resolve(window.L);
  if (leafletPromise) return leafletPromise;
  leafletPromise = new Promise((resolve, reject) => {
    if (!document.querySelector('link[data-leaflet]')) {
      const link = document.createElement('link');
      link.rel = 'stylesheet';
      link.href = assetURL('/leaflet.css');
      link.dataset.leaflet = 'true';
      document.head.appendChild(link);
    }
    const script = document.createElement('script');
    script.src = assetURL('/leaflet.js');
    script.onload = () => {
      if (typeof window !== 'undefined' && window.L) resolve(window.L);
      else reject(new Error('Map library failed to initialize (L is undefined).'));
    };
    script.onerror = () => reject(new Error('Map library could not be loaded.'));
    document.head.appendChild(script);
  });
  leafletPromise.catch(() => { leafletPromise = null; });
  return leafletPromise;
}

/**
 * Warm Leaflet after a map-capable screen has painted. The caller opts in, so
 * unrelated routes never download map code; the zero-delay task yields the
 * current paint, while maps and tiles still initialize only when their host dialog is opened.
 */
export function preloadLeaflet() {
  setTimeout(() => { ensureLeaflet().catch(() => {}); }, 0);
}

/** Fetch /icons.svg once and inline it so currentColor and CSS both apply. */
export async function loadSprite() {
  try {
    const res = await fetch(assetURL('/icons.svg'), { credentials: 'same-origin' });
    if (!res.ok) throw new Error(`sprite ${res.status}`);
    const text = await res.text();
    const host = document.createElement('div');
    host.hidden = true;
    host.id = 'ab-sprite';
    host.innerHTML = text;
    document.body.prepend(host);
    spriteIds = new Set($$('symbol', host).map((s) => s.id));
  } catch (err) {
    // Icons are decorative-plus-meaning; a missing sprite must not break the app.
    console.warn('icon sprite unavailable', err);
  }
}

/** True when the sprite really contains this symbol. */
export function hasIcon(key) {
  return spriteIds.size === 0 || spriteIds.has(`i-${key}`);
}

/** <svg class="ab-i"><use href="#i-key"></svg> */
export function icon(key, cls = '') {
  const k = hasIcon(key) ? key : 'dot';
  return `<svg class="ab-i ${cls}" aria-hidden="true"><use href="#i-${esc(k)}"></use></svg>`;
}

/* Label -> icon key. The backend already sends `icon` on amenity objects
   (contract §6); themes, tags and room tags arrive as bare strings, so the UI
   needs the same normalised-substring table. Most specific rule first. */
const ICON_RULES = [
  ['free cancellation', 'free-cancellation'], ['non-refundable', 'non-refundable'],
  ['refundable', 'free-cancellation'], ['instant', 'instant-confirm'],
  ['all-inclusive', 'all-inclusive'], ['all inclusive', 'all-inclusive'],
  ['half board', 'half-board'], ['full board', 'full-board'],
  ['bed and breakfast', 'bed-and-breakfast'], ['bed & breakfast', 'bed-and-breakfast'],
  ['room only', 'room-only'],
  ['breakfast', 'breakfast'],
  ['adults only', 'adults-only'], ['adult only', 'adults-only'],
  ['top rated', 'top-rated'], ['top-rated', 'top-rated'],
  ['great value', 'value'], ['value', 'value'],
  ['new to', 'new'], ['newly', 'new'], ['new ', 'new'],
  ['eco', 'eco'], ['sustain', 'eco'], ['green', 'eco'],
  ['luxur', 'luxury'], ['romantic', 'romantic'], ['honeymoon', 'romantic'],
  ['business cent', 'business-center'], ['business', 'business'],
  ['meeting', 'meeting-room'], ['conference', 'meeting-room'], ['banquet', 'meeting-room'],
  ['ocean view', 'sea-view'], ['sea view', 'sea-view'], ['beach view', 'sea-view'],
  ['city view', 'city-view'], ['mountain view', 'mountain-view'], ['pool view', 'pool-view'],
  ['beachfront', 'beachfront'], ['beach', 'beach'],
  ['private pool', 'private-pool'], ['pool', 'pool'],
  ['water park', 'water-park'], ['waterslide', 'water-park'], ['aqua', 'water-park'],
  ['hot tub', 'hot-tub'], ['jacuzzi', 'hot-tub'], ['whirlpool', 'hot-tub'],
  ['sauna', 'sauna'], ['hammam', 'hammam'], ['turkish bath', 'hammam'],
  ['massage', 'massage'], ['spa', 'spa'],
  ['yoga', 'yoga'], ['pilates', 'yoga'],
  ['fitness', 'gym'], ['gym', 'gym'], ['health club', 'gym'],
  ['tennis', 'tennis'], ['golf', 'golf'], ['ski', 'ski'],
  ['marina', 'marina'], ['boat', 'boat'], ['sail', 'boat'],
  ['bicycle', 'bicycle'], ['bike', 'bicycle'],
  ['hiking', 'hiking'], ['trail', 'hiking'],
  ['casino', 'casino'], ['nightclub', 'nightclub'], ['night club', 'nightclub'],
  ['airport', 'airport-shuttle'], ['shuttle', 'shuttle'], ['transfer', 'shuttle'],
  ['car rental', 'car-rental'], ['car hire', 'car-rental'],
  ['ev charg', 'ev-charger'], ['electric vehicle', 'ev-charger'],
  ['valet', 'parking'], ['parking', 'parking'],
  ['wifi', 'wifi'], ['wi-fi', 'wifi'], ['internet', 'wifi'],
  ['restaurant', 'restaurant'], ['dining', 'restaurant'], ['buffet', 'restaurant'],
  ['snack', 'restaurant'], ['bar', 'bar'], ['lounge', 'bar'], ['pub', 'bar'],
  ['room service', 'room-service'],
  ['air condition', 'air-conditioning'], ['climate control', 'air-conditioning'],
  ['heating', 'heating'], ['fireplace', 'heating'],
  ['kitchenette', 'kitchenette'], ['kitchen', 'kitchen'],
  ['refrigerator', 'fridge'], ['fridge', 'fridge'], ['minibar', 'fridge'], ['mini bar', 'fridge'],
  ['microwave', 'microwave'],
  ['coffee', 'coffee'], ['tea', 'coffee'], ['espresso', 'coffee'],
  ['washer', 'washer'], ['washing machine', 'washer'],
  ['laundry', 'laundry'], ['dry cleaning', 'laundry'], ['ironing', 'laundry'],
  ['safe', 'safe'], ['television', 'tv'], ['tv', 'tv'], ['streaming', 'tv'],
  ['desk', 'desk'], ['workspace', 'desk'],
  ['balcony', 'balcony'], ['terrace', 'terrace'], ['patio', 'terrace'],
  ['garden', 'garden'], ['picnic', 'garden'],
  ['bathtub', 'bathtub'], ['bath', 'bathtub'], ['shower', 'shower'],
  ['hair dryer', 'hair-dryer'], ['hairdryer', 'hair-dryer'],
  ['toiletries', 'toiletries'], ['towels', 'toiletries'], ['bathrobe', 'toiletries'],
  ['non-smoking', 'non-smoking'], ['no smoking', 'non-smoking'],
  ['smoking', 'smoking'],
  ['pet', 'pet-friendly'], ['dog', 'pet-friendly'],
  ['kids club', 'kids-club'], ['children’s club', 'kids-club'],
  ['playground', 'playground'], ['babysit', 'babysitting'], ['childcare', 'babysitting'],
  ['crib', 'crib'], ['cot', 'crib'],
  ['family', 'family'], ['child', 'family'], ['kid', 'family'],
  ['elevator', 'elevator'], ['lift', 'elevator'],
  ['wheelchair', 'wheelchair'], ['accessible', 'accessible'], ['braille', 'accessible'],
  ['sign language', 'accessible'], ['handrail', 'accessible'],
  ['concierge', 'concierge'], ['luggage', 'luggage-storage'], ['baggage', 'luggage-storage'],
  ['24-hour front desk', 'front-desk-24h'], ['24 hour front desk', 'front-desk-24h'],
  ['front desk', 'front-desk-24h'], ['reception', 'front-desk-24h'], ['check-in', 'front-desk-24h'],
  ['check-out', 'front-desk-24h'],
  ['security', 'security'], ['cctv', 'security'], ['safety', 'security'],
  ['atm', 'atm'], ['banking', 'atm'],
  ['currency exchange', 'currency-exchange'], ['exchange', 'currency-exchange'],
  ['connecting room', 'connecting-rooms'], ['sofa bed', 'sofa-bed'], ['sofa', 'sofa-bed'],
  ['king bed', 'king-bed'], ['king', 'king-bed'],
  ['twin', 'twin-bed'], ['double bed', 'king-bed'], ['queen', 'king-bed'], ['bed', 'king-bed'],
  ['suite', 'building'], ['apartment', 'building'], ['villa', 'building'], ['resort', 'building'],
  ['hotel', 'building'],
];

/** Icon key for any label or tag-ish object, never null. */
export const iconOf = (entry) =>
  (toTag(entry) || { icon: iconFor(typeof entry === 'string' ? entry : '') }).icon;

/** Map any human label to an icon key, falling back to `dot` (contract §6). */
export function iconFor(label) {
  const n = String(label || '').toLowerCase();
  for (const [needle, key] of ICON_RULES) if (n.includes(needle)) return key;
  return 'dot';
}

/* Some room `tags` arrive as raw field names from the content feed
   (`bed_count`, `bed_summary`, `category`…). They carry nothing for an agent,
   so they are dropped rather than rendered as if they were features. */
const META_KEYS = new Set([
  'bed_count', 'bed_summary', 'bed_group', 'category', 'room_category', 'max_occupancy',
  'max_adults', 'max_children', 'area_sq_m', 'area_sq_ft', 'view_type', 'bathroom_type',
  'room_id', 'property_id', 'id', 'name', 'overview', 'images', 'amenities', 'tags', 'rates',
  'null', 'undefined', 'none', 'n/a', '-',
]);

/** Normalise an amenity/theme/tag entry to { name, icon }, or null to drop it. */
export function toTag(entry) {
  if (!entry) return null;
  const raw = typeof entry === 'string' ? entry : entry.name || entry.value || entry.code || '';
  const key = String(raw).trim().toLowerCase();
  if (!key || META_KEYS.has(key)) return null;
  // A lone snake_case token is a machine key; make it readable.
  const name = /^[a-z0-9]+(_[a-z0-9]+)+$/.test(key) ? humanize(raw) : String(raw).trim();
  const iconKey = typeof entry === 'object' && entry.icon && hasIcon(entry.icon) ? entry.icon : iconFor(name);
  return { name, icon: iconKey };
}

/* ==========================================================================
   04  Small render helpers
   ========================================================================== */

/**
 * Star rating. One star glyph plus the figure, not a row of five: the icon set
 * is open/stroked by house rule (BRAND §6), and five outlined stars read as an
 * *empty* rating. A single star with a tabular figure is unambiguous, and half
 * ratings (4.5 is common in this data) stay exact.
 */
export function stars(rating) {
  const value = Number(rating);
  if (!Number.isFinite(value) || value <= 0) return '';
  return `<span class="ab-stars" role="img" aria-label="${esc(value.toFixed(1))} star rating">${icon(
    'star'
  )}<span class="ab-stars-value">${esc(value.toFixed(1))}</span></span>`;
}

/** Booking status -> the one status-pill vocabulary (BRAND §7). */
export function statusPill(status) {
  const s = String(status || '').toUpperCase();
  let variant = 'neutral';
  let ico = 'dot';
  if (s === 'CONFIRMED' || s === 'COMPLETED' || s === 'PROCESSED' || s === 'ACCEPTED') {
    variant = 'success';
    ico = 'check-circle';
  } else if (s === 'PENDING' || s === 'ON_REQUEST' || s === 'ON-REQUEST' || s === 'RECEIVED' || s === 'BOOKING' || s === 'CONFIRMING') {
    variant = 'warning';
    ico = 'clock';
  } else if (s === 'CANCELLED' || s === 'CANCELED' || s === 'REJECTED' || s === 'FAILED') {
    variant = 'danger';
    ico = 'x';
  }
  return `<span class="ab-status ab-status--${variant}">${icon(ico, 'ab-i--sm')}${esc(humanize(s) || 'Unknown')}</span>`;
}

/** Icon + text, always together (never icon-only, never text-only). */
export function tagChip(entry, { tint = false } = {}) {
  const t = toTag(entry);
  if (!t || !t.name) return '';
  return `<span class="ab-tag${tint ? ' ab-tag--tint' : ''}">${icon(t.icon)}<span>${esc(t.name)}</span></span>`;
}

export function tagChips(list, opts) {
  return (list || []).map((e) => tagChip(e, opts)).filter(Boolean).join('');
}

/** Metadata amenity strip for the bottom of a result row. */
export function amenityStrip(list, limit = 4) {
  const items = (list || []).map(toTag).filter((t) => t && t.name);
  if (!items.length) return '';
  const shown = items.slice(0, limit);
  const rest = items.length - shown.length;
  return `<div class="ab-amenities">${shown
    .map((t) => `<span class="ab-amenity">${icon(t.icon)}<span>${esc(t.name)}</span></span>`)
    .join('')}${
    rest > 0
      ? `<span class="ab-amenity"><span class="ab-caption">+${fmtNumber(rest)} more</span></span>`
      : ''
  }</div>`;
}

/** The house page header: title, optional lead, optional action row. */
export function pageHead(title, { lead = '', actions = '', eyebrow = '' } = {}) {
  return `<header class="ab-pagehead">
    <div class="ab-pagehead-row">
      <div class="ab-pagehead-id">
        ${eyebrow ? `<p class="ab-eyebrow">${eyebrow}</p>` : ''}
        <h1>${esc(title)}</h1>
      </div>
      ${actions ? `<div class="ab-btnrow">${actions}</div>` : ''}
    </div>
    ${lead ? `<p class="ab-lead ab-pagehead-lead">${esc(lead)}</p>` : ''}
  </header>`;
}

/** The house section header: eyebrow + hairline rule (+ optional right note). */
export function sectionHead(title, aside = '', extraClass = '') {
  return `<div class="ab-sec ${extraClass}"><h2 class="ab-sec-title">${esc(title)}</h2><span class="ab-sec-rule"></span>${
    aside ? `<span class="ab-sec-aside">${aside}</span>` : ''
  }</div>`;
}

/** Segmented data strip — the recurring itinerary/search readout. */
export function dataStrip(segments, { inverse = false, actions = '' } = {}) {
  const segs = segments
    .filter(Boolean)
    .map(
      (s) => `<div class="ab-strip-seg${s.grow ? ' ab-strip-seg--grow' : ''}">
        <span class="ab-eyebrow">${esc(s.label)}</span>
        <span class="ab-strip-seg-val${s.big ? ' ab-strip-seg-val--lg' : ''}">${s.html || esc(s.value)}</span>
      </div>`
    )
    .join('');
  return `<div class="ab-strip${inverse ? ' ab-strip--inverse' : ''}">${segs}${
    actions ? `<div class="ab-strip-actions">${actions}</div>` : ''
  }</div>`;
}

/* --- async surface states ----------------------------------------------- */

export function skeletonRows(count = 4) {
  const row = `<div class="ab-sk-row">
      <div class="ab-sk ab-sk-row-media"></div>
      <div class="ab-sk-row-body">
        <div class="ab-sk ab-sk--line" style="width:38%"></div>
        <div class="ab-sk ab-sk--title"></div>
        <div style="display:flex;gap:8px"><div class="ab-sk ab-sk--chip"></div><div class="ab-sk ab-sk--chip"></div><div class="ab-sk ab-sk--chip"></div></div>
        <div class="ab-sk ab-sk--line" style="width:64%"></div>
      </div>
    </div>`;
  return `<div class="ab-rows" aria-hidden="true">${row.repeat(count)}</div>`;
}

export function skeletonLines(count = 3, widths = ['92%', '78%', '54%']) {
  return `<div class="ab-stack" aria-hidden="true">${Array.from({ length: count })
    .map((_, i) => `<div class="ab-sk ab-sk--line" style="width:${widths[i % widths.length]}"></div>`)
    .join('')}</div>`;
}

export function skeletonCard(lines = 4) {
  return `<div class="ab-card ab-card--pad">${skeletonLines(lines)}</div>`;
}

export function emptyState(optsOrTitle, bodyIfPositional, iconIfPositional = 'search') {
  let ico = 'search';
  let title = '';
  let body = '';
  let action = '';
  if (typeof optsOrTitle === 'string') {
    title = optsOrTitle;
    body = bodyIfPositional || '';
    ico = iconIfPositional || 'search';
  } else if (optsOrTitle && typeof optsOrTitle === 'object') {
    ico = optsOrTitle.icon || 'search';
    title = optsOrTitle.title || '';
    body = optsOrTitle.body || '';
    action = optsOrTitle.action || '';
  }
  return `<div class="ab-empty">
    <span class="ab-empty-icon">${icon(ico, 'ab-i--xl')}</span>
    <h3>${esc(title)}</h3>
    <p>${esc(body)}</p>
    ${action}
  </div>`;
}

export function errorState(err, opts = {}) {
  let message = 'Something went wrong.';
  let code = '';
  let field = '';
  let title = '';
  let retryLabel = 'Try again';
  let retryAttr = 'data-retry';

  if (typeof opts === 'string') {
    title = typeof err === 'string' ? err : '';
    message = opts;
  } else if (opts && typeof opts === 'object') {
    if (opts.retryLabel) retryLabel = opts.retryLabel;
    if (opts.retryAttr) retryAttr = opts.retryAttr;
    if (opts.title) title = opts.title;
    if (opts.message || opts.body) message = opts.message || opts.body;
  }

  if (typeof err === 'string') {
    if (typeof opts !== 'string') {
      message = err;
    }
  } else if (err && typeof err === 'object') {
    if (err.title) title = err.title;
    if (err.body) message = err.body;
    if (err.message) message = err.message;
    code = err.code || '';
    field = err.field || '';
  }

  return `<div class="ab-empty ab-empty--danger">
    <span class="ab-empty-icon">${icon('alert-triangle', 'ab-i--xl')}</span>
    <h3>${esc(title || errorTitle(code))}</h3>
    <p>${esc(message)}</p>
    ${
      code || field
        ? `<p class="ab-caption">${code ? `code <span class="ab-mono">${esc(code)}</span>` : ''}${
            field ? ` · field <span class="ab-mono">${esc(field)}</span>` : ''
          }</p>`
        : ''
    }
    <button type="button" class="ab-btn ab-btn--outline" ${retryAttr}>
      ${icon('refresh')}<span>${esc(retryLabel)}</span>
    </button>
  </div>`;
}

function errorTitle(code) {
  switch (code) {
    case 'not_found':
      return 'Not found';
    case 'rule_violation':
      return 'That breaks a booking rule';
    case 'invalid_request':
      return 'The request needs a change';
    case 'forbidden':
      return 'Not allowed with this credential';
    case 'rate_limited':
      return 'Too many requests';
    default:
      return 'The request failed';
  }
}

/** Inline error strip for form-level failures. */
export function alertStrip(message, variant = 'danger', title = '') {
  const ico = variant === 'success' ? 'check-circle' : variant === 'warning' ? 'alert-triangle' : variant === 'danger' ? 'alert-triangle' : 'info';
  return `<div class="ab-alert ab-alert--${variant}" role="${variant === 'danger' ? 'alert' : 'status'}">
    ${icon(ico, 'ab-i--md')}
    <span>${title ? `<strong class="ab-alert-title">${esc(title)}</strong>` : ''}${esc(message)}</span>
  </div>`;
}

/** An empty error slot under the field `id`; the form's script fills it and ties it to the input. */
export const fieldErrorSlot = (id) => `<p class="ab-fielderror" id="${id}-err" data-error-for="${id}" hidden></p>`;

/** One section of a page that failed to load: what is missing in plain words, a
    Retry button (`data-retry`), and the server's own text behind a disclosure. */
export function loadFailure(message, err) {
  const detail = (err && err.message) || '';
  return `<div class="ab-alert ab-alert--warning" role="status">
    ${icon('alert-triangle', 'ab-i--md')}
    <div class="ab-loadfail">
      <strong class="ab-alert-title">${esc(message)}</strong>
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-retry>${icon('rotate-ccw', 'ab-i--sm')}<span>Retry</span></button>
      ${detail ? `<details><summary>Technical details</summary><p class="ab-mono">${esc(detail)}</p></details>` : ''}
    </div>
  </div>`;
}

/** Close a popup once keyboard focus moves to an element outside `wrap`. A
    pointer click on something unfocusable has no relatedTarget and is left to
    the popup's own outside-click handler. */
export function closeOnFocusLeave(wrap, close) {
  wrap.addEventListener('focusout', (e) => {
    if (e.relatedTarget && !wrap.contains(e.relatedTarget)) close();
  });
}

/** Syntax-highlighted JSON. Escapes first, then decorates tokens. */
export function jsonView(value, { maxHeight = '' } = {}) {
  let text;
  try {
    text = typeof value === 'string' ? JSON.stringify(JSON.parse(value), null, 2) : JSON.stringify(value, null, 2);
  } catch (e) {
    text = String(value);
  }
  const decorated = esc(text)
    .replace(/(&quot;(?:[^&]|&(?!quot;))*?&quot;)(\s*:)/g, '<span class="j-key">$1</span><span class="j-punc">$2</span>')
    .replace(/:\s(&quot;(?:[^&]|&(?!quot;))*?&quot;)/g, ': <span class="j-str">$1</span>')
    .replace(/:\s(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g, ': <span class="j-num">$1</span>')
    .replace(/:\s(true|false)/g, ': <span class="j-bool">$1</span>')
    .replace(/:\s(null)/g, ': <span class="j-null">$1</span>');
  return `<pre class="ab-json"${maxHeight ? ` style="max-height:${maxHeight}"` : ''}>${decorated}</pre>`;
}

/** Code block with a copy button; `id` links the button to the payload. */
export function codeBlock(label, value) {
  const id = `code-${Math.random().toString(36).slice(2, 8)}`;
  return `<div>
    <div class="ab-codebar">
      <span>${esc(label)}</span>
      <button type="button" class="ab-copybtn" data-copy-target="${id}">${icon('copy', 'ab-i--sm')}<span>Copy</span></button>
    </div>
    <div id="${id}">${jsonView(value)}</div>
  </div>`;
}

/* ==========================================================================
   05  API client
   ========================================================================== */

export class ApiError extends Error {
  constructor(message, { status = 0, code = '', field = '', details = null } = {}) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.field = field;
    this.details = details;
  }
}

let redirecting = false;

/** Send the operator to the login page, remembering where they were. */
export function redirectToLogin() {
  if (redirecting) return;
  redirecting = true;
  const next = location.pathname + location.search;
  location.replace(`/login?next=${encodeURIComponent(next)}`);
}

/* The session log (contract §1.1 "X-Abeds-Session"): a search starts a
   session and the server names it in the response header; the quote and the
   booking made from that search send the name back so all three land in one
   session -- the same practice a partner integrating the API is asked to
   follow. `session: 'new'` on a call means "start afresh, remember what the
   server answers"; `session: 'continue'` means "send what we remember, and
   keep whatever the server answers". Calls without the option neither send
   nor touch it: a cancellation from the bookings screen is its own session. */
let shoppingSession = '';
const SESSION_HEADER = 'X-Abeds-Session';

/** The session id the last search/quote/booking round-trip was logged under. */
export function currentShoppingSession() {
  return shoppingSession;
}

// A failed answer without the §2 envelope did not come from the API but from
// the proxy in front of it: Traefik answers 404 (and the edge 502/503/504)
// for the seconds a deploy swaps the container. A read is asked again rather
// than shown as "not found".
const PROXY_RETRY_DELAYS_MS = [700, 1500, 3000];

async function request(path, opts = {}) {
  for (let attempt = 0; ; attempt++) {
    try {
      return await requestOnce(path, opts);
    } catch (err) {
      const method = opts.method || 'GET';
      if (method !== 'GET' || !(err instanceof ApiError) || !err.fromProxy || attempt >= PROXY_RETRY_DELAYS_MS.length) throw err;
      await new Promise((resolve, reject) => {
        const t = setTimeout(resolve, PROXY_RETRY_DELAYS_MS[attempt]);
        opts.signal?.addEventListener('abort', () => { clearTimeout(t); reject(opts.signal.reason ?? new DOMException('Aborted', 'AbortError')); }, { once: true });
      });
    }
  }
}

async function requestOnce(path, { method = 'GET', body, query, signal, session, headers } = {}) {
  const url = path + (query ? buildQuery(query) : '');
  const init = {
    method,
    credentials: 'same-origin',
    headers: { Accept: 'application/json' },
    signal,
  };
  if (headers) Object.assign(init.headers, headers);
  if (body instanceof FormData) {
    init.body = body; // multipart: the browser sets the boundary header
  } else if (body !== undefined) {
    init.headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  if (session === 'continue' && shoppingSession) {
    init.headers[SESSION_HEADER] = shoppingSession;
  }

  let res;
  try {
    res = await fetch(url, init);
  } catch (err) {
    if (err && err.name === 'AbortError') throw err;
    throw new ApiError('The portal could not reach the API. Check your connection and retry.', {
      code: 'network',
    });
  }

  if (res.status === 401) {
    redirectToLogin();
    throw new ApiError('Your session expired. Signing you in again.', { status: 401, code: 'unauthorized' });
  }
  if (session) {
    const named = res.headers.get(SESSION_HEADER);
    if (named) shoppingSession = named;
  }

  const text = await res.text();
  let payload = null;
  if (text) {
    try {
      payload = JSON.parse(text);
    } catch (e) {
      payload = null;
    }
  }

  if (!res.ok) {
    // Every handler answers through the §2 envelope (internal/server's
    // TestHandlersUseTheAPIErrorEnvelope pins it), so `error` is always an
    // object `{code,message,...}` here, or absent.
    const e = (payload && payload.error) || {};
    const err = new ApiError(e.message || `The API returned HTTP ${res.status}.`, {
      status: res.status,
      code: e.code || '',
      field: e.field || '',
      details: e.details || null,
    });
    err.fromProxy = !(payload && payload.error) && [404, 502, 503, 504].includes(res.status);
    throw err;
  }
  return payload;
}

/**
 * LEGACY. `api('/api/v1/...')` — the bare, untyped form: a path built at the
 * call site and handed straight to request().
 *
 * It stays callable so an old call site cannot become a TypeError in an
 * operator's face (that is exactly how the back-office once rendered an error
 * card), but nothing under web/ may use it any more: the whole point of the
 * typed helpers below is that this file is the portal's endpoint inventory, and
 * a screen that carries its URLs inline is a screen missing from that
 * inventory. `TestPortalUsesTypedAPIHelpers` (internal/server) fails the build
 * if a bare `api(...)` call comes back, so a reintroduction is caught in review
 * rather than in production. Add a named helper below instead.
 */
/** The cancel / cancel-penalties query: `reason` when given, `room_indexes` as
    one comma list only when rooms are named; null (no query) otherwise, so an
    existing whole-booking call sends exactly what it always did. */
function cancelQuery(reason, roomIndexes) {
  const q = {};
  if (reason) q.reason = reason;
  if (Array.isArray(roomIndexes) && roomIndexes.length) q.room_indexes = roomIndexes.join(',');
  return Object.keys(q).length ? q : null;
}

/** The portal-only X-Abeds-Act-As header for a search, or none. */
function actAsHeader(actAs) {
  return actAs ? { 'X-Abeds-Act-As': actAs } : undefined;
}

function apiFn(path, opts) {
  return request(path, opts);
}

export const api = Object.assign(apiFn, {
  // LEGACY, like apiFn above: an untyped path, straight to request(). There are
  // deliberately no verb shims (get/post/put/del) beside it: this file is meant
  // to offer one way to reach the API, the named helpers. `api.request` exists only as
  // the escape hatch for something the inventory genuinely cannot express;
  // TestPortalUsesTypedAPIHelpers bans it, and any verb shim, from web/.
  request,

  /* --- typed helpers, one per contract endpoint the UI uses --- */
  me: () => request('/portal/me'),
  autocomplete: (q, signal) => request('/api/v1/geography/autocomplete', { query: { q, limit: 10 }, signal }),
  property: (id) => request(`/api/v1/content/properties/${encodeURIComponent(id)}`),
  /* actAs ("client:<id>" | "agency:<id>", optional, operator sessions only) runs the
     search under that subject's settings (contract §4.4 "Searching as a client or agency"). */
  search: (payload, signal, actAs) =>
    request('/api/v1/search', { method: 'POST', body: payload, signal, session: 'new', headers: actAsHeader(actAs) }),
  bookings: (query) => request('/api/v1/bookings', { query }),
  booking: (id) => request(`/api/v1/bookings/${encodeURIComponent(id)}`),
  /* Re-filter / re-sort / re-page the search run the server still holds (no supplier call);
     the server prices afresh when the run is gone or the search identity changed. */
  searchFromRun: (payload, runId, signal, actAs) =>
    request('/api/v1/search', {
      method: 'POST', body: payload, signal, session: 'continue',
      headers: { 'X-Abeds-Search-Run': runId, ...actAsHeader(actAs) },
    }),
  /* The "search as" picker's list (§4.10 "Search-as subjects"): active API clients and retail agencies. */
  actAsSubjects: (q, limit, signal) => request('/internal/v1/act-as/subjects', { query: { q, limit }, signal }),
  /* Booking on behalf of a retail agency (§4.10 "Booking on behalf"): quote the offers of the
     search the property page ran as that agency, then book the quote for a guest. */
  onBehalfQuote: (body) => request('/internal/v1/act-as/bookings/quote', { method: 'POST', body }),
  onBehalfBook: (body) => request('/internal/v1/act-as/bookings', { method: 'POST', body }),
  createBooking: (payload) => request('/api/v1/bookings', { method: 'POST', body: payload, session: 'continue' }),
  quote: (payload) => request('/api/v1/bookings/quote', { method: 'POST', body: payload, session: 'continue' }),
  // A multi-room selection (§4.5 rate_ids): one rate per requested room, or
  // the one rate pricing them all, by the offer handles a search returned.
  quoteSelection: (rateIds, currency) =>
    request('/api/v1/bookings/quote', { method: 'POST', body: { rate_ids: rateIds, currency }, session: 'continue' }),
  updateBooking: (id, payload) => request(`/api/v1/bookings/${encodeURIComponent(id)}`, { method: 'PUT', body: payload }),
  // roomIndexes (0-based) cancels or quotes only those rooms of a multi-room
  // booking (§4.5 partial cancellation); without it, the whole booking as before.
  cancelBooking: (id, reason, roomIndexes) =>
    request(`/api/v1/bookings/${encodeURIComponent(id)}`, { method: 'DELETE', query: cancelQuery(reason, roomIndexes) }),
  cancelPenalties: (id, roomIndexes) =>
    request(`/api/v1/bookings/${encodeURIComponent(id)}/cancel-penalties`, { query: cancelQuery('', roomIndexes) }),
  bookingNotifications: (id) => request(`/api/v1/bookings/${encodeURIComponent(id)}/notifications`),
  messages: (id) => request(`/api/v1/bookings/${encodeURIComponent(id)}/messages`),
  sendMessage: (id, payload) =>
    request(`/api/v1/bookings/${encodeURIComponent(id)}/messages`, { method: 'POST', body: payload }),
  notifications: (query) => request('/api/v1/webhooks/notifications', { query }),
  simulate: (payload) => request('/api/v1/webhooks/simulate', { method: 'POST', body: payload }),
  fxRates: () => request('/api/v1/fx-rates'),

  organizationContext: {
    organizations: () => request('/internal/v1/organizations'),
    select: (organizationId) =>
      request('/internal/v1/organization-context', { method: 'POST', body: { organization_id: organizationId } }),
    clear: () => request('/internal/v1/organization-context', { method: 'DELETE' }),
  },

  /* --- §4.10 admin panel. Operator portal session only; a partner key gets a
         401 from these, which is the point of the separate namespace. --- */
  admin: {
    /* --- §4.10 session log. Operator only: every entry names a supplier. --- */
    sessions: {
      list: (query, signal) => request('/internal/v1/sessions', { query, signal }),
      stats: () => request('/internal/v1/sessions/stats'),
      get: (id) => request(`/internal/v1/sessions/${encodeURIComponent(id)}`),
      body: (id, seq) => request(`/internal/v1/sessions/${encodeURIComponent(id)}/entries/${encodeURIComponent(seq)}`),
      /* A download, not a fetch: the browser saves the .txt the route answers.
         `entries` narrows it to those sequence numbers (one exchange). */
      exportURL: (id, entries) =>
        `/internal/v1/sessions/${encodeURIComponent(id)}/export${entries && entries.length ? `?entries=${entries.map(encodeURIComponent).join(',')}` : ''}`,
    },
    regions: (query, signal) => request('/internal/v1/geography/regions', { query, signal }),
    region: (id) => request(`/internal/v1/geography/regions/${encodeURIComponent(id)}`),
    saveRegionOverride: (id, payload) =>
      request(`/internal/v1/geography/regions/${encodeURIComponent(id)}/override`, { method: 'PUT', body: payload }),
    clearRegionOverride: (id) =>
      request(`/internal/v1/geography/regions/${encodeURIComponent(id)}/override`, { method: 'DELETE' }),
    addAlias: (id, alias) =>
      request(`/internal/v1/geography/regions/${encodeURIComponent(id)}/aliases`, { method: 'POST', body: { alias } }),
    deleteAlias: (aliasId) =>
      request(`/internal/v1/geography/aliases/${encodeURIComponent(aliasId)}`, { method: 'DELETE' }),
    saveDestinationGeometry: (destinationId, geometry) =>
      request(`/internal/v1/geography/destinations/${encodeURIComponent(destinationId)}/geometry`, {
        method: 'PUT',
        body: { geometry },
      }),
    clearDestinationGeometry: (destinationId) =>
      request(`/internal/v1/geography/destinations/${encodeURIComponent(destinationId)}/geometry`, {
        method: 'DELETE',
      }),

    adapters: () => request('/internal/v1/adapters'),
    suppliers: () => request('/internal/v1/suppliers'),
    createSupplier: (payload) => request('/internal/v1/suppliers', { method: 'POST', body: payload }),
    supplier: (id) => request(`/internal/v1/suppliers/${encodeURIComponent(id)}`),
    updateSupplier: (id, payload) =>
      request(`/internal/v1/suppliers/${encodeURIComponent(id)}`, { method: 'PUT', body: payload }),
    deleteSupplier: (id) => request(`/internal/v1/suppliers/${encodeURIComponent(id)}`, { method: 'DELETE' }),
    updateSupplierCapabilities: (id, capabilities) =>
      request(`/internal/v1/suppliers/${encodeURIComponent(id)}/capabilities`, { method: 'PUT', body: capabilities }),
    saveCommercialTerms: (id, payload) =>
      request(`/internal/v1/suppliers/${encodeURIComponent(id)}/commercial-terms`, { method: 'PUT', body: payload }),
    supplierProfiles: (id) =>
      request(`/internal/v1/suppliers/${encodeURIComponent(id)}/profiles`),
    saveSupplierProfile: (supplierId, adapterId, payload) =>
      request(`/internal/v1/suppliers/${encodeURIComponent(supplierId)}/profiles/${encodeURIComponent(adapterId)}`, {
        method: 'PUT',
        body: payload,
      }),
    /* Hotel mapping workbench (contract §4.10): the pending merge proposals and
       the operator's verdict on one. */
    mappingProposals: (status = 'pending', filters = {}) =>
      request('/internal/v1/mapping/proposals', { query: { status, ...filters } }),
    /* The batch run registry (own_portal.batch_runs): sweeps, dry runs, room
       sweeps, supplier-file mappings -- running, finished, failed, broken. */
    mappingRuns: (limit = 50) => request('/internal/v1/mapping/runs', { query: { limit } }),
    // Supplier tax and fee mapping (internal/taxlabel, migration 0081): our
    // tax types, supplier name -> type mappings, supplier notices and the names
    // seen without a mapping. A DELETE of a mapping names it in the query.
    taxMapping: () => request('/internal/v1/mapping/taxes'),
    saveTaxType: (code, payload) =>
      request(`/internal/v1/mapping/taxes/types/${encodeURIComponent(code)}`, { method: 'PUT', body: payload }),
    deleteTaxType: (code) => request(`/internal/v1/mapping/taxes/types/${encodeURIComponent(code)}`, { method: 'DELETE' }),
    saveTaxNameMapping: (payload) => request('/internal/v1/mapping/taxes/mappings', { method: 'PUT', body: payload }),
    deleteTaxNameMapping: (supplierCode, name) =>
      request('/internal/v1/mapping/taxes/mappings', { method: 'DELETE', query: { supplier_code: supplierCode, name } }),
    setTaxSupplierNotice: (supplierCode, notice) =>
      request(`/internal/v1/mapping/taxes/notices/${encodeURIComponent(supplierCode)}`, { method: 'PUT', body: { notice } }),
    dismissUnmappedTaxName: (supplierCode, name) =>
      request('/internal/v1/mapping/taxes/unmapped', { method: 'DELETE', query: { supplier_code: supplierCode, name } }),
    /* The last computed mapping-workbench statistics snapshot (contract
       §4.10): three plain counts plus one row per supplier. 404 when nothing
       has been computed yet -- an answer, not a failure. */
    mappingStats: (entity) => request('/internal/v1/mapping/stats', { query: { entity } }),
    decideMappingProposal: (id, payload) =>
      request(`/internal/v1/mapping/proposals/${encodeURIComponent(id)}/decide`, { method: 'POST', body: payload }),
    /* "Merge all": accepts up to 200 pending proposals the filter selects at
       or above min_score per call and answers how many remain. */
    acceptAllMappingProposals: (payload) =>
      request('/internal/v1/mapping/proposals/accept-all', { method: 'POST', body: payload }),
    /* Takes one supplier property out of its canonical hotel (the undo of a
       wrong merge, one member at a time). */
    detachHotelMember: (payload) =>
      request('/internal/v1/mapping/detach', { method: 'POST', body: payload }),
    roomMappingProposals: (status = 'pending') =>
      request('/internal/v1/mapping/rooms/proposals', { query: { status } }),
    runRoomMappingProposals: () =>
      request('/internal/v1/mapping/rooms/proposals/run', { method: 'POST' }),
    /* The destination queue: Juniper zone -> Expedia region pairs the
       -mode match-destinations sweep held for an operator, server-paged.
       Decided through decideMappingProposal like every other proposal. */
    destinationMappingProposals: (status = 'pending', { limit, offset } = {}) =>
      request('/internal/v1/mapping/destinations/proposals', { query: { status, limit, offset } }),

    /* Bulk mapping import (contract §4.10). Three steps on purpose: an upload
       dry-runs and merges nothing, the commit applies the verdicts the operator
       reviewed, and the rollback records a status without reversing a merge. */
    createMappingImport: (filename, csv) =>
      request('/internal/v1/mapping/imports', { method: 'POST', body: { filename, csv } }),
    commitMappingImport: (importId, force) =>
      request(`/internal/v1/mapping/imports/${encodeURIComponent(importId)}/commit`, {
        method: 'POST',
        body: { force: !!force },
      }),
    rollbackMappingImport: (importId) =>
      request(`/internal/v1/mapping/imports/${encodeURIComponent(importId)}/rollback`, { method: 'POST' }),

    /* Clients and credit (contract §4.10 "Clients and credit"). A blank or
       absent credit_limit_usd means unlimited. */
    clients: () => request('/internal/v1/clients'),
    client: (id) => request(`/internal/v1/clients/${encodeURIComponent(id)}`),
    createClient: (payload) => request('/internal/v1/clients', { method: 'POST', body: payload }),
    updateClient: (id, payload) =>
      request(`/internal/v1/clients/${encodeURIComponent(id)}`, { method: 'PUT', body: payload }),
    clientPayments: (id) => request(`/internal/v1/clients/${encodeURIComponent(id)}/payments`),
    recordClientPayment: (id, payload) =>
      request(`/internal/v1/clients/${encodeURIComponent(id)}/payments`, { method: 'POST', body: payload }),

    /* Partner keys (operator only, contract §4.10 "Partner keys"). create and
       rotate answer the secret, once; endsOld is "now" or "after_24_hours". */
    partnerKeys: {
      list: () => request('/internal/v1/partner-keys'),
      create: (payload) => request('/internal/v1/partner-keys', { method: 'POST', body: payload }),
      update: (key, payload) =>
        request(`/internal/v1/partner-keys/${encodeURIComponent(key)}`, { method: 'PUT', body: payload }),
      rotate: (key, endsOld) =>
        request(`/internal/v1/partner-keys/${encodeURIComponent(key)}/rotate`, { method: 'POST', body: { old_secret_ends: endsOld } }),
      setActive: (key, active) => (active
        ? request(`/internal/v1/partner-keys/${encodeURIComponent(key)}/enable`, { method: 'POST' })
        : request(`/internal/v1/partner-keys/${encodeURIComponent(key)}/disable`, { method: 'POST' })),
      events: (key) => request(`/internal/v1/partner-keys/${encodeURIComponent(key)}/events`),
    },

    /* Supplier access rules (operator only): which supplier feeds an API
       client or a retail agency may be served. */
    supplierAccess: {
      getClient: (id) => request(`/internal/v1/clients/${encodeURIComponent(id)}/supplier-access`),
      setClient: (id, payload) =>
        request(`/internal/v1/clients/${encodeURIComponent(id)}/supplier-access`, { method: 'PUT', body: payload }),
      clientHistory: (id, limit = 100) =>
        request(`/internal/v1/clients/${encodeURIComponent(id)}/supplier-access/history`, { query: { limit } }),
      getAgency: (id) => request(`/internal/v1/retail/agencies/${encodeURIComponent(id)}/supplier-access`),
      setAgency: (id, payload) =>
        request(`/internal/v1/retail/agencies/${encodeURIComponent(id)}/supplier-access`, { method: 'PUT', body: payload }),
      agencyHistory: (id, limit = 100) =>
        request(`/internal/v1/retail/agencies/${encodeURIComponent(id)}/supplier-access/history`, { query: { limit } }),
    },

    /* Supplier accounts (operator only, migration 0093): extra logins under a
       supplier's profile. Who uses one is picked on the supplier-access dialog
       above (its "supplier_accounts" field). No delete: an account is disabled. */
    supplierAccounts: {
      list: (supplierId) => request(`/internal/v1/suppliers/${encodeURIComponent(supplierId)}/accounts`),
      // Every account of the Organization (the Suppliers screen's Accounts tab).
      listAll: () => request('/internal/v1/supplier-accounts'),
      create: (supplierId, payload) =>
        request(`/internal/v1/suppliers/${encodeURIComponent(supplierId)}/accounts`, { method: 'POST', body: payload }),
      update: (supplierId, accountId, payload) =>
        request(`/internal/v1/suppliers/${encodeURIComponent(supplierId)}/accounts/${encodeURIComponent(accountId)}`, { method: 'PUT', body: payload }),
    },

    /* The client ↔ root retail agency link (contract §4.10 "Client ↔ retail
       agency link"), operator only. The preview says what a link change or an
       unlink (read with credit_source=retail_ledger) does to both limits. */
    clientRetailLink: {
      candidates: (id) => request(`/internal/v1/clients/${encodeURIComponent(id)}/retail-link/candidates`),
      preview: (id, agencyId, creditSource) =>
        request(`/internal/v1/clients/${encodeURIComponent(id)}/retail-link/preview`, {
          query: { agency_id: agencyId, credit_source: creditSource },
        }),
      set: (id, payload) =>
        request(`/internal/v1/clients/${encodeURIComponent(id)}/retail-link`, { method: 'PUT', body: payload }),
      remove: (id) => request(`/internal/v1/clients/${encodeURIComponent(id)}/retail-link`, { method: 'DELETE' }),
      history: (id) => request(`/internal/v1/clients/${encodeURIComponent(id)}/retail-link/history`),
    },

    /* Retail agencies, operator side (contract §4.13). Operator only: a root
       agency's commission, credit and payments, and recovery access to every
       user of every agency in the effective Organization. Sub-agencies are
       their parent's to manage on the retail host; here they are read-only
       except for their users. */
    retail: {
      agencies: () => request('/internal/v1/retail/agencies'),
      createAgency: (payload) => request('/internal/v1/retail/agencies', { method: 'POST', body: payload }),
      tree: (id) => request(`/internal/v1/retail/agencies/${encodeURIComponent(id)}`),
      updateAgency: (id, payload) =>
        request(`/internal/v1/retail/agencies/${encodeURIComponent(id)}`, { method: 'PUT', body: payload }),
      users: (agencyId) => request(`/internal/v1/retail/agencies/${encodeURIComponent(agencyId)}/users`),
      createUser: (agencyId, payload) =>
        request(`/internal/v1/retail/agencies/${encodeURIComponent(agencyId)}/users`, { method: 'POST', body: payload }),
      updateUser: (userId, payload) =>
        request(`/internal/v1/retail/users/${encodeURIComponent(userId)}`, { method: 'PUT', body: payload }),
      ledger: (agencyId, query) =>
        request(`/internal/v1/retail/agencies/${encodeURIComponent(agencyId)}/ledger`, { query }),
      recordPayment: (agencyId, payload) =>
        request(`/internal/v1/retail/agencies/${encodeURIComponent(agencyId)}/payments`, { method: 'POST', body: payload }),
      // The finance invoice of a retail booking (internal/retail/invoice.go):
      // the work list / all bookings, a multipart upload (form: file,
      // invoice_number, invoice_date, amount, currency) and its removal.
      invoices: (query) => request('/internal/v1/retail/invoices', { query }),
      uploadInvoice: (bookingId, form) =>
        request(`/internal/v1/retail/bookings/${encodeURIComponent(bookingId)}/invoice`, { method: 'POST', body: form }),
      deleteInvoice: (bookingId) =>
        request(`/internal/v1/retail/bookings/${encodeURIComponent(bookingId)}/invoice`, { method: 'DELETE' }),
      disputes: (query) => request('/internal/v1/retail/disputes', { query }),
      settings: () => request('/internal/v1/retail/settings'),
      updateSettings: (payload) => request('/internal/v1/retail/settings', { method: 'PUT', body: payload }),
    },

    /* Portal users (contract §4.10 "Portal users"). Platform users carry no
       organization_id; PORTAL_USERS only seeds the first account. */
    portalUsers: () => request('/internal/v1/portal-users'),
    createPortalUser: (payload) => request('/internal/v1/portal-users', { method: 'POST', body: payload }),
    updatePortalUser: (id, payload) =>
      request(`/internal/v1/portal-users/${encodeURIComponent(id)}`, { method: 'PUT', body: payload }),
    setPortalUserPassword: (id, password) =>
      request(`/internal/v1/portal-users/${encodeURIComponent(id)}/password`, { method: 'POST', body: { password } }),
    deletePortalUser: (id) => request(`/internal/v1/portal-users/${encodeURIComponent(id)}`, { method: 'DELETE' }),

    /* Organization settings (contract §4.10 "Organization settings"): the
       currency a search defaults to when the caller names none. Readable by
       any portal role; only an operator (or platform owner) may write it. */
    organizationSettings: () => request('/internal/v1/organization-settings'),
    updateOrganizationSettings: (payload) =>
      request('/internal/v1/organization-settings', { method: 'PUT', body: payload }),
  },

  /* --- §4.10 booking back-office. Its own namespace rather than more `admin.*`
         entries: operator-only like them, but every back-office URL lives here,
         so this inventory covers the whole /admin/backoffice surface.

         The one route with no screen behind it is
         `PUT .../bookings/{id}/confirm`; it is deliberately absent rather than
         listed as an unused helper. --- */
  backoffice: {
    stats: () => request('/internal/v1/backoffice/stats'),
    booking: (itinId) => request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}`),
    rebookLine: (itinId, payload) =>
      request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/rebook`, { method: 'POST', body: payload }),
    addLine: (itinId, payload) =>
      request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/lines`, { method: 'POST', body: payload }),
    updateLineHCN: (itinId, lineId, hcn) =>
      request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/lines/${encodeURIComponent(lineId)}/hcn`, {
        method: 'PUT',
        body: { hcn },
      }),
    cancelLine: (itinId, lineId) =>
      request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/lines/${encodeURIComponent(lineId)}`, {
        method: 'DELETE',
      }),
    updateBookingHCN: (itinId, hcn) =>
      request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/hcn`, { method: 'PUT', body: { hcn } }),
    // Retry the retail side (agency ledger, cards, e-mail) of a cancelled
    // retail-owned booking; answers { retail_settlement }.
    settleRetailCancel: (itinId) =>
      request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/retail-settlement`, { method: 'POST' }),
    // Price disputes: a supplier confirmed a booking above the price we
    // created it at (the price-change policy).
    priceDisputes: (query) => request('/internal/v1/backoffice/price-disputes', { query }),
    resolvePriceDispute: (id, payload) =>
      request(`/internal/v1/backoffice/price-disputes/${encodeURIComponent(id)}/resolve`, { method: 'POST', body: payload }),
    // Change requests: a partner's soft change (guest name, special
    // request, other) a supplier was e-mailed; settled here once it answers.
    changeRequests: (query) => request('/internal/v1/backoffice/change-requests', { query }),
    // Amendments (PROD-248): every partner's rebook changes.
    bookingChanges: (query) => request('/internal/v1/backoffice/booking-changes', { query }),
    resolveChangeRequest: (id, payload) =>
      request(`/internal/v1/backoffice/change-requests/${encodeURIComponent(id)}/resolve`, { method: 'POST', body: payload }),
    resendChangeRequest: (id) =>
      request(`/internal/v1/backoffice/change-requests/${encodeURIComponent(id)}/resend`, { method: 'POST', body: {} }),
    // Partner push (PROD-251): every partner's outbound webhook deliveries.
    webhookDeliveries: (query) => request('/internal/v1/backoffice/webhook-deliveries', { query }),
    redeliverWebhook: (id) =>
      request(`/internal/v1/backoffice/webhook-deliveries/${encodeURIComponent(id)}/redeliver`, { method: 'POST', body: {} }),
    // Partial cancellation: room cancellations whose supplier outcome is
    // unknown, or whose claim went stale, wait here for an operator to settle.
    roomCancellations: (query) => request('/internal/v1/backoffice/room-cancellations', { query }),
    bookingRoomCancellations: (itinId) =>
      request(`/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/room-cancellations`),
    settleRoomCancellation: (itinId, id, payload) =>
      request(
        `/internal/v1/backoffice/bookings/${encodeURIComponent(itinId)}/room-cancellations/${encodeURIComponent(id)}/settle`,
        { method: 'POST', body: payload },
      ),
  },
});

/* ==========================================================================
   06  Overlays: dialogs, sheets, lightbox, toasts
   ========================================================================== */

export {
  openOverlay, closeAllOverlays, openConfirm, openLightbox, toast, initCopyDelegation, announce,
} from './ui-overlay.js';
