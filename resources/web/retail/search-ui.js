/* Shared pieces of the search screens (home, /search, /hotels/<id>): the
   search parameters and their URL form, the search form with its destination
   autocomplete, and the rate rendering both the result list and the hotel
   detail use. */

import { t, currentLang } from './i18n.js';
import {
  api, esc, icon, fmtNumber, fmtDay, fmtDateTimeZone, fmtMoney, fmtMoneyExact, parseDay, isoDay, nightsBetween, isAbort, localError,
  showFormError, clearFormError,
} from './core.js';
import { offerAddButtonHTML } from './offer-store.js';
import { bedOption, bedRateKey } from './bed-choice.js';
import { rateTaxesHTML } from './taxes.js';
import { CHANGE_PARAM } from './change-mode.js';

// The server's vocabularies (model.BoardTypes and the three refundability
// values); retail_web_test.go pins the board.* / refund.* keys against them.
export const BOARDS = ['RO', 'BB', 'HB', 'FB', 'AI'];
export const REFUNDS = ['refundable', 'non_refundable', 'partially_refundable'];
export const SORTS = ['price', 'price_desc', 'stars', 'name', 'distance'];
const SORT_KEYS = { price: 'search.sort.price', price_desc: 'search.sort.priceDesc', stars: 'search.sort.stars', name: 'search.sort.name', distance: 'search.sort.distance' };
// A hotel search's distance limits in metres (0 = any), and the widest map box the server takes.
export const DISTANCES = [450, 1000, 2000, 5000];
export const MAX_BBOX_SPAN = 5;
const MAX_PER_ROOM = 8;
const MAX_ROOMS = 8;
const MAX_CHILDREN = 6;
const MAX_CHILD_AGE = 17;

export const boardLabel = (code) => t('board.' + code);
export const refundLabel = (v) => t('refund.' + v);

/* Refundability (Expedia certification AP2): three states, each its own
   pill. Non-refundable is red, refundable green with the free-cancellation
   shield, partially refundable amber with its own icon -- never the
   free-cancellation one, since some of its price is never refunded. */
const REFUND_PILL = {
  refundable: ['success', 'free-cancellation'],
  partially_refundable: ['warning', 'partially-refundable'],
  non_refundable: ['danger', 'non-refundable'],
};

/** The pill of a refundability value (anything unknown reads as partial: not free, not "no refund"). */
export function refundPillHTML(refundability) {
  const v = REFUND_PILL[refundability] ? refundability : 'partially_refundable';
  const [tone, ic] = REFUND_PILL[v];
  return `<span class="r-pill r-pill--${tone}" data-refund="${esc(v)}">${icon(ic, 'r-i--sm')}${esc(refundLabel(v))}</span>`;
}

/**
 * The line under a refundability pill, '' for none. "Free cancellation until"
 * only for a deadline still ahead; a passed one says it ended. A partially
 * refundable rate with no free window (deadline_known, no deadline) says so,
 * instead of reading as free. unknownKey: the i18n key when the terms are not
 * known yet (search: at booking; checkout: confirmed by the hotel). hasSteps:
 * a cancellation schedule is listed below, whose steps replace that line.
 */
export function cancelLineText(refundability, deadline, deadlineKnown, unknownKey = 'rate.termsAtBooking', now = Date.now(), hasSteps = false) {
  if (refundability === 'non_refundable') return '';
  if (deadline) {
    const when = fmtDateTimeZone(deadline);
    return new Date(deadline).getTime() > now ? t('rate.freeUntil', { when }) : t('rate.freeEnded', { when });
  }
  if (!deadlineKnown) return t(unknownKey);
  return refundability === 'partially_refundable' && !hasSteps ? t('rate.partialNoFree') : '';
}

/**
 * The steps of a cancellation schedule worth listing (contract §4.13
 * "Cancellation schedule"): none when the terms are not known yet (absent),
 * never charge ([]), or are a non-refundable rate's one full charge from
 * booking, which its pill already says.
 */
export function scheduleSteps(schedule, refundability) {
  const steps = Array.isArray(schedule) ? schedule : [];
  if (refundability === 'non_refundable' && steps.length === 1 && !steps[0].from && steps[0].full) return [];
  return steps;
}

/**
 * A cancellation schedule under a refundability pill, '' for no steps. A step
 * reads "From <when>: USD 138 charged", "(full price)" added when the whole
 * price is charged; a step already in force reads `nowKey` ("From booking:");
 * the first step reads "After that:" when it starts exactly where the
 * free-cancellation line above it ends (`deadline`), so that date is not
 * repeated. The amount is on the sale price (`sale_penalty`), the screen's
 * headline price. `net` adds the agency's own figure (`penalty`) where the
 * screen shows the net price too and it differs: true always, 'toggle' behind
 * the page's [data-net] switch (hidden unless `netOn`), labelled `netKey`. `limit` lists that
 * many steps and folds the rest into a disclosure (only when 2+ would fold).
 */
export function cancelScheduleHTML(steps, { currency, deadline = null, net = false, netOn = false, netKey = 'sched.yourPrice', limit = 0, nowKey = 'sched.fromBooking', now = Date.now() } = {}) {
  if (!steps.length) return '';
  const freeEnds = deadline && new Date(deadline).getTime() > now ? new Date(deadline).getTime() : null;
  const item = (s, i) => {
    const amount = fmtMoneyExact(s.sale_penalty, currency);
    let text;
    if (!s.from) text = t(nowKey, { amount });
    else if (i === 0 && freeEnds !== null && new Date(s.from).getTime() === freeEnds) text = t('sched.afterThat', { amount });
    else text = t('sched.from', { when: fmtDateTimeZone(s.from), amount });
    if (s.full) text += ` ${t('sched.fullPrice')}`;
    const own = net && Math.abs(Number(s.penalty) - Number(s.sale_penalty)) >= 0.005
      ? ` <span class="r-sched-net"${net === 'toggle' ? ` data-net${netOn ? '' : ' hidden'}` : ''}>· ${
        esc(t(netKey, { amount: fmtMoneyExact(s.penalty, currency) }))}</span>` : '';
    return `<li data-step${s.from ? '' : ' data-step-now'}${s.full ? ' data-step-full' : ''}>${esc(text)}${own}</li>`;
  };
  const shown = limit > 0 && steps.length > limit + 1 ? steps.slice(0, limit) : steps;
  const rest = steps.slice(shown.length);
  return `<ul class="r-sched r-num" data-schedule aria-label="${esc(t('sched.label'))}">${shown.map(item).join('')}</ul>${rest.length
    ? `<details class="r-sched-more"><summary>${esc(t('sched.showAll', { n: steps.length }))}</summary>
      <ul class="r-sched r-num">${rest.map((s, j) => item(s, shown.length + j)).join('')}</ul></details>` : ''}`;
}
export const sortLabel = (v) => t(SORT_KEYS[v] || SORT_KEYS.price);

/** "450 m" / "1.2 km". */
export function distanceText(m) {
  return m < 1000 ? t('distance.m', { n: fmtNumber(m, 0) }) : t('distance.km', { n: fmtNumber(Math.round(m / 100) / 10, 1) });
}

/** The map box of a URL value "south,west,north,east", or null. */
export function parseBox(v) {
  const a = String(v || '').split(',').map(Number);
  if (a.length !== 4 || a.some((x) => !Number.isFinite(x))) return null;
  const [s, w, n, e] = a;
  return s < n && w < e && s >= -90 && n <= 90 && w >= -180 && e <= 180 ? [s, w, n, e] : null;
}

// ---------------------------------------------------------------------------
// Parameters <-> URL
// ---------------------------------------------------------------------------

function addDays(d, n) { const x = new Date(d); x.setDate(x.getDate() + n); return x; }
export function todayISO() { return isoDay(new Date()); }

const clampInt = (v, lo, hi, def) => {
  const n = parseInt(v, 10);
  return Number.isFinite(n) && n >= lo && n <= hi ? n : def;
};
const list = (v, allowed) => String(v || '').split(',').filter((x) => allowed.includes(x));

// ---------------------------------------------------------------------------
// The party: one entry per requested room, {adults, ages}
// ---------------------------------------------------------------------------

/** The party of a URL: the per-room form `p=2-8,1|1` (rooms separated by "|",
    adults then "-" and the children's ages), else `a` adults in each of `r`
    rooms -- the form every older link uses. */
export function parseParty(perRoom, a, r) {
  const raw = String(perRoom || '').trim();
  if (raw) {
    const party = raw.split('|').slice(0, MAX_ROOMS).map((part) => {
      const [adults, ages] = part.split('-');
      return {
        adults: clampInt(adults, 1, MAX_PER_ROOM, 2),
        ages: String(ages || '').split(',').filter((x) => x.trim() !== '').slice(0, MAX_CHILDREN)
          .map((x) => clampInt(x, 0, MAX_CHILD_AGE, 0)),
      };
    });
    if (party.length) return party;
  }
  const adults = clampInt(a, 1, MAX_PER_ROOM, 2);
  return Array.from({ length: clampInt(r, 1, MAX_ROOMS, 1) }, () => ({ adults, ages: [] }));
}

/** True when every room has the same adults and nobody is a child: the party
    `a`/`r` alone describe. */
export function uniformParty(party) {
  return party.every((x) => x.adults === party[0].adults && !x.ages.length);
}

/** The `p` URL value of a party. */
export function partyParam(party) {
  return party.map((x) => String(x.adults) + (x.ages.length ? `-${x.ages.join(',')}` : '')).join('|');
}

const countText = (n, one, many) => t(n === 1 ? one : many, { n });

/** "2 rooms · 3 adults · 1 child" */
export function partyText(party) {
  const adults = party.reduce((n, x) => n + x.adults, 0);
  const kids = party.reduce((n, x) => n + x.ages.length, 0);
  return [countText(party.length, 'party.room1', 'party.roomsN'), countText(adults, 'party.adult1', 'party.adultsN')]
    .concat(kids ? [countText(kids, 'party.child1', 'party.childrenN')] : []).join(' · ');
}

/** The party button's summary: "1 room · 2 adults · 2 children (9, 4)". Every
    child's age is listed (age 0 reads "Under 1"), rooms together, so the
    children are never hidden behind an ellipsis; the button wraps instead. */
export function partySummaryText(party) {
  // A no-break space keeps "2 children" and "Under 1" whole: a wrapped line
  // breaks only between the parts or between two ages.
  const nb = (text) => text.replace(/ /g, '\u00a0');
  const ages = party.flatMap((x) => x.ages);
  const parts = partyText(party).split(' · ').map(nb);
  if (ages.length) parts[parts.length - 1] += ` (${ages.map((a) => (Number(a) === 0 ? nb(t('party.underOne')) : String(a))).join(', ')})`;
  return parts.join(' · ');
}

/** "1 adult" / "2 adults". */
export function adultsText(n) { return countText(n, 'party.adult1', 'party.adultsN'); }

/** "2 adults, 1 child (8)" -- one requested room's occupants. */
export function roomGuestsText(room) {
  const ages = room.ages || room.children_ages || [];
  return [countText(room.adults, 'party.adult1', 'party.adultsN')]
    .concat(ages.length ? [`${countText(ages.length, 'party.child1', 'party.childrenN')} (${ages.join(', ')})`] : [])
    .join(', ');
}

/** A server party ({adults, children_ages}) as the UI's ({adults, ages}). */
export const fromServerParty = (occ) => (occ || []).map((x) => ({ adults: x.adults, ages: (x.children_ages || []).slice() }));

/** The search parameters in a URL query string, with the defaults filled in:
    check-in two weeks from today, two nights, two adults in one room. */
export function parseParams(search) {
  const q = new URLSearchParams(search);
  const ciDefault = addDays(new Date(), 14);
  let ci = parseDay(q.get('ci')) ? q.get('ci') : isoDay(ciDefault);
  let co = parseDay(q.get('co')) ? q.get('co') : isoDay(addDays(parseDay(ci), 2));
  if (nightsBetween(ci, co) < 1) co = isoDay(addDays(parseDay(ci), 2));
  const m = Number(q.get('m'));
  const st = Number(q.get('st'));
  const party = parseParty(q.get('p'), q.get('a'), q.get('r'));
  return {
    d: (q.get('d') || '').trim(),
    rid: (q.get('rid') || '').trim(),
    pid: (q.get('pid') || '').trim(),
    ci, co,
    // The party; a and r stay its room-1 adults and room count, the form
    // every link wrote before rooms could differ.
    party,
    a: party[0].adults,
    r: party.length,
    m: Number.isFinite(m) && m >= 0 && m <= 100 ? m : 0,
    b: list(q.get('b'), BOARDS),
    rf: list(q.get('rf'), REFUNDS),
    st: Number.isFinite(st) && st >= 0 && st <= 5 ? st : 0,
    // A named hotel is searched with its neighbourhood, nearest first.
    sort: SORTS.includes(q.get('sort')) ? q.get('sort') : ((q.get('pid') || '').trim() ? 'distance' : 'price'),
    // The map box of "Search this area" ([s, w, n, e] or null) and the view.
    bb: parseBox(q.get('bb')),
    v: q.get('v') === 'map' ? 'map' : '',
    // The guest's nationality (ISO-2). A link that names none, or a code the
    // form cannot offer, gets the agency's country; '' (an agency without
    // one) sends no nationality.
    n: linkNationality(q.get('n')),
    // Change mode (F4): the id of the booking this search replaces, or
    // api:<itinerary_id> for an API booking. It rides along every search link
    // and form so Book leads to the change checkout; it is not part of the
    // search itself (runKey leaves it out).
    change: CHANGE_PARAM.test(q.get('change') || '') ? q.get('change') : '',
  };
}

/** True when the query string names something to search for. */
export function hasTarget(p) { return !!(p.d || p.rid || p.pid || p.bb); }

/** The parameters as a query string (no leading "?"); defaults are left out
    so a shared link stays short. */
export function toQuery(p) {
  const q = new URLSearchParams();
  if (p.d) q.set('d', p.d);
  if (p.rid) q.set('rid', p.rid);
  if (p.pid) q.set('pid', p.pid);
  q.set('ci', p.ci);
  q.set('co', p.co);
  const party = p.party || parseParty('', p.a, p.r);
  q.set('a', String(party[0].adults));
  q.set('r', String(party.length));
  if (!uniformParty(party)) q.set('p', partyParam(party));
  if (p.m) q.set('m', String(p.m));
  if (p.b.length) q.set('b', p.b.join(','));
  if (p.rf.length) q.set('rf', p.rf.join(','));
  if (p.st) q.set('st', String(p.st));
  if (p.sort && p.sort !== (p.pid ? 'distance' : 'price')) q.set('sort', p.sort);
  if (p.bb) q.set('bb', p.bb.join(','));
  if (p.v === 'map') q.set('v', 'map');
  if (p.n) q.set('n', p.n);
  if (p.change) q.set('change', String(p.change));
  return q.toString();
}

/** POST /retail/v1/searches body. A picked region or hotel is sent by id;
    a picked city or free text by name. */
export function requestBody(p) {
  const party = p.party || parseParty('', p.a, p.r);
  const body = { checkin: p.ci, checkout: p.co, markup_percent: p.m, sort: p.sort };
  // Identical rooms of adults only are the request they always were; any
  // other party names every room (occupancies).
  if (uniformParty(party)) {
    body.adults = party[0].adults;
    body.rooms = party.length;
  } else {
    body.occupancies = party.map((x) => (x.ages.length ? { adults: x.adults, children_ages: x.ages.slice() } : { adults: x.adults }));
  }
  if (p.pid) body.property_id = p.pid;
  else if (p.rid) body.region_id = p.rid;
  else if (p.d) body.destination = p.d;
  // Only the results screen asks for a hotel's neighbourhood (p.near); the hotel page searches the one hotel.
  if (p.pid && p.near) body.nearby = true;
  if (p.bb) body.bbox = { south: p.bb[0], west: p.bb[1], north: p.bb[2], east: p.bb[3] };
  if (p.b.length) body.board_types = p.b;
  if (p.rf.length) body.refundability = p.rf;
  if (p.st) body.star_min = p.st;
  if (p.n) body.nationality = p.n;
  return body;
}

/** "1 night" / "3 nights". */
export function nightsText(n) {
  return n === 1 ? t('search.night', { n }) : t('search.nights', { n });
}

/** "Dubai · 19.10.2026 – 21.10.2026 · 2 nights · 1 room · 2 adults" */
export function summaryText(p, label) {
  const n = nightsBetween(p.ci, p.co);
  return [label || (p.bb ? t('map.area') : p.d), `${fmtDay(p.ci)} – ${fmtDay(p.co)}`, nightsText(n),
    partySummaryText(p.party || parseParty('', p.a, p.r)),
    p.n && p.n !== defaultNationality ? t('search.nationalityOf', { name: countryName(p.n) }) : ''].filter(Boolean).join(' · ');
}

// ---------------------------------------------------------------------------
// Recent searches (this browser only): the home screen offers them again.
// ---------------------------------------------------------------------------

const RECENT_KEY = 'retail.recentSearches';
const RECENT_MAX = 4;

/** Remembers a search; the same place searched again moves to the top. */
export function rememberSearch(p) {
  if (!p || (!p.d && !p.pid && !p.rid)) return;
  const place = (x) => x.pid || x.rid || String(x.d || '').toLowerCase();
  try {
    const old = JSON.parse(localStorage.getItem(RECENT_KEY) || '[]');
    const q = toQuery({ ...p, change: '', v: '', bb: null });
    const next = [q, ...old.filter((x) => place(parseParams(x)) !== place(p))].slice(0, RECENT_MAX);
    localStorage.setItem(RECENT_KEY, JSON.stringify(next));
  } catch { /* storage blocked: nothing to offer later */ }
}

/** The remembered searches whose check-in is not past, newest first. */
export function recentSearches() {
  try {
    const today = todayISO();
    return JSON.parse(localStorage.getItem(RECENT_KEY) || '[]').map((q) => parseParams(q))
      .filter((p) => (p.d || p.pid || p.rid) && p.ci >= today);
  } catch { return []; }
}

// ---------------------------------------------------------------------------
// Guest nationality
// ---------------------------------------------------------------------------

// The agency's point-of-sale country (GET /retail/v1/me), the nationality a
// search starts with; '' when the agency chain has none.
let defaultNationality = '';

/** Sets the nationality a search starts with (the signed-in agency's country). */
export function setDefaultNationality(code) {
  defaultNationality = /^[A-Za-z]{2}$/.test(code || '') ? code.toUpperCase() : '';
}

// ISO 3166-1 alpha-2 codes offered as the guest's nationality. Names come from
// the browser's Intl data in the agent's language, so no name list ships.
const NATIONALITY_CODES = (
  'AD AE AF AG AI AL AM AO AR AT AU AW AZ BA BB BD BE BF BG BH BI BJ BM BN BO BR BS BT BW BY BZ ' +
  'CA CD CF CG CH CI CL CM CN CO CR CU CV CY CZ DE DJ DK DM DO DZ EC EE EG ER ES ET FI FJ FM FR ' +
  'GA GB GD GE GH GM GN GQ GR GT GW GY HK HN HR HT HU ID IE IL IN IQ IR IS IT JM JO JP KE KG KH ' +
  'KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MG MH MK ML MM MN MO MR ' +
  'MT MU MV MW MX MY MZ NA NE NG NI NL NO NP NR NZ OM PA PE PG PH PK PL PS PT PW PY QA RO RS RU ' +
  'RW SA SB SC SD SE SG SI SK SL SM SN SO SR SS ST SV SY SZ TD TG TH TJ TL TM TN TO TR TT TV TW ' +
  'TZ UA UG US UY UZ VA VC VE VN VU WS XK YE ZA ZM ZW'
).split(' ');

/** A country's name in the agent's language; the code itself if unknown. */
export function countryName(code) {
  try {
    return new Intl.DisplayNames([currentLang()], { type: 'region' }).of(code) || code;
  } catch {
    return code;
  }
}

/** The search form's nationality choices, in list order: "Not specified"
    ('') first for an agency without a country, then every country named and
    sorted in the agent's language. The agency's own country is offered even
    if the list lacks it; a code only a link named is not. */
function nationalityChoices(selected) {
  const keepUnknown = !!selected && selected === defaultNationality;
  const lang = currentLang();
  const codes = keepUnknown && !NATIONALITY_CODES.includes(selected) ? [selected, ...NATIONALITY_CODES] : NATIONALITY_CODES;
  const countries = codes.map((code) => ({ code, name: countryName(code) }))
    .sort((a, b) => a.name.localeCompare(b.name, lang));
  return defaultNationality ? countries : [{ code: '', name: t('search.nationalityDefault') }, ...countries];
}

/** The value a list of choices settles on for `selected`: itself when
    offered, else the first choice (what a native select would show). */
function settledNationality(choices, selected) {
  return choices.some((c) => c.code === selected) ? selected : choices[0].code;
}

// The vendored flags (web/retail/flags/, flag-icons): one SVG per code of
// NATIONALITY_CODES, each fetched only when it is shown. Most are under 1 KB
// but a few with a coat of arms are 40 to 180 KB, so the open list sets a
// row's src only once the row scrolls into the list's view (wireNationality),
// not with loading="lazy", whose margin would fetch some 75 flags (600 KB) the
// moment the list opens. Any other code, and "Not specified", shows the globe.
const FLAGS = new Set(NATIONALITY_CODES);

/** A country's flag, or the globe when no flag ships for it. `deferred`: the
    URL waits in data-src for the list to set it. */
function flagHTML(code, { deferred = false } = {}) {
  if (!FLAGS.has(code)) return icon('globe', 'r-flag r-flag--globe');
  const url = `/retail/flags/${esc(code.toLowerCase())}.svg`;
  return `<img class="r-flag" ${deferred ? 'data-src' : 'src'}="${url}" alt="" width="20" height="15" decoding="async">`;
}

/** Folds a name or a query for matching: lower case in the agent's language,
    no diacritics, the dotless i as i ("tur" finds Türkiye, "ist" İstanbul). */
function foldName(s) {
  return String(s).toLocaleLowerCase(currentLang()).normalize('NFD').replace(/\p{M}/gu, '').replace(/ı/g, 'i');
}

/** The choices matching a query by name or ISO code, best first: the exact
    code, then names that start with it, then names with a word that starts
    with it, then codes that start with it, then names containing it. */
function matchNationalities(choices, query) {
  const q = foldName(query.trim());
  if (!q) return choices;
  const rank = (c) => {
    const code = c.code.toLowerCase();
    const name = foldName(c.name);
    if (code && code === q) return 0;
    if (name.startsWith(q)) return 1;
    if (name.split(/[\s\-'(),.&]+/).some((w) => w.startsWith(q))) return 2;
    if (code && code.startsWith(q)) return 3;
    if (name.includes(q)) return 4;
    return -1;
  };
  return choices.map((c, i) => ({ c, r: rank(c), i })).filter((x) => x.r >= 0)
    .sort((a, b) => a.r - b.r || a.i - b.i).map((x) => x.c);
}

/** A link's nationality: its own code when the form's select can offer it,
    else the agency's ('' when it has none). The search sends what the form
    shows, and a code the list lacks never leaves the select on its first
    country, which the next search would then send. */
function linkNationality(raw) {
  const n = /^[A-Za-z]{2}$/.test(raw || '') ? raw.toUpperCase() : '';
  return n && (n === defaultNationality || NATIONALITY_CODES.includes(n)) ? n : defaultNationality;
}

/** The same country list as <option>s, named and sorted in the agent's
    language, for any country <select> of the SPA (the search's nationality,
    an agency's point-of-sale country). A `selected` code the list does not
    carry is kept as an extra option unless `keepUnknown` is false (a code
    from the URL). No empty option: callers add their own. */
export function countryOptions(selected, { keepUnknown = true } = {}) {
  const lang = currentLang();
  const codes = keepUnknown && selected && !NATIONALITY_CODES.includes(selected) ? [selected, ...NATIONALITY_CODES] : NATIONALITY_CODES;
  return codes.map((c) => [c, countryName(c)])
    .sort((a, b) => a[1].localeCompare(b[1], lang))
    .map(([c, name]) => `<option value="${esc(c)}"${c === selected ? ' selected' : ''}>${esc(name)}</option>`)
    .join('');
}

// ---------------------------------------------------------------------------
// The "show my net price" preference
// ---------------------------------------------------------------------------

const NET_KEY = 'retail.showNet';

export function showNet() {
  try {
    const v = localStorage.getItem(NET_KEY);
    return v === null ? true : v === '1';
  } catch { return true; }
}

export function setShowNet(on) {
  try { localStorage.setItem(NET_KEY, on ? '1' : '0'); } catch { /* storage blocked: the toggle still works for this page */ }
}

// ---------------------------------------------------------------------------
// The search form
// ---------------------------------------------------------------------------

let formSeq = 0;

/** The search form. `property` fixes the hotel (the detail screen's "search
    dates for this hotel"): no destination field, the hotel's own id. The
    first row is all most searches need -- where, when, who and the guest's
    nationality, then Search (an icon-only button on a desktop row). "More
    options" on the line below folds everything else (markup, filters, sort). */
export function searchFormHTML(p, { property = null, compact = false } = {}) {
  const id = `sf${++formSeq}`;
  const chips = (name, values, chosen, label) => values.map((v) => `<label class="r-chip">
      <input type="checkbox" name="${name}" value="${esc(v)}"${chosen.includes(v) ? ' checked' : ''}><span>${esc(label(v))}</span></label>`).join('');
  const starOpts = [0, 1, 2, 3, 4, 5].map((v) =>
    `<option value="${v}"${v === p.st ? ' selected' : ''}>${esc(v ? t('search.starsMin', { n: v }) : t('search.starsAny'))}</option>`).join('');
  const sortOpts = SORTS.filter((v) => v !== 'distance').map((v) => `<option value="${v}"${v === p.sort ? ' selected' : ''}>${esc(sortLabel(v))}</option>`).join('');
  const moreOpen = p.m || p.b.length || p.rf.length || p.st || (p.sort && p.sort !== 'price' && p.sort !== 'distance');
  const moreCount = (p.m ? 1 : 0) + p.b.length + p.rf.length + (p.st ? 1 : 0);
  const nat = p.n || '';
  const natChoices = nationalityChoices(nat);
  const natValue = settledNationality(natChoices, nat);
  // On a desktop row the button shows only its icon; the text stays its
  // accessible name (visually hidden in app.css) and its tooltip.
  const submitText = property ? t('search.submitHotel') : t('search.submit');

  const dest = property ? '' : `
    <div class="r-field r-sf-dest">
      <label for="${id}-d">${esc(t('search.destination'))}</label>
      <div class="r-combo">
        ${icon('map-pin', 'r-combo-icon')}
        <input class="r-input r-combo-input" id="${id}-d" name="destination" value="${esc(p.d)}" autocomplete="off"
          spellcheck="false" placeholder="${esc(t('search.destinationPlaceholder'))}" role="combobox" aria-autocomplete="list"
          aria-expanded="false" aria-controls="${id}-list" data-rid="${esc(p.rid)}" data-pid="${esc(p.pid)}">
        <ul class="r-combo-list" id="${id}-list" role="listbox" aria-label="${esc(t('search.suggestions'))}" hidden></ul>
      </div>
    </div>`;

  return `<form class="r-card r-form r-sf${compact ? ' r-sf--compact' : ''}${property ? ' r-sf--hotel' : ''}" novalidate data-search-form
      data-party="${esc(partyParam(p.party || parseParty('', p.a, p.r)))}"
      ${property ? `data-property="${esc(property.id)}" data-property-name="${esc(property.name)}"` : ''}${
      p.change ? ` data-change="${esc(p.change)}"` : ''}>
    <div data-error></div>
    <div class="r-sf-grid">
      ${dest}
      <div class="r-field r-sf-dates" data-dates>
        <span class="r-field-label" id="${id}-dl">${esc(t('search.dates'))}</span>
        <input type="hidden" name="ci" value="${esc(p.ci)}">
        <input type="hidden" name="co" value="${esc(p.co)}">
        <button type="button" class="r-input r-dates-btn" id="${id}-db" aria-expanded="false" aria-controls="${id}-cal"
          aria-labelledby="${id}-dl ${id}-db" data-dates-toggle>
          ${icon('calendar')}
          <span class="r-dates-part"><small>${esc(t('search.checkin'))}</small><strong class="r-num" data-ci-text></strong></span>
          <span class="r-dates-sep" aria-hidden="true"></span>
          <span class="r-dates-part"><small>${esc(t('search.checkout'))}</small><strong class="r-num" data-co-text></strong></span>
          <span class="r-dates-nights r-num" data-stay aria-live="polite"></span>
        </button>
        <div class="r-cal-pop" id="${id}-cal" role="dialog" aria-label="${esc(t('search.dates'))}" hidden data-cal></div>
      </div>
      <div class="r-field r-party-field" data-party>
        <span class="r-field-label" id="${id}-pl">${esc(t('party.label'))}</span>
        <button type="button" class="r-input r-party-btn" id="${id}-pb" aria-expanded="false" aria-controls="${id}-pp"
          aria-labelledby="${id}-pl ${id}-pb" data-party-toggle>${icon('users')}<span data-party-summary>${esc(partySummaryText(p.party || parseParty('', p.a, p.r)))}</span></button>
        <div class="r-party-pop" id="${id}-pp" role="group" aria-labelledby="${id}-pl" hidden data-party-pop></div>
      </div>
      <div class="r-field r-sf-nat" data-nat>
        <label for="${id}-n" id="${id}-nl">${esc(t('search.nationality'))}</label>
        <input type="hidden" name="nationality" value="${esc(natValue)}">
        <button type="button" class="r-input r-nat-btn" id="${id}-n" aria-haspopup="listbox" aria-expanded="false"
          aria-controls="${id}-np" aria-labelledby="${id}-nl ${id}-n" data-nat-toggle>${natButtonInner(natChoices, natValue)}</button>
        <div class="r-nat-pop" id="${id}-np" hidden data-nat-pop>
          <div class="r-nat-find">
            ${icon('search', 'r-nat-find-icon')}
            <input class="r-input r-nat-search" type="text" id="${id}-nq" autocomplete="off" spellcheck="false"
              role="combobox" aria-autocomplete="list" aria-expanded="true" aria-controls="${id}-nlist"
              aria-label="${esc(t('search.nationalitySearch'))}" placeholder="${esc(t('search.nationalitySearch'))}" data-nat-query>
          </div>
          <ul class="r-nat-list" id="${id}-nlist" role="listbox" aria-labelledby="${id}-nl" data-nat-list></ul>
        </div>
      </div>
      <div class="r-sf-go">
        <button type="submit" class="r-btn r-btn--accent r-btn--lg" title="${esc(submitText)}">${icon('search')}<span>${esc(submitText)}</span></button>
      </div>
    </div>
    <details class="r-sf-more"${moreOpen ? ' open' : ''}>
      <summary>${icon('sliders')}<span>${esc(t('search.moreOptions'))}</span>${moreCount ? `<span class="r-badge r-num">${moreCount}</span>` : ''}</summary>
      <div class="r-sf-more-body">
        <div class="r-field">
          <label for="${id}-m">${esc(t('search.markup'))}</label>
          <input class="r-input" type="number" inputmode="decimal" id="${id}-m" name="markup_percent"
            min="0" max="100" step="0.5" value="${esc(String(p.m))}" aria-describedby="${id}-mh">
          <p class="r-hint" id="${id}-mh">${esc(t('search.markupHint'))}</p>
        </div>
        <div class="r-field"><label for="${id}-st">${esc(t('search.minStars'))}</label>
          <select class="r-input" id="${id}-st" name="star_min">${starOpts}</select></div>
        <div class="r-field"><label for="${id}-sort">${esc(t('search.sort'))}</label>
          <select class="r-input" id="${id}-sort" name="sort">${sortOpts}</select></div>
        <fieldset class="r-chipset r-sf-wide"><legend>${esc(t('search.board'))}</legend>${chips('board', BOARDS, p.b, boardLabel)}</fieldset>
        <fieldset class="r-chipset r-sf-wide"><legend>${esc(t('search.refundability'))}</legend>${chips('refund', REFUNDS, p.rf, refundLabel)}</fieldset>
      </div>
    </details>
  </form>`;
}

// ---------------------------------------------------------------------------
// The stay calendar: two months side by side (one on a phone), check-in then
// check-out. Month and weekday names come from the dictionaries; every date
// the agent reads is dd.mm.yyyy.
// ---------------------------------------------------------------------------

const MAX_AHEAD_MONTHS = 18;

function monthStart(d) { return new Date(d.getFullYear(), d.getMonth(), 1); }
function addMonths(d, n) { return new Date(d.getFullYear(), d.getMonth() + n, 1); }

function monthHTML(first, ci, co, hover, today) {
  const lead = (first.getDay() + 6) % 7; // Monday first
  const days = new Date(first.getFullYear(), first.getMonth() + 1, 0).getDate();
  const end = co || (ci && hover && hover > ci ? hover : '');
  const cells = [];
  for (let i = 0; i < lead; i++) cells.push('<span class="r-cal-day is-blank" aria-hidden="true"></span>');
  for (let n = 1; n <= days; n++) {
    const iso = isoDay(new Date(first.getFullYear(), first.getMonth(), n));
    const past = iso < today;
    const cls = ['r-cal-day'];
    if (iso === today) cls.push('is-today');
    if (iso === ci) cls.push('is-start');
    if (iso === end) cls.push('is-end');
    if (ci && end && iso > ci && iso < end) cls.push('is-in');
    cells.push(`<button type="button" class="${cls.join(' ')}" data-day="${iso}"${past ? ' disabled' : ''}
      aria-label="${esc(fmtDay(iso))}"${iso === ci || iso === co ? ' aria-pressed="true"' : ''}>${n}</button>`);
  }
  const wd = [1, 2, 3, 4, 5, 6, 7].map((i) => `<span>${esc(t(`cal.wd${i}`))}</span>`).join('');
  return `<div class="r-cal-month">
    <p class="r-cal-title">${esc(t(`cal.m${first.getMonth() + 1}`))} ${first.getFullYear()}</p>
    <div class="r-cal-wd" aria-hidden="true">${wd}</div>
    <div class="r-cal-grid">${cells.join('')}</div>
  </div>`;
}

function wireDates(form, onChange) {
  const wrap = form.querySelector('[data-dates]');
  const btn = wrap.querySelector('[data-dates-toggle]');
  const pop = wrap.querySelector('[data-cal]');
  const ci = form.elements.ci;
  const co = form.elements.co;
  const today = todayISO();
  let view = monthStart(parseDay(ci.value) || new Date());
  let picking = false; // true after a check-in click, until the check-out
  let hover = '';

  const paint = () => {
    const min = monthStart(new Date());
    const max = addMonths(min, MAX_AHEAD_MONTHS);
    pop.innerHTML = `<div class="r-cal-head">
        <button type="button" class="r-iconbtn" data-cal-nav="-1" aria-label="${esc(t('cal.prev'))}"${view <= min ? ' disabled' : ''}>${icon('chevron-left')}</button>
        <p class="r-cal-hint">${esc(picking ? t('cal.pickCheckout') : t('cal.pickCheckin'))}</p>
        <button type="button" class="r-iconbtn" data-cal-nav="1" aria-label="${esc(t('cal.next'))}"${view >= max ? ' disabled' : ''}>${icon('chevron-right')}</button>
      </div>
      <div class="r-cal-months">${monthHTML(view, ci.value, picking ? '' : co.value, hover, today)}${
        monthHTML(addMonths(view, 1), ci.value, picking ? '' : co.value, hover, today)}</div>`;
  };
  const open = (on) => {
    pop.hidden = !on;
    btn.setAttribute('aria-expanded', String(on));
    if (on) {
      picking = false;
      view = monthStart(parseDay(ci.value) || new Date());
      paint();
      (pop.querySelector('.r-cal-day.is-start') || pop.querySelector('.r-cal-day:not(:disabled)'))?.focus();
    } else if (picking) {
      // Closed between the two clicks: keep the stay one night long.
      const d = parseDay(ci.value); d.setDate(d.getDate() + 1); co.value = isoDay(d);
      picking = false;
      onChange();
    }
  };
  btn.addEventListener('click', () => open(pop.hidden));
  pop.addEventListener('click', (e) => {
    const nav = e.target.closest('[data-cal-nav]');
    if (nav) { view = addMonths(view, Number(nav.dataset.calNav)); paint(); return; }
    const day = e.target.closest('[data-day]');
    if (!day || day.disabled) return;
    const iso = day.dataset.day;
    if (!picking || iso <= ci.value) {
      ci.value = iso; co.value = ''; picking = true; hover = '';
      onChange();
      paint();
      pop.querySelector(`[data-day="${iso}"]`)?.focus();
      return;
    }
    co.value = iso;
    picking = false;
    onChange();
    open(false);
    btn.focus();
  });
  pop.addEventListener('mouseover', (e) => {
    const day = e.target.closest('[data-day]');
    if (!picking || !day || day.dataset.day === hover) return;
    hover = day.dataset.day;
    pop.querySelectorAll('[data-day]').forEach((b) => {
      const v = b.dataset.day;
      b.classList.toggle('is-in', v > ci.value && v < hover);
      b.classList.toggle('is-end', v === hover && v > ci.value);
    });
  });
  pop.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); open(false); btn.focus(); return; }
    const day = e.target.closest('[data-day]');
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }[e.key];
    if (!day || !step) return;
    e.preventDefault();
    const d = parseDay(day.dataset.day); d.setDate(d.getDate() + step);
    const iso = isoDay(d);
    if (iso < today) return;
    let next = pop.querySelector(`[data-day="${iso}"]`);
    if (!next) { view = addMonths(view, step > 0 ? 1 : -1); paint(); next = pop.querySelector(`[data-day="${iso}"]`); }
    next?.focus();
  });
  document.addEventListener('click', (e) => {
    if (!pop.hidden && !e.composedPath().includes(wrap)) open(false);
  });
}

/** Reads, checks and hands the form's parameters to onSubmit(params). */
export function wireSearchForm(form, onSubmit) {
  const el = form.elements;
  const stay = form.querySelector('[data-stay]');
  const ci = el.ci; const co = el.co;
  // A link without dates (or with past ones) starts at tomorrow for two nights.
  if (!parseDay(ci.value) || ci.value < todayISO()) {
    ci.value = isoDay(addDays(new Date(), 1));
    co.value = isoDay(addDays(new Date(), 3));
  }

  const updateStay = () => {
    const n = nightsBetween(ci.value, co.value);
    form.querySelector('[data-ci-text]').textContent = parseDay(ci.value) ? fmtDay(ci.value) : '—';
    form.querySelector('[data-co-text]').textContent = parseDay(co.value) ? fmtDay(co.value) : '—';
    stay.textContent = n ? nightsText(n) : '';
    form.querySelector('[data-dates-toggle]').classList.toggle('is-bad', !n && !!co.value);
  };
  wireDates(form, updateStay);
  updateStay();

  const dest = form.querySelector('.r-combo-input');
  if (dest) wireAutocomplete(dest);
  const party = wirePartyEditor(form);
  wireNationality(form);

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    clearFormError(form);
    const p = {
      d: dest ? dest.value.trim() : form.dataset.propertyName || '',
      rid: dest ? dest.dataset.rid || '' : '',
      pid: dest ? dest.dataset.pid || '' : form.dataset.property,
      ci: ci.value, co: co.value,
      party: party.map((x) => ({ adults: x.adults, ages: x.ages.slice() })),
      a: party[0].adults, r: party.length,
      m: el.markup_percent.value === '' ? 0 : Number(el.markup_percent.value),
      b: [...form.querySelectorAll('input[name=board]:checked')].map((x) => x.value),
      rf: [...form.querySelectorAll('input[name=refund]:checked')].map((x) => x.value),
      st: Number(el.star_min.value) || 0,
      sort: el.sort.value,
      n: el.nationality.value,
      change: form.dataset.change || '',
    };
    // A named hotel's neighbourhood starts nearest first, whatever the (price-default) form says.
    if (p.pid && p.sort === 'price') p.sort = 'distance';
    if (!p.d && !p.pid) return showFormError(form, localError('search.destinationRequired', 'destination'));
    if (!parseDay(p.ci) || p.ci < todayISO()) return showFormError(form, localError('search.checkinInvalid', 'ci'));
    if (nightsBetween(p.ci, p.co) < 1) return showFormError(form, localError('search.checkoutAfter', 'co'));
    if (!Number.isFinite(p.m) || p.m < 0 || p.m > 100) return showFormError(form, localError('search.markupRange', 'markup_percent'));
    onSubmit(p);
  });
}

/** The rooms-and-guests editor of one room list: per room its adults, its
    children and each child's age. */
function partyEditorHTML(party, id) {
  const opts = (from, to, sel, label = (n) => String(n)) => Array.from({ length: to - from + 1 }, (_, i) => from + i)
    .map((v) => `<option value="${v}"${v === sel ? ' selected' : ''}>${esc(label(v))}</option>`).join('');
  return `<div class="r-party-rooms">${party.map((room, i) => `<div class="r-party-room" data-room="${i}">
      <div class="r-party-room-head"><span class="r-label">${esc(t('party.roomN', { n: i + 1 }))}</span>${party.length > 1
        ? `<button type="button" class="r-link" data-remove-room="${i}" aria-label="${esc(t('party.removeRoomN', { n: i + 1 }))}">${
          icon('x', 'r-i--sm')}<span>${esc(t('party.remove'))}</span></button>` : ''}</div>
      <div class="r-party-grid">
        <div class="r-field"><label for="${id}-r${i}a">${esc(t('party.adults'))}</label>
          <select class="r-input" id="${id}-r${i}a" data-adults>${opts(1, MAX_PER_ROOM, room.adults)}</select></div>
        <div class="r-field"><label for="${id}-r${i}c">${esc(t('party.children'))}</label>
          <select class="r-input" id="${id}-r${i}c" data-children>${opts(0, MAX_CHILDREN, room.ages.length)}</select></div>
        ${room.ages.map((age, j) => `<div class="r-field"><label for="${id}-r${i}k${j}">${esc(t('party.childAge', { n: j + 1 }))}</label>
          <select class="r-input" id="${id}-r${i}k${j}" data-age="${j}">${opts(0, MAX_CHILD_AGE, age, (n) => (n === 0 ? t('party.underOne') : String(n)))}</select></div>`).join('')}
      </div>
    </div>`).join('')}</div>
    <div class="r-party-foot">
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-add-room${party.length >= MAX_ROOMS ? ' disabled' : ''}>${
        icon('plus', 'r-i--sm')}<span>${esc(t('party.addRoom'))}</span></button>
      <button type="button" class="r-btn r-btn--primary r-btn--sm" data-party-done>${esc(t('party.done'))}</button>
    </div>`;
}

/** Wires a search form's rooms-and-guests editor; returns the live party array. */
/** The closed nationality control: the flag (the globe for "Not specified"),
    the name (ellipsized) and the ISO code, then a chevron. */
function natButtonInner(choices, code) {
  const c = choices.find((x) => x.code === code) || choices[0];
  return `${flagHTML(c.code)}<span class="r-nat-name">${esc(c.name)}</span>${
    c.code ? `<span class="r-nat-code">${esc(c.code)}</span>` : ''}${icon('chevron-down', 'r-nat-chev')}`;
}

/** The nationality picker: a button opening a popover with a search field
    (a combobox) over the list of countries (its listbox), the same ARIA and
    keys as the destination suggestions. The value lives in the hidden input
    `nationality`, so the form reads it exactly as it read the select. With no
    query the agency's own country and the current choice lead the list. */
function wireNationality(form) {
  const wrap = form.querySelector('[data-nat]');
  if (!wrap) return;
  const btn = wrap.querySelector('[data-nat-toggle]');
  const pop = wrap.querySelector('[data-nat-pop]');
  const query = wrap.querySelector('[data-nat-query]');
  const listEl = wrap.querySelector('[data-nat-list]');
  const hidden = form.elements.nationality;
  const choices = nationalityChoices(hidden.value);
  let shown = [];
  let active = -1;
  // A row's flag is fetched once the row is (nearly) in the list's view.
  const flagsSeen = new IntersectionObserver((entries) => {
    entries.forEach((e) => {
      if (!e.isIntersecting) return;
      const img = e.target;
      img.src = img.dataset.src;
      img.removeAttribute('data-src');
      flagsSeen.unobserve(img);
    });
  }, { root: listEl, rootMargin: '48px 0px' });

  const optionId = (i) => `${listEl.id}-${i}`;
  const setActive = (i) => {
    active = shown.length ? Math.max(0, Math.min(i, shown.length - 1)) : -1;
    listEl.querySelectorAll('[role=option]').forEach((li, k) => li.setAttribute('aria-selected', String(k === active)));
    const li = active >= 0 ? document.getElementById(optionId(active)) : null;
    if (li) { query.setAttribute('aria-activedescendant', li.id); li.scrollIntoView({ block: 'nearest' }); }
    else query.removeAttribute('aria-activedescendant');
  };
  const render = () => {
    const q = query.value;
    if (q.trim()) shown = matchNationalities(choices, q);
    else {
      // The agency's country and the current choice first, then the rest.
      const lead = [];
      const add = (code) => { const c = choices.find((x) => x.code === code); if (c && !lead.includes(c)) lead.push(c); };
      add(defaultNationality || '');
      add(hidden.value);
      shown = [...lead, ...choices.filter((c) => !lead.includes(c))];
      shown.lead = lead.length;
    }
    if (!shown.length) {
      listEl.innerHTML = `<li class="r-nat-empty" role="presentation">${esc(t('search.nationalityNoMatch', { q: q.trim() }))}</li>`;
    } else {
      listEl.innerHTML = shown.map((c, i) => `<li role="option" id="${esc(optionId(i))}" data-i="${i}" aria-selected="false"${
        c.code === hidden.value ? ' class="is-current"' : ''}${i === shown.lead - 1 ? ' data-lead-end' : ''}>
        ${flagHTML(c.code, { deferred: true })}<span class="r-nat-name">${esc(c.name)}</span><span class="r-nat-code">${esc(c.code)}</span></li>`).join('');
    }
    flagsSeen.disconnect();
    listEl.querySelectorAll('img[data-src]').forEach((img) => flagsSeen.observe(img));
  };
  const open = (on, { focusButton = false } = {}) => {
    pop.hidden = !on;
    btn.setAttribute('aria-expanded', String(on));
    if (on) {
      query.value = '';
      render();
      query.focus();
      setActive(Math.max(0, shown.findIndex((c) => c.code === hidden.value)));
      // Below the fold (the hotel page's form, a phone): bring the list in.
      pop.scrollIntoView({ block: 'nearest' });
    } else {
      flagsSeen.disconnect();
      query.removeAttribute('aria-activedescendant');
      if (focusButton) btn.focus();
    }
  };
  const pick = (i) => {
    const c = shown[i];
    if (!c) return;
    hidden.value = c.code;
    btn.innerHTML = natButtonInner(choices, c.code);
    open(false, { focusButton: true });
  };

  btn.addEventListener('click', () => open(pop.hidden));
  btn.addEventListener('keydown', (e) => {
    if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && pop.hidden) { e.preventDefault(); open(true); }
  });
  query.addEventListener('input', () => { render(); setActive(0); });
  query.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); setActive(active + 1); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); setActive(active - 1); }
    else if (e.key === 'Home') { e.preventDefault(); setActive(0); }
    else if (e.key === 'End') { e.preventDefault(); setActive(shown.length - 1); }
    else if (e.key === 'Enter') { e.preventDefault(); if (active >= 0) pick(active); }
    else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); open(false, { focusButton: true }); }
    else if (e.key === 'Tab') open(false);
  });
  listEl.addEventListener('click', (e) => {
    const li = e.target.closest('[role=option]');
    if (li) pick(Number(li.dataset.i));
  });
  // A flag that fails to load becomes the globe (error does not bubble:
  // listen in the capture phase), never a broken image.
  wrap.addEventListener('error', (e) => {
    const img = e.target;
    if (img instanceof HTMLImageElement && img.classList.contains('r-flag')) img.outerHTML = icon('globe', 'r-flag r-flag--globe');
  }, true);
  document.addEventListener('click', (e) => {
    if (!pop.hidden && !e.composedPath().includes(wrap)) open(false);
  });
}

function wirePartyEditor(form) {
  const wrap = form.querySelector('[data-party]');
  const btn = wrap.querySelector('[data-party-toggle]');
  const pop = wrap.querySelector('[data-party-pop]');
  const party = parseParty(form.dataset.party);
  const paint = () => {
    wrap.querySelector('[data-party-summary]').textContent = partySummaryText(party);
    pop.innerHTML = partyEditorHTML(party, pop.id);
  };
  const open = (on) => {
    pop.hidden = !on;
    btn.setAttribute('aria-expanded', String(on));
    if (on) { paint(); pop.querySelector('select')?.focus(); }
  };
  btn.addEventListener('click', () => open(pop.hidden));
  pop.addEventListener('change', (e) => {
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
    const focus = sel.id;
    paint();
    document.getElementById(focus)?.focus();
  });
  pop.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if ('addRoom' in b.dataset && party.length < MAX_ROOMS) { party.push({ adults: 2, ages: [] }); paint(); }
    else if ('removeRoom' in b.dataset && party.length > 1) { party.splice(Number(b.dataset.removeRoom), 1); paint(); }
    else if ('partyDone' in b.dataset) { open(false); btn.focus(); }
  });
  pop.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); open(false); btn.focus(); }
  });
  // composedPath: Add/Remove re-render the editor, so the click's target is
  // no longer in the document when this runs.
  document.addEventListener('click', (e) => {
    if (!pop.hidden && !e.composedPath().includes(wrap)) open(false);
  });
  return party;
}

/** The destination combobox: debounced suggestions, arrows to move, Enter to
    pick, Esc to close. Typing after a pick forgets the picked id, so what is
    searched is always what the field shows. */
function wireAutocomplete(input) {
  const listEl = document.getElementById(input.getAttribute('aria-controls'));
  let items = [];
  let active = -1;
  let timer = 0;
  let ctrl = null;

  const close = () => {
    listEl.hidden = true;
    input.setAttribute('aria-expanded', 'false');
    input.removeAttribute('aria-activedescendant');
    active = -1;
  };
  const setActive = (i) => {
    active = i;
    listEl.querySelectorAll('[role=option]').forEach((li, k) => li.setAttribute('aria-selected', String(k === i)));
    const li = listEl.querySelector(`#${CSS.escape(listEl.id)}-${i}`);
    if (li) { input.setAttribute('aria-activedescendant', li.id); li.scrollIntoView({ block: 'nearest' }); }
    else input.removeAttribute('aria-activedescendant');
  };
  const pick = (i) => {
    const it = items[i];
    if (!it) return;
    input.value = it.label;
    input.dataset.rid = it.type === 'region' ? it.id : '';
    input.dataset.pid = it.type === 'property' ? it.id : '';
    close();
  };
  const render = (q) => {
    if (!items.length) {
      listEl.innerHTML = `<li class="r-combo-empty" role="presentation">${esc(t('search.noSuggestions', { q }))}</li>`;
    } else {
      listEl.innerHTML = items.map((it, i) => `<li role="option" id="${esc(listEl.id)}-${i}" data-i="${i}" aria-selected="false">
        ${icon(it.type === 'property' ? 'building' : 'map-pin')}
        <span><strong>${esc(it.label)}</strong>${it.sublabel ? `<small>${esc(it.sublabel)}</small>` : ''}</span></li>`).join('');
    }
    listEl.hidden = false;
    input.setAttribute('aria-expanded', 'true');
    active = -1;
  };
  const fetchFor = async (q) => {
    ctrl?.abort();
    ctrl = new AbortController();
    try {
      const res = await api.destinations(q, ctrl.signal);
      if (input.value.trim() !== q) return;
      items = res.destinations || [];
      render(q);
    } catch (e) {
      if (!isAbort(e)) close();
    }
  };

  input.addEventListener('input', () => {
    input.dataset.rid = '';
    input.dataset.pid = '';
    clearTimeout(timer);
    const q = input.value.trim();
    if (q.length < 2) { ctrl?.abort(); close(); return; }
    timer = setTimeout(() => fetchFor(q), 250);
  });
  input.addEventListener('keydown', (e) => {
    const open = !listEl.hidden && items.length;
    if (e.key === 'ArrowDown' && open) { e.preventDefault(); setActive((active + 1) % items.length); }
    else if (e.key === 'ArrowUp' && open) { e.preventDefault(); setActive(active <= 0 ? items.length - 1 : active - 1); }
    else if (e.key === 'Enter' && open && active >= 0) { e.preventDefault(); pick(active); }
    else if (e.key === 'Escape' && !listEl.hidden) { e.preventDefault(); close(); }
  });
  // mousedown, not click: picking must happen before the input's blur closes the list.
  listEl.addEventListener('mousedown', (e) => {
    const li = e.target.closest('[role=option]');
    if (!li) return;
    e.preventDefault();
    pick(Number(li.dataset.i));
  });
  input.addEventListener('blur', () => setTimeout(close, 120));
}

// ---------------------------------------------------------------------------
// Rates
// ---------------------------------------------------------------------------

// The star of a hotel's rating, filled (the sprite's star is an outline).
const STAR_PATH = 'M12 2.7L14.29 8.84L20.84 9.13L15.71 13.21L17.47 19.52L12 15.9L6.53 19.52L8.29 13.21L3.16 9.13L9.71 8.84z';
const STAR = `<svg class="r-star" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="${STAR_PATH}"/></svg>`;

export function starsHTML(n) {
  const v = Number(n) || 0;
  if (v <= 0) return '';
  const full = Math.floor(v);
  const half = v - full >= 0.5;
  return `<span class="r-stars" role="img" aria-label="${esc(t('search.starsLabel', { n: v }))}">${STAR.repeat(full)}${
    half ? `<span class="r-star-half">${STAR}</span>` : ''}</span>`;
}

/** The cancellation line of one rate, with its schedule when the hotel page
    has one: two steps inline (an Expedia rate has one or two), any more folded
    so a row stays compact. `net`: the row shows the agency's net price too. */
function cancelHTML(rate, currency, net) {
  const steps = scheduleSteps(rate.cancel_schedule, rate.refundability);
  const line = cancelLineText(rate.refundability, rate.cancel_deadline, rate.deadline_known, undefined, undefined, steps.length > 0);
  return `${refundPillHTML(rate.refundability)}${line ? `<span class="r-rate-cancel r-num">${esc(line)}</span>` : ''}${
    steps.length ? `<div class="r-rate-cancel">${cancelScheduleHTML(steps, { currency, deadline: rate.cancel_deadline, net, limit: 2 })}</div>` : ''}`;
}

// Whether the signed-in role may book (permission `book`). Set by the screen
// that renders rates; hiding is cosmetic -- POST /quotes checks it again.
let bookAllowed = false;
export function setCanBook(on) { bookAllowed = !!on; }

/** Why a Book button is disabled, '' when it is not. */
function bookBlocker(offerIds) {
  if (!bookAllowed) return t('rate.bookDenied');
  if (!offerIds.length || offerIds.some((x) => !x)) return t('rate.bookUnavailable');
  return '';
}

/** The Book button of one rate. It carries the offer id; the screen's click
    handler knows the search id (search-run.js) and calls startQuote. */
function bookButtonHTML(rate) {
  const why = bookBlocker([rate.offer_id]);
  if (why) {
    return `<button type="button" class="r-btn r-btn--outline r-btn--sm" disabled title="${esc(why)}">${
      esc(t('rate.book'))}<span class="r-sr"> (${esc(why)})</span></button>`;
  }
  return `<button type="button" class="r-btn r-btn--primary r-btn--sm" data-book="${esc(rate.offer_id)}">${
    esc(t('rate.book'))}</button>`;
}

/** The bed of a rate (Expedia bed groups): with several options a radio group
    of their descriptions (the remembered pick checked, bed-choice.js; radios,
    not a select, because a description must never be cut and a select cannot
    wrap on a phone), with one
    (or only bed_type) the description as text; either way the note that the
    bed is a request. '' for a rate without beds. `bedKey` names the hotel and
    room type the rate belongs to. */
function bedHTML(rate, searchId, bedKey) {
  const opts = (rate.bed_options || []).filter((o) => o && o.offer_id);
  const text = (opts[0] && opts[0].description) || rate.bed_type || '';
  if (!String(text).trim()) return '';
  const note = `<small class="r-bed-note">${esc(t('bed.requestOnly'))}</small>`;
  if (opts.length < 2) {
    return `<span class="r-bed" data-bed>${icon('bed', 'r-i--sm')}<span class="r-bed-text">${esc(text)}</span>${note}</span>`;
  }
  const key = bedRateKey(bedKey, rate);
  const cur = bedOption(searchId, key, rate);
  const attrs = `name="bed|${esc(key)}" data-bed-pick data-bed-key="${esc(key)}" data-bed-rate="${esc(rate.offer_id)}"`;
  return `<fieldset class="r-bed r-bed--pick" data-bed><legend class="r-sr">${esc(t('bed.label'))}</legend>${icon('bed', 'r-i--sm')}${
    opts.map((o, i) => `<label class="r-bed-opt"><input type="radio" ${attrs} value="${esc(o.offer_id)}" data-bed-default="${i ? 0 : 1}"${
      o === cur ? ' checked' : ''}><span>${esc(o.description)}</span></label>`).join('')}${note}</fieldset>`;
}

/** One rate row: board, cancellation, confirmation, prices and Book -- or,
    for a rate pricing one room of a multi-room party, a Select control
    (`pick`: {name, room, checked}) and the room type's name (`roomName`).
    `taxes`: false (none, the results list), true (the rate's own `taxes`),
    or a function rate -> taxes object (the hotel page's merged lookup). */
export function rateHTML(rate, res, net, { pick = null, roomName = '', thumb = '', taxes = false, searchId = '', bedKey = '' } = {}) {
  const cur = res.currency;
  const nights = res.nights || 1;
  const supplierBoard = rate.board_name && rate.board_name.trim().toLowerCase() !== boardLabel(rate.board_type).toLowerCase()
    ? `<small class="r-muted">${esc(rate.board_name)}</small>` : '';
  const showNetLine = net && Number(res.markup_percent) > 0;
  const bed = bedHTML(rate, searchId || res.search_id || '', bedKey);
  const head = roomName
    ? `<span><strong class="r-break">${esc(roomName)}</strong><small class="r-muted">${esc(boardLabel(rate.board_type))}${
      rate.board_name && supplierBoard ? ` · ${esc(rate.board_name)}` : ''}</small></span>`
    : `<span><strong>${esc(boardLabel(rate.board_type))}</strong>${supplierBoard}</span>`;
  const action = pick
    ? `<label class="r-pick${pick.checked ? ' is-on' : ''}"><input type="radio" name="${esc(pick.name)}" value="${esc(rate.offer_id)}"
        data-pick="${pick.room}"${pick.checked ? ' checked' : ''}><span>${esc(pick.checked ? t('party.selected') : t('party.select'))}</span></label>`
    : bookButtonHTML(rate);
  return `<li class="r-rate${pick && pick.checked ? ' is-picked' : ''}">
    <div class="r-rate-board">${thumb || icon(roomName ? 'bed' : boardIcon(rate.board_type))}${head}</div>${bed ? `
    <div class="r-rate-bed">${bed}</div>` : ''}
    <div class="r-rate-terms">${cancelHTML(rate, cur, showNetLine)}${rate.confirmation === 'on_request'
      ? `<span class="r-pill r-pill--warning">${icon('clock', 'r-i--sm')}${esc(t('rate.onRequest'))}</span>` : ''}</div>
    <div class="r-rate-price r-num">
      <span class="r-price">${esc(fmtMoney(rate.total, cur))}</span>
      <span class="r-muted">${esc(nightsText(nights))} · ${esc(t('price.nightlyFrom', { price: fmtMoney(rate.nightly, cur) }))}</span>
      ${showNetLine ? `<span class="r-net">${esc(t('price.yourTotal', { price: fmtMoney(rate.net_total, cur) }))}</span>` : ''}
      ${taxes ? rateTaxesHTML(typeof taxes === 'function' ? taxes(rate) : rate.taxes) : ''}
    </div>
    <div class="r-rate-book">${action}${offerAddButtonHTML(rate.offer_id)}</div>
  </li>`;
}

function boardIcon(code) {
  return { RO: 'room-only', BB: 'breakfast', HB: 'half-board', FB: 'full-board', AI: 'all-inclusive' }[code] || 'bed';
}

/** A room type's photo: the first of its own photos (click for the next), or an
    icon placeholder when it has none. `photos` maps a room id to the URLs of
    that room's own supplier; a broken picture is swapped for the placeholder
    by the hotel page (an error listener, never an inline handler). */
export function roomThumbHTML(roomId, photos, name = '') {
  const urls = (photos && photos.get(roomId)) || [];
  if (!urls.length) return roomThumbEmptyHTML();
  const more = urls.length > 1;
  return `<button type="button" class="r-room-thumb" data-room-photos="${esc(JSON.stringify(urls))}" data-i="0"
    aria-label="${esc(more ? t('hotel.roomNextPhoto') : t('hotel.roomPhoto', { name: name || t('search.roomUnnamed') }))}"${more ? '' : ' tabindex="-1"'}>
    <img src="${esc(urls[0])}" alt="" loading="lazy" referrerpolicy="no-referrer">${
  more ? `<span class="r-room-thumb-n r-num">1/${urls.length}</span>` : ''}</button>`;
}

export function roomThumbEmptyHTML() {
  return `<span class="r-room-thumb r-room-thumb--empty" role="img" aria-label="${esc(t('hotel.roomNoPhoto'))}">${icon('image')}</span>`;
}

/** The rooms of one hotel, each with its rates. `filter(rate)` hides rates
    the client-side filters exclude. A multi-room search is laid out per
    requested room instead (partyRoomsHTML). */
export function roomsHTML(hotel, res, net, filter = () => true, searchId = '', { photos = null, taxes = false } = {}) {
  if ((res.occupancies || []).length > 1) return partyRoomsHTML(hotel, res, net, filter, searchId, photos, taxes);
  const rooms = (hotel.rooms || []).map((room) => ({ room, rates: (room.rates || []).filter(filter) }))
    .filter((x) => x.rates.length);
  if (!rooms.length) return `<p class="r-muted">${esc(t('rooms.noneMatch'))}</p>`;
  return `${rooms.map(({ room, rates }) => (photos ? `<section class="r-room r-room--card">
      <div class="r-room-pic">${roomThumbHTML(room.room_id, photos, room.name)}</div>
      <div class="r-room-main"><h4 class="r-room-name"><span>${esc(room.name || t('search.roomUnnamed'))}</span></h4>
      <ul class="r-rates">${rates.map((r) => rateHTML(r, res, net, { taxes, searchId, bedKey: `${hotel.property_id}|${room.room_id}` })).join('')}</ul></div>
    </section>` : `<section class="r-room">
      <h4 class="r-room-name">${icon('bed')}<span>${esc(room.name || t('search.roomUnnamed'))}</span></h4>
      <ul class="r-rates">${rates.map((r) => rateHTML(r, res, net, { taxes, searchId, bedKey: `${hotel.property_id}|${room.room_id}` })).join('')}</ul>
    </section>`)).join('')}`;
}

// ---------------------------------------------------------------------------
// Multi-room: one rate per requested room
// ---------------------------------------------------------------------------
//
// A rate whose room_indexes is [i] prices requested room i alone; one without
// room_indexes prices every room together and is booked on its own. One
// booking is one supplier: rates of different `group`s cannot be combined,
// so picking a rate drops any pick of another group.

/** The picks of each hotel of a search: `${searchId}|${pid}` -> offer id per room. */
const picks = new Map();

/** The rates of a hotel per requested room, and those pricing every room, cheapest first. */
export function partyRates(hotel, rooms, filter = () => true) {
  const perRoom = Array.from({ length: rooms }, () => []);
  const all = [];
  for (const room of hotel.rooms || []) {
    for (const rate of room.rates || []) {
      if (!filter(rate)) continue;
      const idx = rate.room_indexes || [];
      if (!idx.length) all.push({ room, rate });
      else if (idx.length === 1 && idx[0] >= 0 && idx[0] < rooms) perRoom[idx[0]].push({ room, rate });
    }
  }
  const byTotal = (a, b) => a.rate.total - b.rate.total;
  perRoom.forEach((l) => l.sort(byTotal));
  all.sort(byTotal);
  return { perRoom, all };
}

/** The cheapest complete selection among rates (the server's partyPrice):
    the cheapest rate for every room, or per group the sum of the cheapest
    rate of each room. {nightly, total, net_nightly, net_total}, or null. */
export function partyCheapest(rates, rooms) {
  let best = null;
  const consider = (x) => { if (!best || x.nightly < best.nightly) best = x; };
  const groups = new Map();
  for (const r of rates) {
    const idx = r.room_indexes || [];
    if (!idx.length) { consider(r); continue; }
    if (idx.length !== 1 || idx[0] < 0 || idx[0] >= rooms) continue;
    if (!groups.has(r.group)) groups.set(r.group, new Array(rooms).fill(null));
    const slots = groups.get(r.group);
    if (!slots[idx[0]] || r.nightly < slots[idx[0]].nightly) slots[idx[0]] = r;
  }
  for (const key of [...groups.keys()].sort()) {
    const slots = groups.get(key);
    if (slots.some((x) => !x)) continue;
    const sum = (f) => slots.reduce((n, x) => n + Number(x[f] || 0), 0);
    consider({ nightly: sum('nightly'), total: sum('total'), net_nightly: sum('net_nightly'), net_total: sum('net_total') });
  }
  return best;
}

/** The offer picked for each requested room of a hotel ('' when none),
    dropping a pick the latest stage no longer offers. */
export function hotelPicks(searchId, hotel, rooms, filter = () => true) {
  const { perRoom } = partyRates(hotel, rooms, filter);
  const saved = picks.get(`${searchId}|${hotel.property_id}`) || [];
  return perRoom.map((list, i) => (list.some((e) => e.rate.offer_id === saved[i]) ? saved[i] : ''));
}

/** Records a pick; a pick of another group (supplier) in another room is dropped. */
export function pickRate(searchId, hotel, rooms, room, offerId) {
  const key = `${searchId}|${hotel.property_id}`;
  const { perRoom } = partyRates(hotel, rooms);
  const groupOf = (i, id) => perRoom[i].find((e) => e.rate.offer_id === id)?.rate.group;
  const group = groupOf(room, offerId);
  const next = hotelPicks(searchId, hotel, rooms).map((id, i) => (i === room ? offerId : (id && groupOf(i, id) === group ? id : '')));
  picks.set(key, next);
}

function partyRoomsHTML(hotel, res, net, filter, searchId, photos = null, taxes = false) {
  const party = fromServerParty(res.occupancies);
  const { perRoom, all } = partyRates(hotel, party.length, filter);
  if (!perRoom.some((l) => l.length) && !all.length) return `<p class="r-muted">${esc(t('rooms.noneMatch'))}</p>`;
  const chosen = hotelPicks(searchId, hotel, party.length, filter);
  const pid = hotel.property_id;
  const sections = party.map((room, i) => `<section class="r-room r-party-sect">
      <h4 class="r-room-name">${icon('users')}<span>${esc(t('party.roomN', { n: i + 1 }))}<small class="r-muted"> · ${esc(roomGuestsText(room))}</small></span></h4>
      ${perRoom[i].length
        ? `<ul class="r-rates" role="radiogroup" aria-label="${esc(t('party.roomN', { n: i + 1 }))}">${perRoom[i].map((e) => rateHTML(e.rate, res, net, {
          roomName: e.room.name || t('search.roomUnnamed'),
          thumb: photos ? roomThumbHTML(e.room.room_id, photos, e.room.name) : '',
          pick: { name: `pick-${pid}-${i}`, room: i, checked: chosen[i] === e.rate.offer_id },
          taxes, searchId, bedKey: `${pid}|${e.room.room_id}`,
        })).join('')}</ul>`
        : `<p class="r-muted">${esc(t('party.noRoomRate'))}</p>`}
    </section>`).join('');
  const allSect = all.length ? `<section class="r-room r-party-sect">
      <h4 class="r-room-name">${icon('bed')}<span>${esc(t('party.allRooms', { n: party.length }))}</span></h4>
      <p class="r-hint">${esc(t('party.allRoomsHint'))}</p>
      <ul class="r-rates">${all.map((e) => rateHTML(e.rate, res, net, { roomName: e.room.name || t('search.roomUnnamed'), taxes, searchId, bedKey: `${pid}|${e.room.room_id}` })).join('')}</ul>
    </section>` : '';
  return `<div class="r-party-picks">${perRoom.some((l) => l.length) ? selectionHTML(party, perRoom, chosen, res) : ''}${sections}${allSect}</div>`;
}

/** The running selection: each room's pick, the total, and "Book N rooms". */
function selectionHTML(party, perRoom, chosen, res) {
  const cur = res.currency;
  const picked = chosen.map((id, i) => perRoom[i].find((e) => e.rate.offer_id === id) || null);
  const complete = picked.every(Boolean);
  const total = picked.reduce((n, e) => n + (e ? e.rate.total : 0), 0);
  const why = complete ? bookBlocker(chosen) : t('party.missing');
  const book = why
    ? `<button type="button" class="r-btn r-btn--outline" disabled title="${esc(why)}">${esc(t('party.bookN', { n: party.length }))}<span class="r-sr"> (${esc(why)})</span></button>`
    : `<button type="button" class="r-btn r-btn--accent" data-book="${esc(chosen.join(','))}">${esc(t('party.bookN', { n: party.length }))}</button>`;
  return `<div class="r-party-sum">
    <p class="r-eyebrow">${esc(t('party.yourRooms'))}</p>
    <ul class="r-party-sum-list">${picked.map((e, i) => `<li><span class="r-muted">${esc(t('party.roomN', { n: i + 1 }))}</span>
      <span class="r-break">${e ? `${esc(e.room.name || t('search.roomUnnamed'))} · ${esc(boardLabel(e.rate.board_type))}` : `<em class="r-muted">${esc(t('party.choose'))}</em>`}</span>
      <span class="r-num">${e ? esc(fmtMoney(e.rate.total, cur)) : ''}</span></li>`).join('')}</ul>
    <div class="r-party-sum-foot">
      <span class="r-party-total r-num">${complete ? `<span class="r-muted">${esc(t('party.total', { n: party.length }))}</span> <strong class="r-price">${esc(fmtMoney(total, cur))}</strong>` : `<span class="r-hint">${esc(t('party.missing'))}</span>`}</span>
      ${book}
    </div>
  </div>`;
}
