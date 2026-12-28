/* ============================================================================
   searchform.js — search state, the search form component, and autocomplete
   ----------------------------------------------------------------------------
   The whole search (destination, dates, occupancy, currency, sort and every
   filter) lives in the URL query string, so reload and back/forward always
   reproduce the same result set. Nothing about a search is kept only in memory.
   ========================================================================== */

import {
  $, $$, api, esc, icon, node, debounce, csvToList, buildQuery, fmtDate, fmtNumber,
  minCheckinISO, addDays, nightsBetween, DEFAULT_CHECKIN_DAYS,
  SEARCH_LIMIT, CURRENCIES, SORTS, alertStrip, clamp, searchDefaultCurrency, plural,
  parseISO, fmtDateRange, todayISO, sessionUser, closeOnFocusLeave, fieldErrorSlot,
} from './core.js';
import { asFromQuery, actAsFieldHTML, mountActAsField, subjectLabel } from './act-as.js';

/* ==========================================================================
   The party: one entry per requested room ({adults, ages})
   ========================================================================== */

export const MAX_ROOMS = 8;
export const MAX_ADULTS = 8;
export const MAX_CHILDREN = 6;
export const MAX_CHILD_AGE = 17;

const intIn = (v, lo, hi, fallback) => {
  const n = Number.parseInt(v, 10);
  return Number.isFinite(n) ? clamp(n, lo, hi) : fallback;
};

/**
 * The party a URL describes. `occ` is either the legacy adults-per-room
 * number (with `rooms` identical rooms) or the per-room form `2-8,1|1`: rooms
 * separated by "|", each the adults then "-" and the children's ages.
 */
export function parseParty(occ, rooms) {
  const raw = String(occ === undefined || occ === null ? '' : occ).trim();
  if (raw && /[|-]/.test(raw)) {
    const party = raw
      .split('|')
      .slice(0, MAX_ROOMS)
      .map((part) => {
        const [adults, ages] = part.split('-');
        return {
          adults: intIn(adults, 1, MAX_ADULTS, 2),
          ages: (ages || '')
            .split(',')
            .filter((a) => a.trim() !== '')
            .slice(0, MAX_CHILDREN)
            .map((a) => intIn(a, 0, MAX_CHILD_AGE, 0)),
        };
      });
    if (party.length) return party;
  }
  const adults = intIn(raw, 1, MAX_ADULTS, 2);
  const count = intIn(rooms, 1, MAX_ROOMS, 1);
  return Array.from({ length: count }, () => ({ adults, ages: [] }));
}

/** The `occ` URL value of a party: `2` for one room of two adults, `2-8,1|1` otherwise. */
export function partyParam(party) {
  return (party || [])
    .map((r) => String(r.adults) + (r.ages && r.ages.length ? `-${r.ages.join(',')}` : ''))
    .join('|');
}

export const partyAdults = (party) => (party || []).reduce((n, r) => n + Number(r.adults || 0), 0);
export const partyChildren = (party) => (party || []).reduce((n, r) => n + (r.ages || []).length, 0);

/** "2 rooms · 3 adults · 1 child" */
export function partySummary(party) {
  const kids = partyChildren(party);
  return [plural((party || []).length || 1, 'room'), plural(partyAdults(party), 'adult')]
    .concat(kids ? [plural(kids, 'child', 'children')] : [])
    .join(' · ');
}

/** "2 adults, 1 child (8)" — one requested room's occupants. */
export function roomGuests(room) {
  const ages = (room && room.ages) || [];
  return [plural(room.adults, 'adult')]
    .concat(ages.length ? [`${plural(ages.length, 'child', 'children')} (${ages.join(', ')})`] : [])
    .join(', ');
}

/* ==========================================================================
   State  <->  URL
   ========================================================================== */

export function defaultState() {
  const checkin = addDays(minCheckinISO(), DEFAULT_CHECKIN_DAYS);
  return {
    dest: '',
    region: '',
    pids: [],
    lat: '',
    lng: '',
    radius: '',
    checkin,
    checkout: addDays(checkin, 3),
    party: [{ adults: 2, ages: [] }],
    cur: searchDefaultCurrency(),
    nat: '',
    sort: 'recommended',
    pmin: '',
    pmax: '',
    star: '',
    am: [],
    th: [],
    tg: [],
    rt: [],
    cat: [],
    sup: [],
    ref: false,
    bkf: false,
    name: '',
    offset: 0,
    best: false,
    as: '',
  };
}

export function stateFromQuery(query = {}) {
  const d = defaultState();
  const num = (v, fallback) => (v !== undefined && v !== '' && Number.isFinite(Number(v)) ? Number(v) : fallback);
  return {
    dest: query.dest || '',
    region: query.region || '',
    pids: csvToList(query.pids),
    lat: query.lat || '',
    lng: query.lng || '',
    radius: query.radius || '',
    checkin: query.in || d.checkin,
    checkout: query.out || d.checkout,
    party: parseParty(query.occ, query.rooms),
    cur: (query.cur || searchDefaultCurrency()).toUpperCase(),
    nat: /^[A-Za-z]{2}$/.test(query.nat || '') ? query.nat.toUpperCase() : '',
    sort: SORTS.some(([v]) => v === query.sort) ? query.sort : 'recommended',
    pmin: query.pmin || '',
    pmax: query.pmax || '',
    star: query.star || '',
    am: csvToList(query.am),
    th: csvToList(query.th),
    tg: csvToList(query.tg),
    rt: csvToList(query.rt),
    cat: csvToList(query.cat),
    sup: csvToList(query.sup),
    ref: query.ref === '1',
    bkf: query.bkf === '1',
    name: query.name || '',
    offset: Math.max(0, num(query.offset, 0)),
    best: query.view === 'best' || query.best === '1' || query.show_best_rate_only === 'true' || query.show_best_rate_only === '1',
    // The operator's "search as" subject (act-as.js); '' unless the server lists the capability.
    as: asFromQuery(query.as),
  };
}

export function queryFromState(s) {
  return buildQuery({
    dest: s.dest,
    region: s.region,
    pids: s.pids,
    lat: s.lat,
    lng: s.lng,
    radius: s.radius,
    in: s.checkin,
    out: s.checkout,
    occ: partyParam(s.party),
    cur: s.cur,
    nat: s.nat,
    sort: s.sort === 'recommended' ? '' : s.sort,
    pmin: s.pmin,
    pmax: s.pmax,
    star: s.star,
    am: s.am,
    th: s.th,
    tg: s.tg,
    rt: s.rt,
    cat: s.cat,
    sup: s.sup,
    ref: s.ref ? '1' : '',
    bkf: s.bkf ? '1' : '',
    name: s.name,
    offset: s.offset || '',
    best: s.best ? '1' : '',
    as: s.as,
  });
}

/** True when the state names a destination the API can resolve (§4.4). */
export function hasDestination(s) {
  return Boolean((s.pids && s.pids.length) || (s.lat && s.lng && s.radius) || s.region || s.dest);
}

/** Build the POST /api/v1/search body. Destination precedence per contract. */
export function searchPayload(s) {
  const filters = {};
  if (s.pmin !== '' && s.pmin !== null) filters.price_min = Number(s.pmin);
  if (s.pmax !== '' && s.pmax !== null) filters.price_max = Number(s.pmax);
  if (s.star) filters.star_min = Number(s.star);
  if (s.cat.length) filters.category = s.cat;
  // Supplier identity is operator-only: the server drops this for anyone else.
  if (s.sup && s.sup.length) filters.suppliers = s.sup;
  if (s.am.length) filters.amenities = s.am;
  if (s.th.length) filters.themes = s.th;
  if (s.tg.length) filters.tags = s.tg;
  if (s.rt.length) filters.room_tags = s.rt;
  if (s.ref) filters.refundable_only = true;
  if (s.bkf) filters.breakfast_included = true;
  if (s.name) filters.name_contains = s.name;

  const party = s.party && s.party.length ? s.party : [{ adults: 2, ages: [] }];
  const body = {
    checkin: s.checkin,
    checkout: s.checkout,
    currency: s.cur || 'USD',
    sort: s.sort || 'recommended',
    limit: SEARCH_LIMIT,
    offset: Number(s.offset) || 0,
  };
  // One room of adults only is the request it always was; anything else
  // names every room (§4.4 occupancies).
  if (party.length === 1 && !(party[0].ages || []).length) {
    body.occupancy = Number(party[0].adults) || 2;
    body.rooms = 1;
  } else {
    body.occupancies = party.map((r) =>
      (r.ages || []).length ? { adults: r.adults, children_ages: r.ages.slice() } : { adults: r.adults }
    );
  }
  if (s.nat) body.nationality = s.nat;
  if (s.best) body.show_best_rate_only = true;
  if (Object.keys(filters).length) body.filters = filters;

  // property_ids > geo > region_id > destination free text.
  if (s.pids && s.pids.length) body.property_ids = s.pids;
  else if (s.lat && s.lng && s.radius) {
    body.geo = { latitude: Number(s.lat), longitude: Number(s.lng), radius_km: Number(s.radius) };
  } else if (s.region) body.region_id = s.region;
  else if (s.dest) body.destination = s.dest;
  return body;
}

/** Check-in rule (§3.1, not in the past), run client-side so the API never 422s for it. */
export function validateDates(s) {
  const min = minCheckinISO();
  if (!s.checkin || !s.checkout) return { ok: false, field: 'checkin', message: 'Pick both a check-in and a check-out date.' };
  if (s.checkin < min) {
    return {
      ok: false,
      field: 'checkin',
      message: `Check-in cannot be in the past — the earliest available date is ${fmtDate(min)}.`,
    };
  }
  const nights = nightsBetween(s.checkin, s.checkout);
  if (nights < 1) return { ok: false, field: 'checkout', message: 'Check-out has to be at least one night after check-in.' };
  if (nights > 30) return { ok: false, field: 'checkout', message: 'The maximum stay is 30 nights.' };
  return { ok: true, nights };
}

/** "Thu 7 Jan – Sun 10 Jan 2027 · 3 nights"; '' while the dates are no valid stay. */
export function stayText(checkin, checkout) {
  const a = parseISO(checkin);
  const b = parseISO(checkout);
  const nights = a && b ? nightsBetween(checkin, checkout) : 0;
  if (nights < 1) return '';
  const day = (d) => d.toLocaleDateString('en-GB', { weekday: 'short' });
  const from = fmtDate(checkin);
  const start = a.getFullYear() === b.getFullYear() ? from.replace(/ \d{4}$/, '') : from;
  return `${day(a)} ${start} – ${day(b)} ${fmtDate(checkout)} · ${plural(nights, 'night')}`;
}

/* ==========================================================================
   Recent searches — per account, in this browser only
   ========================================================================== */

const RECENT_MAX = 5;
const recentKey = () => `ab-recent-searches:${sessionUser()}`;

function readRecent() {
  try {
    const list = JSON.parse(localStorage.getItem(recentKey()) || '[]');
    return Array.isArray(list) ? list.filter((r) => r && typeof r.query === 'string' && r.query.startsWith('?')) : [];
  } catch {
    return []; // private mode, or a value this version did not write
  }
}

/** Remember a submitted search: what was asked, never its filters or results. */
function rememberSearch(s) {
  if (!sessionUser()) return;
  const query = queryFromState({
    ...defaultState(), dest: s.dest, region: s.region, pids: s.pids, lat: s.lat, lng: s.lng, radius: s.radius,
    checkin: s.checkin, checkout: s.checkout, party: s.party, cur: s.cur, nat: s.nat, as: s.as,
  });
  const where = s.dest || (s.pids.length ? `Property ${s.pids.join(', ')}` : `${s.lat}, ${s.lng} within ${s.radius} km`);
  const entry = { query, where, checkin: s.checkin, checkout: s.checkout, party: partySummary(s.party), as: s.as ? subjectLabel(s.as) : '' };
  try {
    localStorage.setItem(recentKey(), JSON.stringify([entry, ...readRecent().filter((r) => r.query !== query)].slice(0, RECENT_MAX)));
  } catch { /* private mode: nothing is remembered */ }
}

/** The last searches as links; '' when there are none. A past check-in cannot be searched again and is left out. */
export function recentSearchesHTML() {
  const list = readRecent().filter((r) => r.checkin >= todayISO());
  if (!list.length) return '';
  return `<ul class="ab-recents">${list
    .map((r) => `<li><a class="ab-recent" href="/search${esc(r.query)}">
        <span class="ab-recent-where">${esc(r.where)}</span>
        <span class="ab-caption">${esc([fmtDateRange(r.checkin, r.checkout), r.party, r.as].filter(Boolean).join(' · '))}</span>
      </a></li>`)
    .join('')}</ul>`;
}

/* ==========================================================================
   The form
   ========================================================================== */

const DEST_HINT = 'Start typing to match regions, cities and individual properties.';

/** The ids the operator typed themselves. One id next to a destination name is a
    property picked from the suggestions, which the destination field already shows. */
const typedPids = (s) => (s.dest && (s.pids || []).length === 1 ? [] : s.pids || []);

const SORT_OPTIONS = (current, hasGeo) =>
  SORTS.map(
    ([v, label]) =>
      `<option value="${v}"${v === current ? ' selected' : ''}${
        v === 'distance_asc' && !hasGeo ? ' disabled' : ''
      }>${esc(label)}${v === 'distance_asc' && !hasGeo ? ' — needs coordinates' : ''}</option>`
  ).join('');

export function sortSelect(current, hasGeo, id = 'sort-select') {
  return `<label class="ab-visually-hidden" for="${id}">Sort results</label>
    <select class="ab-select" id="${id}" data-sort>${SORT_OPTIONS(current, hasGeo)}</select>`;
}

/**
 * Search form markup. `variant`:
 *   'card'   — the primary card on the home screen
 *   'dialog' — inside the "Edit search" dialog on the results screen
 */
// ISO 3166-1 alpha-2 codes offered as the guest's nationality (§4.4
// nationality). Names come from the browser's own Intl data, so no list of
// names ships with the page.
const NATIONALITY_CODES = (
  'AD AE AF AG AI AL AM AO AR AT AU AW AZ BA BB BD BE BF BG BH BI BJ BM BN BO BR BS BT BW BY BZ ' +
  'CA CD CF CG CH CI CL CM CN CO CR CU CV CY CZ DE DJ DK DM DO DZ EC EE EG ER ES ET FI FJ FM FR ' +
  'GA GB GD GE GH GM GN GQ GR GT GW GY HK HN HR HT HU ID IE IL IN IQ IR IS IT JM JO JP KE KG KH ' +
  'KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MG MH MK ML MM MN MO MR ' +
  'MT MU MV MW MX MY MZ NA NE NG NI NL NO NP NR NZ OM PA PE PG PH PK PL PS PT PW PY QA RO RS RU ' +
  'RW SA SB SC SD SE SG SI SK SL SM SN SO SR SS ST SV SY SZ TD TG TH TJ TL TM TN TO TR TT TV TW ' +
  'TZ UA UG US UY UZ VA VC VE VN VU WS XK YE ZA ZM ZW'
).split(' ');

/** A country's English name; the code itself when the browser has none. */
export function countryName(code) {
  try {
    return new Intl.DisplayNames(['en'], { type: 'region' }).of(code) || code;
  } catch {
    return code;
  }
}

let nationalityList = null;
function nationalityOptions() {
  if (nationalityList) return nationalityList;
  let names = null;
  try {
    names = new Intl.DisplayNames(['en'], { type: 'region' });
  } catch {
    names = null;
  }
  nationalityList = NATIONALITY_CODES.map((code) => {
    let name = code;
    try {
      name = (names && names.of(code)) || code;
    } catch {
      name = code;
    }
    return [code, name];
  }).sort((a, b) => a[1].localeCompare(b[1]));
  return nationalityList;
}

/**
 * The same country list as <option>s for a country <select> elsewhere in the
 * portal (an API client's or a retail agency's point-of-sale country, §4.10).
 * `selected` is kept as an extra option when the list does not carry it, so
 * a stored code is never silently replaced on save. No empty option: the
 * caller adds its own ("Select a country", "Not set") where one belongs.
 */
export function countryOptions(selected) {
  const list = nationalityOptions();
  const extra = selected && !list.some(([code]) => code === selected) ? [[selected, countryName(selected)]] : [];
  return [...extra, ...list]
    .map(([code, name]) => `<option value="${esc(code)}"${code === selected ? ' selected' : ''}>${esc(name)}</option>`)
    .join('');
}

export function searchFormMarkup(s, { variant = 'card', submitLabel = 'Search availability' } = {}) {
  const min = minCheckinISO();
  const pids = typedPids(s);
  const advOpen = Boolean(pids.length || (s.lat && s.lng));
  return `<form class="ab-searchform" novalidate data-searchform>
    <div class="ab-searchgrid ab-searchgrid--form">
      <div class="ab-field ab-field--dest">
        <label for="f-dest">Destination, region or property</label>
        <div class="ab-ac" data-ac>
          <div class="ab-inputwrap">
            ${icon('map-pin')}
            <input class="ab-input" id="f-dest" name="dest" type="text" autocomplete="off" spellcheck="false"
              role="combobox" aria-expanded="false" aria-autocomplete="list" aria-controls="ac-list"
              placeholder="City, region, or hotel name" value="${esc(s.dest)}">
          </div>
          <input type="hidden" name="region" value="${esc(s.region)}">
        </div>
        <p class="ab-hint" data-dest-hint>${
          s.region
            ? `${esc(s.dest || `Region ${s.region}`)} selected.`
            : s.dest && (s.pids || []).length === 1
            ? `${esc(s.dest)} selected. The search returns this property only.`
            : DEST_HINT
        }</p>
        ${fieldErrorSlot('f-dest')}
        <p class="ab-override" data-override hidden></p>
      </div>

      <div class="ab-field ab-field--dates" role="group" aria-label="Stay dates">
        <div class="ab-datepair">
          <div class="ab-field">
            <label for="f-in">Check-in</label>
            <input class="ab-input ab-num" id="f-in" name="checkin" type="date" value="${esc(s.checkin)}" min="${min}">
          </div>
          <div class="ab-field">
            <label for="f-out">Check-out</label>
            <input class="ab-input ab-num" id="f-out" name="checkout" type="date" value="${esc(s.checkout)}" min="${addDays(min, 1)}">
          </div>
        </div>
        <p class="ab-hint ab-num ab-stay" data-stay aria-live="polite">${esc(stayText(s.checkin, s.checkout))}</p>
        ${fieldErrorSlot('f-in')}
        ${fieldErrorSlot('f-out')}
      </div>

      <div class="ab-field ab-field--party" data-party>
        <span class="ab-field-label" id="f-party-label">Rooms and guests</span>
        <button type="button" class="ab-select ab-partybtn" id="f-party" aria-haspopup="dialog" aria-expanded="false"
          aria-controls="f-party-pop" aria-labelledby="f-party-label f-party" data-party-toggle>
          ${icon('users')}<span data-party-summary>${esc(partySummary(s.party))}</span>
        </button>
        <div class="ab-partypop" id="f-party-pop" role="group" aria-label="Rooms and guests" hidden data-party-pop></div>
      </div>

      <div class="ab-field">
        <label for="f-cur">Currency</label>
        <select class="ab-select" id="f-cur" name="cur">
          ${[...new Set([s.cur, ...CURRENCIES])].map((c) => `<option value="${c}"${s.cur === c ? ' selected' : ''}>${c}</option>`).join('')}
        </select>
      </div>

      <div class="ab-field ab-field--nat">
        <label for="f-nat">Guest nationality</label>
        <select class="ab-select" id="f-nat" name="nat">
          <option value=""${s.nat ? '' : ' selected'}>Not specified</option>
          ${nationalityOptions()
            .map(([code, name]) => `<option value="${code}"${s.nat === code ? ' selected' : ''}>${esc(name)}</option>`)
            .join('')}
        </select>
      </div>

      ${actAsFieldHTML(s)}

      <div class="ab-field ab-searchsubmit">
        <span class="ab-field-label" aria-hidden="true">&nbsp;</span>
        <button type="submit" class="ab-btn ab-btn--accent ab-btn--block" data-submit>
          ${icon('search', 'ab-i--md')}<span>${esc(submitLabel)}</span>
        </button>
      </div>
    </div>

    <div data-form-error style="margin-top:var(--space-3)"></div>

    <div class="ab-searchadv">
      <details class="ab-disclosure" ${advOpen ? 'open' : ''}>
        <summary>
          ${icon('sliders')}<span>Search by property id or coordinates</span>
          ${icon('chevron-down', 'ab-chevron')}
        </summary>
        <div class="ab-disclosure-body">
          <div class="ab-searchgrid">
            <div class="ab-field ab-field--dest">
              <label for="f-pids">Property ids</label>
              <div class="ab-inputwrap">
                ${icon('hash')}
                <input class="ab-input ab-mono" id="f-pids" name="pids" type="text" autocapitalize="characters" autocomplete="off" spellcheck="false"
                  placeholder="H0000012345, 12586355" value="${esc(pids.join(', '))}">
              </div>
              <p class="ab-hint">Comma separated. Searched instead of the destination.</p>
            </div>
            <div class="ab-field">
              <label for="f-lat">Latitude</label>
              <input class="ab-input ab-num" id="f-lat" name="lat" type="text" autocomplete="off" placeholder="25.2048" value="${esc(s.lat)}">
              ${fieldErrorSlot('f-lat')}
            </div>
            <div class="ab-field">
              <label for="f-lng">Longitude</label>
              <input class="ab-input ab-num" id="f-lng" name="lng" type="text" autocomplete="off" placeholder="55.2708" value="${esc(s.lng)}">
              ${fieldErrorSlot('f-lng')}
            </div>
            <div class="ab-field">
              <label for="f-radius">Radius (km)</label>
              <input class="ab-input ab-num" id="f-radius" name="radius" type="number" min="1" max="200" placeholder="15" value="${esc(s.radius)}">
              ${fieldErrorSlot('f-radius')}
            </div>
            <div class="ab-field ab-searchsubmit">
              <span class="ab-field-label" aria-hidden="true">&nbsp;</span>
              <button type="button" class="ab-btn ab-btn--outline ab-btn--block" data-geolocate>
                ${icon('navigation')}<span>Use my location</span>
              </button>
            </div>
          </div>
        </div>
      </details>
    </div>
  </form>`;
}

/** The rooms-and-guests editor: per requested room its adults, its children and each child's age. */
function partyEditorHTML(party) {
  const opts = (from, to, current, label = (n) => String(n)) =>
    Array.from({ length: to - from + 1 }, (_, i) => from + i)
      .map((n) => `<option value="${n}"${n === Number(current) ? ' selected' : ''}>${esc(label(n))}</option>`)
      .join('');
  return `<div class="ab-partyrooms">${party
    .map(
      (room, i) => `<div class="ab-partyroom" data-room="${i}">
        <div class="ab-partyroom-head">
          <span class="ab-label">Room ${i + 1}</span>
          ${
            party.length > 1
              ? `<button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-remove-room="${i}" aria-label="Remove room ${i + 1}">
                  ${icon('x', 'ab-i--sm')}<span>Remove</span></button>`
              : ''
          }
        </div>
        <div class="ab-partyroom-grid">
          <div class="ab-field">
            <label for="f-pr${i}-a">Adults</label>
            <select class="ab-select" id="f-pr${i}-a" data-adults>${opts(1, MAX_ADULTS, room.adults)}</select>
          </div>
          <div class="ab-field">
            <label for="f-pr${i}-c">Children</label>
            <select class="ab-select" id="f-pr${i}-c" data-children>${opts(0, MAX_CHILDREN, room.ages.length)}</select>
          </div>
          ${room.ages
            .map(
              (age, j) => `<div class="ab-field">
                <label for="f-pr${i}-k${j}">Child ${j + 1} age</label>
                <select class="ab-select" id="f-pr${i}-k${j}" data-age="${j}">${opts(0, MAX_CHILD_AGE, age, (n) => (n === 0 ? 'Under 1' : String(n)))}</select>
              </div>`
            )
            .join('')}
        </div>
      </div>`
    )
    .join('')}</div>
    <div class="ab-partypop-foot">
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-add-room${party.length >= MAX_ROOMS ? ' disabled' : ''}>
        ${icon('plus', 'ab-i--sm')}<span>Add a room</span>
      </button>
      <button type="button" class="ab-btn ab-btn--brand ab-btn--sm" data-party-done>Done</button>
    </div>`;
}

/* ==========================================================================
   Autocomplete markup
   ========================================================================== */

/** Human label for an autocomplete item kind. */
function groupLabel(kind) {
  const map = {
    region: 'Regions',
    city: 'Cities',
    property: 'Properties',
    neighborhood: 'Neighbourhoods',
    airport: 'Airports',
    point_of_interest: 'Points of interest',
    multi_city_vicinity: 'Areas',
    province_state: 'States and provinces',
    country: 'Countries',
    continent: 'Continents',
    high_level_region: 'Regions',
    train_station: 'Train stations',
    metro_station: 'Metro stations',
  };
  return map[kind] || humanizeKind(kind);
}

function humanizeKind(kind) {
  const s = String(kind).replace(/[_-]+/g, ' ').trim();
  return s ? s[0].toUpperCase() + s.slice(1) + 's' : 'Places';
}

function kindIcon(kind) {
  switch (kind) {
    case 'property':
      return 'building';
    case 'city':
    case 'multi_city_vicinity':
      return 'map-pin';
    case 'neighborhood':
      return 'sitemap';
    case 'airport':
      return 'airport-shuttle';
    case 'point_of_interest':
      return 'flag';
    case 'train_station':
    case 'metro_station':
      return 'navigation';
    default:
      return 'globe';
  }
}

/** The autocomplete items in API order, with a group heading whenever the kind changes. */
function autocompleteItemsHTML(list) {
  /* The API orders items regions → cities → properties and `type` carries the
     real region kind (city, neighborhood, airport, point_of_interest, …), so
     the list is rendered in API order with a heading whenever the kind
     changes. Grouping by a fixed set of kinds would silently drop the rest. */
  let html = '';
  let lastKind = null;
  list.forEach((it, i) => {
    const kind = String(it.type || 'region').toLowerCase();
    if (kind !== lastKind) {
      html += `<p class="ab-ac-group">${esc(groupLabel(kind))}</p>`;
      lastKind = kind;
    }
    html += `<button type="button" class="ab-ac-item" role="option" tabindex="-1" id="ac-opt-${i}" data-index="${i}" aria-selected="false">
        ${icon(kindIcon(kind), 'ab-i--md')}
        <span class="ab-ac-item-main">
          <span class="ab-ac-item-label">${esc(it.label || it.name || '')}</span>
          <!-- The API's sublabel already names the region kind, so nothing is
               appended to it; the fallback only fires when it is absent. -->
          <span class="ab-ac-item-sub">${esc(
          it.sublabel || it.sub_text || [groupLabel(kind), it.country_code].filter(Boolean).join(' · ')
        )}</span>
        </span>
        ${
        kind === 'property'
          ? `<span class="ab-ac-item-count">id ${esc(it.id)}</span>`
          : it.property_count === undefined || it.property_count === null
          ? ''
          : /* 0 is worth showing: it tells the operator the region has no
               bookable inventory before they run the search. */
            `<span class="ab-ac-item-count">${fmtNumber(it.property_count)} stays</span>`
      }
      </button>`;
  });
  return html;
}

/* ==========================================================================
   Behaviour
   ========================================================================== */

/**
 * Wire a rendered search form.
 * @returns {{read: Function, form: HTMLFormElement}}
 */
export function mountSearchForm(root, state, { onSubmit } = {}) {
  const form = $('[data-searchform]', root);
  if (!form) return { read: () => state, form: null };

  const errorBox = $('[data-form-error]', form);
  const destInput = $('#f-dest', form);
  const regionInput = form.elements.region;
  const destHint = $('[data-dest-hint]', form);
  // What the destination field stands for: a region, a property picked from the
  // suggestions, or neither (free text). Ids typed by hand live in #f-pids only.
  let chosen = { region: state.region || '', pids: typedPids(state).length ? [] : state.pids || [] };

  /** Show `message` under a field and mark it invalid; '' clears both. */
  function setFieldError(id, message) {
    const slot = $(`[data-error-for="${id}"]`, form);
    const input = $(`#${id}`, form);
    if (!slot || !input) return;
    slot.hidden = !message;
    slot.innerHTML = message ? `${icon('alert-circle', 'ab-i--sm')}<span>${esc(message)}</span>` : '';
    input.classList.toggle('is-invalid', Boolean(message));
    if (message) {
      input.setAttribute('aria-invalid', 'true');
      input.setAttribute('aria-describedby', slot.id);
    } else {
      input.removeAttribute('aria-invalid');
      input.removeAttribute('aria-describedby');
    }
  }

  /** Refuse the submit at one field: the reason under it, the focus in it. */
  function refuse(id, message) {
    setFieldError(id, message);
    const input = $(`#${id}`, form);
    const fold = input.closest('details');
    if (fold) fold.open = true;
    input.focus();
  }

  const clearOwnError = (e) => {
    if (e.target.id) setFieldError(e.target.id, '');
  };
  form.addEventListener('input', clearOwnError);
  form.addEventListener('ab:resolved', clearOwnError);

  /* --- typed ids and coordinates outrank the destination, so say so --- */
  const OVERRIDES = ['f-pids', 'f-lat', 'f-lng', 'f-radius'];
  const overrideNote = $('[data-override]', form);
  function paintOverride() {
    const v = (id) => $(`#${id}`, form).value.trim();
    const pids = csvToList(v('f-pids'));
    const what = pids.length
      ? `property ${pids.join(', ')}`
      : v('f-lat') && v('f-lng') && v('f-radius')
      ? `${v('f-lat')}, ${v('f-lng')} within ${v('f-radius')} km`
      : '';
    overrideNote.hidden = !what;
    overrideNote.innerHTML = what
      ? `${icon('info', 'ab-i--sm')}<span>Searching ${esc(what)} instead of a destination.</span>
         <button type="button" class="ab-textbtn" data-override-clear>Clear</button>`
      : '';
  }
  function clearOverrides() {
    OVERRIDES.forEach((id) => {
      $(`#${id}`, form).value = '';
      setFieldError(id, '');
    });
    paintOverride();
  }
  OVERRIDES.forEach((id) => $(`#${id}`, form).addEventListener('input', paintOverride));
  overrideNote.addEventListener('click', (e) => {
    if (!e.target.closest('[data-override-clear]')) return;
    clearOverrides();
    destInput.focus();
  });
  paintOverride();

  /* --- keep checkout after checkin --- */
  const checkinInput = $('#f-in', form);
  const checkoutInput = $('#f-out', form);
  checkinInput.addEventListener('change', () => {
    const nextMin = addDays(checkinInput.value, 1);
    checkoutInput.min = nextMin;
    if (checkoutInput.value <= checkinInput.value) checkoutInput.value = addDays(checkinInput.value, 3);
    validateInline();
  });
  checkoutInput.addEventListener('change', validateInline);
  const stayNote = $('[data-stay]', form);

  function validateInline() {
    const s = read();
    const v = validateDates(s);
    setFieldError('f-in', !v.ok && v.field === 'checkin' ? v.message : '');
    setFieldError('f-out', !v.ok && v.field === 'checkout' ? v.message : '');
    stayNote.textContent = v.ok ? stayText(s.checkin, s.checkout) : '';
    return v;
  }

  /* --- destination autocomplete --- */
  const acWrap = $('[data-ac]', form);
  let pop = null;
  let items = [];
  let activeIndex = -1;
  let acAbort = null;

  function closePop() {
    if (acAbort) acAbort.abort();
    if (pop) pop.remove();
    pop = null;
    items = [];
    activeIndex = -1;
    destInput.setAttribute('aria-expanded', 'false');
    destInput.removeAttribute('aria-activedescendant');
  }

  function renderPop(list, { loading = false, error = '' } = {}) {
    if (!pop) {
      pop = node('<div class="ab-ac-pop" id="ac-list" role="listbox" aria-label="Destination suggestions"></div>');
      acWrap.appendChild(pop);
      destInput.setAttribute('aria-expanded', 'true');
    }
    if (loading) {
      pop.innerHTML = `<p class="ab-ac-empty"><span class="ab-inline-loading"><span class="ab-spinner"></span>Searching destinations…</span></p>`;
      return;
    }
    if (error) {
      pop.innerHTML = `<p class="ab-ac-empty">${esc(error)}</p>`;
      return;
    }
    if (!list.length) {
      pop.innerHTML = `<p class="ab-ac-empty">No regions, cities or properties match that. Try fewer letters, or search by property id below.</p>`;
      return;
    }
    pop.innerHTML = autocompleteItemsHTML(list);
    // Same order as the rendered list, so arrow keys and the DOM agree.
    items = list.slice();
  }

  function setActive(i) {
    const buttons = $$('.ab-ac-item', pop);
    if (!buttons.length) return;
    activeIndex = (i + buttons.length) % buttons.length;
    buttons.forEach((b, n) => {
      const on = n === activeIndex;
      b.classList.toggle('is-active', on);
      b.setAttribute('aria-selected', on ? 'true' : 'false');
      if (on) {
        destInput.setAttribute('aria-activedescendant', b.id);
        b.scrollIntoView({ block: 'nearest' });
      }
    });
  }

  function choose(item) {
    if (!item) return;
    const kind = (item.type || '').toLowerCase();
    const label = item.label || item.name || '';
    destInput.value = label;
    setFieldError('f-dest', '');
    // A pick is an explicit new destination: nothing typed below may outrank it.
    clearOverrides();
    // Anything that is not a property and carries a region id is searched by
    // region_id — exact and faster than free text, whatever the region kind is
    // (city, neighborhood, airport, point of interest, …).
    const looksLikeRegionId = kind !== 'property' && /^\d+$/.test(String(item.id || ''));
    if (looksLikeRegionId) {
      chosen = { region: String(item.id), pids: [] };
      regionInput.value = chosen.region;
      destHint.textContent = `${label} selected${item.property_count ? `, ${plural(item.property_count, 'property', 'properties')}` : ''}.`;
    } else if (kind === 'property') {
      chosen = { region: '', pids: [String(item.id)] };
      regionInput.value = '';
      destHint.textContent = `${label} selected. The search returns this property only.`;
    } else {
      // A city read off the properties (no region row) carries the city name
      // as its id and "City, CC" as its label. The label does not resolve as
      // free text, the name does, so the name is what the search sends.
      if (kind === 'city' && item.id) destInput.value = String(item.id);
      chosen = { region: '', pids: [] };
      regionInput.value = '';
      destHint.textContent = `Searching for “${destInput.value}” by name.`;
    }
    closePop();
  }

  const runAutocomplete = debounce(async (term) => {
    // Focus moved on while the debounce ran: do not open over the next field.
    if (document.activeElement !== destInput) return;
    if (term.trim().length < 2) {
      closePop();
      return;
    }
    if (acAbort) acAbort.abort();
    acAbort = new AbortController();
    renderPop([], { loading: true });
    try {
      const res = await api.autocomplete(term.trim(), acAbort.signal);
      const list = (res && (res.items || res)) || [];
      renderPop(Array.isArray(list) ? list : []);
    } catch (err) {
      if (err && err.name === 'AbortError') return;
      renderPop([], { error: 'Destination lookup is unavailable right now. You can still type a city name.' });
    }
  }, 220);

  destInput.addEventListener('input', () => {
    // Typing invalidates a previously picked region or property.
    chosen = { region: '', pids: [] };
    regionInput.value = '';
    destHint.textContent = DEST_HINT;
    runAutocomplete(destInput.value);
  });
  // A pointer event, not `focus`: choose() ends with destInput.focus() to keep
  // the caret in the field, and a focus-triggered reopen made every pick
  // re-offer the suggestion the operator had just accepted. A click on the
  // field is the operator asking again, and fires even when it is already
  // focused.
  destInput.addEventListener('click', () => {
    if (!pop && destInput.value.trim().length >= 2) runAutocomplete(destInput.value);
  });
  destInput.addEventListener('keydown', (e) => {
    if (!pop) {
      if (e.key === 'ArrowDown' && destInput.value.trim().length >= 2) runAutocomplete(destInput.value);
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive(activeIndex + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive(activeIndex - 1);
    } else if (e.key === 'Enter') {
      if (activeIndex >= 0 && items[activeIndex]) {
        e.preventDefault();
        choose(items[activeIndex]);
      }
    } else if (e.key === 'Escape') {
      closePop();
    }
  });
  acWrap.addEventListener('click', (e) => {
    const btn = e.target.closest('.ab-ac-item');
    if (!btn) return;
    choose(items[Number(btn.dataset.index)]);
    destInput.focus();
  });
  document.addEventListener('click', (e) => {
    if (pop && !acWrap.contains(e.target)) closePop();
  });
  closeOnFocusLeave(acWrap, closePop);

  /* --- geolocation --- */
  const geoBtn = $('[data-geolocate]', form);
  if (geoBtn) {
    geoBtn.addEventListener('click', () => {
      if (!navigator.geolocation) {
        errorBox.innerHTML = alertStrip('This browser will not share a location. Type the coordinates instead.', 'warning');
        return;
      }
      geoBtn.disabled = true;
      $('span', geoBtn).textContent = 'Locating…';
      navigator.geolocation.getCurrentPosition(
        (pos) => {
          $('#f-lat', form).value = pos.coords.latitude.toFixed(4);
          $('#f-lng', form).value = pos.coords.longitude.toFixed(4);
          if (!$('#f-radius', form).value) $('#f-radius', form).value = '15';
          geoBtn.disabled = false;
          $('span', geoBtn).textContent = 'Use my location';
          ['f-lat', 'f-lng', 'f-radius'].forEach((id) => setFieldError(id, ''));
          paintOverride();
          errorBox.innerHTML = alertStrip(`The search covers ${$('#f-radius', form).value} km around you.`, 'success', 'Location set');
        },
        () => {
          geoBtn.disabled = false;
          $('span', geoBtn).textContent = 'Use my location';
          errorBox.innerHTML = alertStrip('The browser refused to share a location. Enter latitude and longitude manually.', 'warning');
        },
        { timeout: 8000 }
      );
    });
  }

  /* --- rooms and guests --- */
  let party = (state.party && state.party.length ? state.party : [{ adults: 2, ages: [] }]).map((r) => ({
    adults: r.adults,
    ages: (r.ages || []).slice(),
  }));
  const partyWrap = $('[data-party]', form);
  const partyBtn = $('[data-party-toggle]', form);
  const partyPop = $('[data-party-pop]', form);
  const paintParty = () => {
    $('[data-party-summary]', form).textContent = partySummary(party);
    partyPop.innerHTML = partyEditorHTML(party);
  };
  const openParty = (open) => {
    partyPop.hidden = !open;
    partyBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
    if (open) {
      paintParty();
      const first = $('select', partyPop);
      if (first) first.focus();
    }
  };
  partyBtn.addEventListener('click', () => openParty(partyPop.hidden));
  partyPop.addEventListener('change', (e) => {
    const sel = e.target.closest('select');
    const roomEl = e.target.closest('[data-room]');
    if (!sel || !roomEl) return;
    const room = party[Number(roomEl.dataset.room)];
    if ('adults' in sel.dataset) room.adults = Number(sel.value);
    else if ('children' in sel.dataset) {
      const n = Number(sel.value);
      room.ages = room.ages.slice(0, n);
      while (room.ages.length < n) room.ages.push(8);
    } else if ('age' in sel.dataset) room.ages[Number(sel.dataset.age)] = Number(sel.value);
    const focusKey = sel.id;
    paintParty();
    const again = focusKey && partyPop.querySelector(`#${focusKey}`);
    if (again) again.focus();
  });
  partyPop.addEventListener('click', (e) => {
    const btn = e.target.closest('button');
    if (!btn) return;
    if ('addRoom' in btn.dataset && party.length < MAX_ROOMS) {
      party.push({ adults: 2, ages: [] });
      paintParty();
      $(`#f-pr${party.length - 1}-a`, partyPop).focus();
    } else if ('removeRoom' in btn.dataset && party.length > 1) {
      const gone = Number(btn.dataset.removeRoom);
      party.splice(gone, 1);
      paintParty();
      $(`#f-pr${Math.min(gone, party.length - 1)}-a`, partyPop).focus();
    } else if ('partyDone' in btn.dataset) {
      openParty(false);
      partyBtn.focus();
    }
  });
  partyPop.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      openParty(false);
      partyBtn.focus();
    }
  });
  // composedPath, not contains(): a click on Add/Remove re-renders the
  // editor, so by the time this runs its target is no longer in the document.
  document.addEventListener('click', (e) => {
    if (!partyPop.hidden && !e.composedPath().includes(partyWrap)) openParty(false);
  });
  closeOnFocusLeave(partyWrap, () => openParty(false));

  const asField = mountActAsField(form);

  /* --- read the form back into a state object --- */
  function read() {
    const pidsRaw = $('#f-pids', form) ? $('#f-pids', form).value : '';
    const pids = csvToList(pidsRaw);
    // Typed ids or a complete set of coordinates are searched instead of the
    // destination, so the search must not carry a destination it does not run.
    const overridden = pids.length > 0 || OVERRIDES.slice(1).every((id) => $(`#${id}`, form).value.trim());
    return {
      ...state,
      dest: overridden ? '' : destInput.value.trim(),
      region: overridden ? '' : regionInput.value.trim(),
      pids: pids.length ? pids : chosen.pids || [],
      lat: $('#f-lat', form) ? $('#f-lat', form).value.trim() : '',
      lng: $('#f-lng', form) ? $('#f-lng', form).value.trim() : '',
      radius: $('#f-radius', form) ? $('#f-radius', form).value.trim() : '',
      checkin: checkinInput.value,
      checkout: checkoutInput.value,
      party: party.map((r) => ({ adults: r.adults, ages: r.ages.slice() })),
      cur: $('#f-cur', form).value,
      nat: $('#f-nat', form).value,
      as: asField ? asField.value() : state.as || '',
      offset: 0,
    };
  }

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    closePop();
    const s = read();
    const v = validateInline();
    if (!v.ok) {
      const field = v.field === 'checkout' ? checkoutInput : checkinInput;
      field.focus();
      return;
    }
    if ((s.lat || s.lng) && !(s.lat && s.lng && s.radius)) {
      const missing = !s.lat ? 'f-lat' : !s.lng ? 'f-lng' : 'f-radius';
      refuse(missing, 'Enter latitude, longitude and a radius between 1 and 200 km.');
      return;
    }
    if (!hasDestination(s)) {
      refuse('f-dest', 'Enter a destination, or search by property id or coordinates below.');
      return;
    }
    const typed = asField ? asField.unresolved() : '';
    if (typed) {
      refuse('f-as', `Pick “${typed}” from the list, or clear this field to search as yourself.`);
      return;
    }
    errorBox.innerHTML = '';
    rememberSearch(s);
    if (onSubmit) onSubmit(s);
  });

  return { read, form, validate: validateInline };
}
