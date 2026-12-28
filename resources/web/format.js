/* ============================================================================
   format.js — date, number and money formatting for the partner portal
   ----------------------------------------------------------------------------
   Pure functions over plain values: no DOM, no escaping, no imports. Their
   output is text, so a caller interpolating it into markup still passes it
   through esc(). core.js re-exports every one of them, so page modules import
   them from core.js like everything else.
   ========================================================================== */

/* --- dates --------------------------------------------------------------- */

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

export function todayISO() {
  const d = new Date();
  return isoOf(d);
}

export function isoOf(d) {
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export function addDays(iso, days) {
  const d = parseISO(iso);
  if (!d) return iso;
  d.setDate(d.getDate() + days);
  return isoOf(d);
}

export function parseISO(iso) {
  if (!iso || typeof iso !== 'string') return null;
  const m = iso.match(/^(\d{4})-(\d{2})-(\d{2})/);
  if (!m) return null;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
}

/**
 * Earliest check-in business rule §3.1 allows: today — no check-in in the past.
 * The server compares against the UTC calendar day, so the later of the local
 * and the UTC date is used, which keeps the API from ever 422ing for it.
 */
export function minCheckinISO() {
  const local = todayISO();
  const utc = new Date().toISOString().slice(0, 10);
  return local > utc ? local : utc;
}

export function nightsBetween(a, b) {
  const d1 = parseISO(a);
  const d2 = parseISO(b);
  if (!d1 || !d2) return 0;
  return Math.max(0, Math.round((d2 - d1) / 86400000));
}

/** "14 Aug 2026" */
export function fmtDate(iso) {
  const d = parseISO(iso);
  if (!d) return '—';
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
}

/** "14–17 Aug 2026" (collapses a shared month / year) */
export function fmtDateRange(a, b) {
  const d1 = parseISO(a);
  const d2 = parseISO(b);
  if (!d1 || !d2) return '—';
  if (d1.getFullYear() === d2.getFullYear() && d1.getMonth() === d2.getMonth()) {
    return `${d1.getDate()}–${d2.getDate()} ${MONTHS[d1.getMonth()]} ${d1.getFullYear()}`;
  }
  if (d1.getFullYear() === d2.getFullYear()) {
    return `${d1.getDate()} ${MONTHS[d1.getMonth()]} – ${d2.getDate()} ${MONTHS[d2.getMonth()]} ${d1.getFullYear()}`;
  }
  return `${fmtDate(a)} – ${fmtDate(b)}`;
}

/** RFC3339 -> "31 Jul 2026, 09:14" in the operator's local time. */
export function fmtDateTime(value) {
  if (!value) return '—';
  const d = new Date(value);
  if (isNaN(d)) return String(value);
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}, ${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** "2 hours ago" / "just now" — for message and notification timestamps. */
export function fmtRelative(value) {
  const d = new Date(value);
  if (isNaN(d)) return '';
  const secs = Math.round((Date.now() - d.getTime()) / 1000);
  if (secs < 45) return 'just now';
  if (secs < 90) return 'a minute ago';
  const mins = Math.round(secs / 60);
  if (mins < 60) return `${mins} minutes ago`;
  const hrs = Math.round(mins / 60);
  if (hrs < 24) return `${hrs} hour${hrs === 1 ? '' : 's'} ago`;
  const days = Math.round(hrs / 24);
  if (days < 30) return `${days} day${days === 1 ? '' : 's'} ago`;
  return fmtDate(isoOf(d));
}

/* --- numbers & money ---------------------------------------------------- */

const NUM0 = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });
const NUM2 = new Intl.NumberFormat('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });

export function fmtNumber(n) {
  const v = Number(n);
  return Number.isFinite(v) ? NUM0.format(v) : '—';
}

/** Always an explicit currency code, never a glyph (BRAND §2). */
export function fmtMoney(amount, currency, { decimals = 'auto' } = {}) {
  const v = Number(amount);
  if (!Number.isFinite(v)) return '—';
  const whole = decimals === 'auto' ? Math.abs(v % 1) < 0.005 : decimals === 0;
  return `${currency || ''} ${whole ? NUM0.format(v) : NUM2.format(v)}`.trim();
}

/** Money split so the code can be typeset smaller than the figure. */
export function moneyParts(amount, currency) {
  const v = Number(amount);
  const whole = Number.isFinite(v) && Math.abs(v % 1) < 0.005;
  return {
    code: currency || '',
    figure: Number.isFinite(v) ? (whole ? NUM0.format(v) : NUM2.format(v)) : '—',
  };
}

export const plural = (n, one, many) => `${fmtNumber(n)} ${Number(n) === 1 ? one : many || one + 's'}`;

/* --- a booking's board --------------------------------------------------- */

const BOARD_NAMES = { RO: 'Room Only', BB: 'Bed & Breakfast', HB: 'Half Board', FB: 'Full Board', AI: 'All Inclusive' };

/** "BB · Bed & Breakfast" for a normalised board code; an unknown code as it
    came, and '' for none -- a line written before the board was recorded
    must not read as Room Only. */
export function fmtBoard(code) {
  const c = String(code || '').trim().toUpperCase();
  if (!c) return '';
  return BOARD_NAMES[c] ? `${c} · ${BOARD_NAMES[c]}` : c;
}

/* --- a booking's party --------------------------------------------------- */

const agesOf = (childrenAges) => (Array.isArray(childrenAges) ? childrenAges : []);

/** A booking's adults: across every room when it records its rooms
    (§4.5 rooms), else its occupancy -- room 0's adults on an older row. */
export function bookingAdults(b) {
  const rooms = (b && b.rooms) || [];
  if (rooms.length) return rooms.reduce((n, r) => n + (Number(r.adults) || 0), 0) || 1;
  return Number(b && b.occupancy) || 1;
}

/** A booking's children's ages, room by room; [] for an adults-only booking
    and for a row made before bookings recorded their rooms. */
export function bookingChildrenAges(b) {
  return ((b && b.rooms) || []).flatMap((r) => agesOf(r.children_ages));
}

/** Everyone a booking is for: its adults plus its children. */
export function partySize(adults, childrenAges) {
  return (Number(adults) || 1) + agesOf(childrenAges).length;
}

/** "2 adults", or "2 adults, 2 children (ages 5, 8)". */
export function fmtParty(adults, childrenAges) {
  const ages = agesOf(childrenAges);
  const head = plural(Number(adults) || 1, 'adult');
  if (!ages.length) return head;
  return `${head}, ${plural(ages.length, 'child', 'children')} (${ages.length === 1 ? 'age' : 'ages'} ${ages.join(', ')})`;
}

/** One row per passenger -- the adults first, the first of them the lead
    guest, then each child with its age. A booking records only the lead
    guest's name, so the other adults are listed without one. */
export function passengerRows(adults, childrenAges, leadName) {
  const rows = [];
  const n = Number(adults) || 1;
  for (let i = 1; i <= n; i++) {
    rows.push({ label: `Adult ${i}`, value: i === 1 ? `${leadName || '—'} (lead guest)` : 'Name not recorded' });
  }
  agesOf(childrenAges).forEach((age, i) => rows.push({ label: `Child ${i + 1}`, value: `Age ${age}` }));
  return rows;
}

/** One row per passenger of a booking, room by room: the adults first (the
    first adult of room 1 is the lead guest), then each child with its age,
    each with the name the create gave it (rooms[].guests). A row made before
    bookings recorded their rooms falls back to passengerRows. A row of a room
    cancelled on its own (partial cancellation, rooms[].status "CANCELLED")
    carries `cancelled: true`, so a screen can mark it. */
export function bookingPassengerRows(b, leadName) {
  const rooms = (b && b.rooms) || [];
  if (!rooms.length) return passengerRows(bookingAdults(b), bookingChildrenAges(b), leadName);
  const fullName = (g) => (g ? `${g.first_name || ''} ${g.last_name || ''}`.trim() : '');
  const rows = [];
  rooms.forEach((r, i) => {
    const named = r.guests || [];
    const prefix = rooms.length > 1 ? `Room ${i + 1} · ` : '';
    const adults = Number(r.adults) || (i === 0 ? 1 : 0);
    const cancelled = isRoomCancelled(r);
    for (let k = 0; k < adults; k++) {
      const value = i === 0 && k === 0
        ? `${leadName || fullName(named[0]) || '—'} (lead guest)`
        : fullName(named[k]) || 'Name not recorded';
      rows.push({ label: `${prefix}Adult ${k + 1}`, value, cancelled });
    }
    agesOf(r.children_ages).forEach((age, j) => {
      const name = fullName(named[adults + j]);
      rows.push({ label: `${prefix}Child ${j + 1}`, value: name ? `${name} · age ${age}` : `Age ${age}`, cancelled });
    });
  });
  return rows;
}

/** A room of a booking cancelled on its own (partial cancellation): the
    booking read marks it `status: "CANCELLED"`; a live room carries none. */
export function isRoomCancelled(room) {
  return String((room && room.status) || '').toUpperCase() === 'CANCELLED';
}

/** True when some, but not every, room of a booking is cancelled — the
    booking then carries `active_total_amount` beside the unchanged sold
    `total_amount`. */
export function isPartlyCancelled(b) {
  const rooms = (b && b.rooms) || [];
  const n = rooms.filter(isRoomCancelled).length;
  return n > 0 && n < rooms.length;
}

/** Title Case for SCREAMING_SNAKE values coming back from the API. */
export function humanize(value) {
  if (!value) return '';
  return String(value)
    .toLowerCase()
    .replace(/[_-]+/g, ' ')
    .replace(/\b\w/g, (c) => c.toUpperCase());
}

/** First letter for the account avatar. */
export const initial = (s) => (String(s || '?').trim()[0] || '?').toUpperCase();
