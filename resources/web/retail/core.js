/* Retail core: escaping, the API client (one named helper per endpoint -- this
   file is the retail SPA's endpoint inventory), formatting and the few UI
   primitives every screen shares. */

import { t, locale } from './i18n.js';

/** Everything interpolated into innerHTML goes through esc(): agency and user
    names are typed by other agencies' users. */
export function esc(v) {
  return String(v ?? '').replace(/[&<>"']/g, (c) => (
    { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

export function icon(name, cls = '') {
  return `<svg class="r-i ${cls}" aria-hidden="true" focusable="false"><use href="/icons.svg#i-${name}"></use></svg>`;
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

/** A refused call, carrying the §2 envelope's code / message / field. */
export class ApiError extends Error {
  constructor(status, code, message, field, details) {
    super(message || code || `HTTP ${status}`);
    this.status = status;
    this.code = code || (status === 0 ? 'network' : 'internal');
    this.field = field || '';
    // Structured facts a screen can render in its own words (an insufficient
    // credit refusal carries {available, needed, currency}).
    this.details = details || null;
  }
}

export function loginURL() {
  const here = location.pathname + location.search;
  return here === '/' ? '/login' : `/login?next=${encodeURIComponent(here)}`;
}

// A failed answer without our error envelope did not come from the API --
// every API error carries one -- but from the proxy in front of it: Traefik
// answers 404 (and the edge 502/503/504) for the few seconds a deploy swaps
// the container. A read is asked again rather than shown as "not found".
const PROXY_RETRY_DELAYS_MS = [700, 1500, 3000];

function sleep(ms, signal) {
  return new Promise((resolve, reject) => {
    const t = setTimeout(resolve, ms);
    signal?.addEventListener('abort', () => { clearTimeout(t); reject(signal.reason ?? new DOMException('Aborted', 'AbortError')); }, { once: true });
  });
}

async function request(method, path, body, opts = {}) {
  for (let attempt = 0; ; attempt++) {
    try {
      return await requestOnce(method, path, body, opts);
    } catch (e) {
      const retry = method === 'GET' && e instanceof ApiError && e.fromProxy && attempt < PROXY_RETRY_DELAYS_MS.length;
      if (!retry) throw e;
      await sleep(PROXY_RETRY_DELAYS_MS[attempt], opts.signal);
    }
  }
}

async function requestOnce(method, path, body, { session = true, signal, keepalive = false } = {}) {
  const opts = { method, credentials: 'same-origin', headers: { Accept: 'application/json' }, signal };
  // keepalive lets a request outlive the page (a card hold released on
  // pagehide); it is best effort and the server has its own janitor.
  if (keepalive) opts.keepalive = true;
  // Every write is JSON: the server refuses any other content type, which is
  // part of its CSRF defence.
  if (method !== 'GET') {
    opts.headers['Content-Type'] = 'application/json';
    opts.body = JSON.stringify(body ?? {});
  }
  let res;
  try {
    res = await fetch(path, opts);
  } catch (e) {
    // An abandoned request is not a network failure: the caller asked for it
    // and must be able to tell the two apart (isAbort).
    if (signal?.aborted) throw e;
    throw new ApiError(0, 'network', '');
  }
  const data = await res.json().catch(() => ({}));
  if (res.ok) return data;
  const e = (data && data.error) || {};
  if (res.status === 401 && session) location.assign(loginURL());
  const err = new ApiError(res.status, e.code, e.message, e.field, e.details);
  err.fromProxy = !data?.error && [404, 502, 503, 504].includes(res.status);
  throw err;
}

const enc = encodeURIComponent;

export const api = {
  login: (email, password) => request('POST', '/retail/v1/auth/login', { email, password }, { session: false }),
  logout: () => request('POST', '/retail/v1/auth/logout', {}, { session: false }),
  me: () => request('GET', '/retail/v1/me'),
  updateMe: (body) => request('PUT', '/retail/v1/me', body),
  changePassword: (current_password, new_password) =>
    request('POST', '/retail/v1/me/password', { current_password, new_password }),
  agencies: () => request('GET', '/retail/v1/agencies'),
  createAgency: (body) => request('POST', '/retail/v1/agencies', body),
  agency: (id) => request('GET', `/retail/v1/agencies/${enc(id)}`),
  updateAgency: (id, body) => request('PUT', `/retail/v1/agencies/${enc(id)}`, body),
  // The agency's voucher logo: data is the image, base64 (a data: URL works).
  putAgencyLogo: (id, data) => request('PUT', `/retail/v1/agencies/${enc(id)}/logo`, { data }),
  deleteAgencyLogo: (id) => request('DELETE', `/retail/v1/agencies/${enc(id)}/logo`),
  // E-mails the voucher to the customer (queued: 202).
  shareVoucher: (id, body) => request('POST', `/retail/v1/bookings/${enc(id)}/voucher/share`, body),
  users: (agencyId) => request('GET', `/retail/v1/agencies/${enc(agencyId)}/users`),
  createUser: (agencyId, body) => request('POST', `/retail/v1/agencies/${enc(agencyId)}/users`, body),
  updateUser: (id, body) => request('PUT', `/retail/v1/users/${enc(id)}`, body),
  resetUserPassword: (id, password) => request('POST', `/retail/v1/users/${enc(id)}/password`, { password }),
  destinations: (q, signal) => request('GET', `/retail/v1/destinations?q=${enc(q)}`, null, { signal }),
  // Answers the first revision of the search in full (it may already be
  // complete). Later revisions arrive over the SSE stream (openSearchEvents)
  // or, when that is unavailable, from searchAfter, a long-poll that answers
  // once a revision newer than `after` exists, or {pending: true} (HTTP 202)
  // after ~25 s -- ask again.
  startSearch: (body, signal) => request('POST', '/retail/v1/searches', body, { signal }),
  searchAfter: (id, after, signal) => request('GET', `/retail/v1/searches/${enc(id)}?after=${enc(after)}`, null, { signal }),
  // The live stream of one search: a `snapshot` event, then `update` events,
  // ending after the complete revision. Same origin, cookie auth. Null where
  // the browser has no EventSource.
  openSearchEvents: (id) => (typeof EventSource === 'undefined' ? null
    : new EventSource(`/retail/v1/searches/${enc(id)}/events`)),
  hotel: (propertyId, searchId) =>
    request('GET', `/retail/v1/hotels/${enc(propertyId)}${searchId ? `?sid=${enc(searchId)}` : ''}`),
  // The photos of the room types a search offered (each its own supplier's)
  // and the hotel's room types it found no rate for.
  hotelRooms: (propertyId, searchId) =>
    request('GET', `/retail/v1/hotels/${enc(propertyId)}/rooms?sid=${enc(searchId)}`),
  // Booking (F2). A quote holds the rates of one search for ~15 minutes: one
  // offer, or one per requested room of a multi-room party (offer_ids).
  quote: (searchId, offerIds) => request('POST', '/retail/v1/quotes', offerIds.length > 1
    ? { search_id: searchId, offer_ids: offerIds } : { search_id: searchId, offer_id: offerIds[0] }),
  book: (body) => request('POST', '/retail/v1/bookings', body),
  // sort 'checkin_asc' = soonest arrival first; absent = newest booked first.
  bookings: (filter = {}) => request('GET', `/retail/v1/bookings?${query(filter)}`),
  booking: (id) => request('GET', `/retail/v1/bookings/${enc(id)}`),
  // Asks the supplier live: may take a few seconds. roomIndexes (0-based)
  // asks about, or cancels, only those rooms of a multi-room booking; absent
  // or empty sends exactly what the whole cancel always sent.
  cancellation: (id, roomIndexes) => request('GET', `/retail/v1/bookings/${enc(id)}/cancellation${roomsQuery(roomIndexes)}`),
  cancelBooking: (id, reason, roomIndexes) => request('POST', `/retail/v1/bookings/${enc(id)}/cancel`,
    roomIndexes && roomIndexes.length ? { reason, room_indexes: roomIndexes } : { reason }),
  updateGuest: (id, guest) => request('PUT', `/retail/v1/bookings/${enc(id)}/guest`, guest),
  // Credit and the agency ledger.
  credit: (agencyId) => request('GET', `/retail/v1/agencies/${enc(agencyId)}/credit`),
  ledger: (agencyId, filter = {}) => request('GET', `/retail/v1/agencies/${enc(agencyId)}/ledger?${query(filter)}`),
  recordPayment: (agencyId, amount, note) =>
    request('POST', `/retail/v1/agencies/${enc(agencyId)}/payments`, { amount, note }),
  // Card payments (F3). A session holds one authorisation per card; the
  // browser confirms each with Stripe.js, then completes (books) or aborts.
  paymentConfig: () => request('GET', '/retail/v1/payments/config'),
  startCardPayment: (body) => request('POST', '/retail/v1/payments/sessions', body),
  // Token gateways (Checkout.com): the hold is made from the browser's card
  // token; cardPartState is what the browser asks after a 3-D Secure return.
  authoriseCardPart: (id, seq, body) => request('POST', `/retail/v1/payments/sessions/${enc(id)}/parts/${enc(seq)}/authorise`, body),
  cardPartState: (id, seq) => request('GET', `/retail/v1/payments/sessions/${enc(id)}/parts/${enc(seq)}`),
  commissions: (limit = 50, offset = 0) => request('GET', `/retail/v1/commissions?limit=${enc(limit)}&offset=${enc(offset)}`),
  completeCardPayment: (id) => request('POST', `/retail/v1/payments/sessions/${enc(id)}/complete`, {}),
  abortCardPayment: (id, { keepalive = false } = {}) =>
    request('POST', `/retail/v1/payments/sessions/${enc(id)}/abort`, {}, { session: false, keepalive }),
  // Phase F4. A change books the new stay from quoteId first, then cancels
  // booking id under its own terms.
  changeBooking: (id, quoteId, specialRequests) =>
    request('POST', `/retail/v1/bookings/${enc(id)}/change`, { quote_id: quoteId, special_requests: specialRequests }),
  bookingNotifications: (id) => request('GET', `/retail/v1/bookings/${enc(id)}/notifications`),
  // Disputes: one structured complaint per booking and category, mirrored into
  // a Salesforce Case. Evidence goes up one file per request (base64).
  disputes: (filter = {}) => request('GET', `/retail/v1/disputes?${query(filter)}`),
  dispute: (id) => request('GET', `/retail/v1/disputes/${enc(id)}`),
  createDispute: (body) => request('POST', '/retail/v1/disputes', body),
  commentDispute: (id, body) => request('POST', `/retail/v1/disputes/${enc(id)}/comments`, { body }),
  addDisputeFile: (id, filename, data) => request('POST', `/retail/v1/disputes/${enc(id)}/attachments`, { filename, data }),
  // Support: the assistant chat (it only proposes actions; the UI executes them
  // through the ordinary endpoints) and tickets that become Salesforce Cases.
  supportConfig: () => request('GET', '/retail/v1/support/config'),
  supportSay: (conversationId, message) => request('POST', '/retail/v1/support/messages', { conversation_id: conversationId, message }),
  supportConversation: (id) => request('GET', `/retail/v1/support/conversations/${enc(id)}`),
  supportTickets: (filter = {}) => request('GET', `/retail/v1/support/tickets?${query(filter)}`),
  supportTicket: (id) => request('GET', `/retail/v1/support/tickets/${enc(id)}`),
  createSupportTicket: (body) => request('POST', '/retail/v1/support/tickets', body),
  commentSupportTicket: (id, body) => request('POST', `/retail/v1/support/tickets/${enc(id)}/comments`, { body }),
  // Quotations (customer offers, NOT the quote of a booking): hotels and room
  // types picked from search results, priced with the agent's commission and
  // markup. addOfferLines snapshots rates of a live search (searchId + offer ids).
  offers: (filter = {}) => request('GET', `/retail/v1/offers?${query(filter)}`),
  createOffer: (body = {}) => request('POST', '/retail/v1/offers', body),
  offer: (id) => request('GET', `/retail/v1/offers/${enc(id)}`),
  updateOffer: (id, body) => request('PUT', `/retail/v1/offers/${enc(id)}`, body),
  deleteOffer: (id) => request('DELETE', `/retail/v1/offers/${enc(id)}`),
  addOfferLines: (id, searchId, offerIds) =>
    request('POST', `/retail/v1/offers/${enc(id)}/lines`, { search_id: searchId, offer_ids: offerIds }),
  updateOfferLine: (id, lineId, body) => request('PUT', `/retail/v1/offers/${enc(id)}/lines/${enc(lineId)}`, body),
  deleteOfferLine: (id, lineId) => request('DELETE', `/retail/v1/offers/${enc(id)}/lines/${enc(lineId)}`),
  deleteOfferHotel: (id, propertyId) => request('DELETE', `/retail/v1/offers/${enc(id)}/hotels/${enc(propertyId)}`),
  sendOffer: (id, body) => request('POST', `/retail/v1/offers/${enc(id)}/send`, body),
  offerNotifications: (id) => request('GET', `/retail/v1/offers/${enc(id)}/notifications`),
  // filter: {from, to, by ('checkin' or ''), agency_id, status}.
  reportSummary: (filter = {}) => request('GET', `/retail/v1/reports/summary?${query(filter)}`),
  // API bookings (§4.13 "API bookings"): the linked API client's own bookings,
  // read-only, for a principal whose /me carries api_bookings. filter:
  // {status, from, to (check-in), itinerary_id, client_reference, email (exact),
  // sort, limit, offset}.
  apiBookings: (filter = {}) => request('GET', `/retail/v1/api-bookings?${query(filter)}`),
  apiBooking: (itineraryId) => request('GET', `/retail/v1/api-bookings/${enc(itineraryId)}`),
  // filter: {from, to, by ('checkin' or '')}.
  apiBookingsSummary: (filter = {}) => request('GET', `/retail/v1/api-bookings/summary?${query(filter)}`),
  // Acting on an API booking (§4.13): the API's own terms, cancel and soft
  // change requests. A whole cancel sends {} (or {reason}); a room cancel
  // {reason, room_indexes}.
  apiCancellation: (itineraryId, roomIndexes) =>
    request('GET', `/retail/v1/api-bookings/${enc(itineraryId)}/cancellation${roomsQuery(roomIndexes)}`),
  apiCancel: (itineraryId, reason, roomIndexes) => request('POST', `/retail/v1/api-bookings/${enc(itineraryId)}/cancel`,
    roomIndexes && roomIndexes.length ? { reason, room_indexes: roomIndexes } : (reason ? { reason } : {})),
  // body: {type, guest?, room_index?, special_request?, message?} as the contract has it per type.
  apiRequestChange: (itineraryId, body) => request('POST', `/retail/v1/api-bookings/${enc(itineraryId)}/change-requests`, body),
  apiChangeRequests: (itineraryId) => request('GET', `/retail/v1/api-bookings/${enc(itineraryId)}/change-requests`),
  // Changing an API booking (§4.13): the new stay is booked from quoteId as a
  // website booking first; the API booking is cancelled once it is confirmed.
  apiChangeBooking: (itineraryId, quoteId, specialRequests) =>
    request('POST', `/retail/v1/api-bookings/${enc(itineraryId)}/change`, { quote_id: quoteId, special_requests: specialRequests }),
};

/** An agency's logo is an image: shown by an <img src>, never fetched. v busts
    the browser cache after an upload. */
export function agencyLogoURL(id, v = '') {
  return `/retail/v1/agencies/${enc(id)}/logo${v ? `?v=${enc(v)}` : ''}`;
}

/** A dispute's evidence file is downloaded by a plain link (the session
    cookie authorises it). */
export function disputeFileURL(id, fileId) {
  return `/retail/v1/disputes/${enc(id)}/attachments/${enc(fileId)}`;
}

/** A File as a base64 string (no data: prefix), for putAgencyLogo. */
export function readFileBase64(file) {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).replace(/^data:[^,]*,/, ''));
    r.onerror = () => reject(r.error);
    r.readAsDataURL(file);
  });
}

/** The voucher is a PDF, not JSON: it is opened by a plain link (a new tab),
    never fetched, so the session cookie authorises it like any page. The URL
    is built here because this file is the endpoint inventory.
    lang '' = the agency's default language. */
export function voucherURL(id, { lang = '', price = false, download = false } = {}) {
  const q = new URLSearchParams();
  if (lang) q.set('lang', lang);
  q.set('price', price ? '1' : '0');
  q.set('download', download ? '1' : '0');
  return `/retail/v1/bookings/${enc(id)}/voucher?${q}`;
}

/** An API booking's voucher, a PDF opened by a plain link like the retail
    one. It never carries a price (the server refuses price=1), so the URL has
    no price option at all. lang '' = the agency's default language. */
export function apiVoucherURL(itineraryId, { lang = '', download = false } = {}) {
  const q = new URLSearchParams();
  if (lang) q.set('lang', lang);
  q.set('download', download ? '1' : '0');
  return `/retail/v1/api-bookings/${enc(itineraryId)}/voucher?${q}`;
}

/** The proforma and the invoice are PDFs too, opened by plain links.
    lang '' = the agency's default language. */
export function proformaURL(id, { lang = '', download = false } = {}) {
  const q = new URLSearchParams();
  if (lang) q.set('lang', lang);
  q.set('download', download ? '1' : '0');
  return `/retail/v1/bookings/${enc(id)}/proforma?${q}`;
}

export function invoiceURL(id, { download = false } = {}) {
  return `/retail/v1/bookings/${enc(id)}/invoice?download=${download ? '1' : '0'}`;
}

/** A quotation's PDF is opened by a plain link like the voucher. lang ''
    = the agency's default language. */
export function offerPDFURL(id, { lang = '', download = false } = {}) {
  const q = new URLSearchParams();
  if (lang) q.set('lang', lang);
  q.set('download', download ? '1' : '0');
  return `/retail/v1/offers/${enc(id)}/pdf?${q}`;
}

/** The period's bookings as a file (format 'csv' or 'xlsx'), opened by a
    plain <a download> like the voucher: the browser saves the attachment.
    filter is the report's ({from, to, by, agency_id, status}); lang names the
    language of the column headers. */
export function reportExportURL(filter, format, lang = '') {
  return `/retail/v1/reports/bookings?${query({ ...filter, format, lang })}`;
}

/** The My bookings list as a file: filter is the list's own ({q, status, from,
    to, agency_id}); the server applies the same visibility as the list. */
export function bookingsExportURL(filter, format, lang = '') {
  return `/retail/v1/bookings/export?${query({ ...filter, format, lang })}`;
}

/** An agency's ledger as a file, oldest entry first. */
export function ledgerExportURL(agencyId, format, lang = '') {
  return `/retail/v1/agencies/${enc(agencyId)}/ledger/export?${query({ format, lang })}`;
}

/** "?room_indexes=1,2" for a room selection, "" for none (the whole cancel). */
function roomsQuery(roomIndexes) {
  return roomIndexes && roomIndexes.length ? `?room_indexes=${roomIndexes.map((i) => enc(i)).join(',')}` : '';
}

/** A query string of the non-empty values of a filter object. */
function query(filter) {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(filter)) {
    if (v !== undefined && v !== null && v !== '') q.set(k, String(v));
  }
  return q.toString();
}

/** True for the rejection of a fetch the caller aborted on purpose. */
export function isAbort(e) {
  return !!e && (e.name === 'AbortError' || e.code === 20);
}

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

const pad = (n) => String(n).padStart(2, '0');

function toDate(v) {
  if (!v) return null;
  const d = v instanceof Date ? v : new Date(v);
  return isNaN(d) ? null : d;
}

/** The one date format of the retail product, in both languages: dd.mm.yyyy.
    Never the locale's own order and never a month name -- an agency reading
    "05.10.2026" must not have to guess which number is the month. */
export function fmtDate(v) {
  const d = toDate(v);
  return d ? `${pad(d.getDate())}.${pad(d.getMonth() + 1)}.${d.getFullYear()}` : '—';
}

/** A calendar day "YYYY-MM-DD" as a LOCAL Date (new Date("2026-10-19")
    would be UTC midnight, which is the day before west of Greenwich). */
export function parseDay(iso) {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(iso || ''));
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return d.getMonth() === Number(m[2]) - 1 ? d : null;
}

/** The inverse of parseDay: a local Date as "YYYY-MM-DD". */
export function isoDay(d) {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** "YYYY-MM-DD" as dd.mm.yyyy. */
export function fmtDay(iso) { return fmtDate(parseDay(iso)); }

/** Nights between two "YYYY-MM-DD" days; 0 when either is missing or the
    order is wrong. Counted in UTC so a DST change is not a lost night. */
export function nightsBetween(ci, co) {
  const a = parseDay(ci); const b = parseDay(co);
  if (!a || !b) return 0;
  const n = Math.round((Date.UTC(b.getFullYear(), b.getMonth(), b.getDate()) -
    Date.UTC(a.getFullYear(), a.getMonth(), a.getDate())) / 86400000);
  return n > 0 ? n : 0;
}

/** dd.mm.yyyy HH:mm, 24-hour, in the viewer's local time. */
export function fmtDateTime(v) {
  const d = toDate(v);
  return d ? `${fmtDate(d)} ${pad(d.getHours())}:${pad(d.getMinutes())}` : '—';
}

/** fmtDateTime plus the viewer's UTC offset at that moment, for a time the
    reader acts on (a cancellation deadline, a penalty step):
    "08.12.2026 13:00 (GMT+3)". The offset is the date's own, so a daylight
    saving change is right. */
export function fmtDateTimeZone(v) {
  const d = toDate(v);
  if (!d) return '—';
  const off = -d.getTimezoneOffset();
  const abs = Math.abs(off);
  const zone = off === 0 ? 'GMT' : `GMT${off > 0 ? '+' : '-'}${Math.floor(abs / 60)}${abs % 60 ? `:${pad(abs % 60)}` : ''}`;
  return `${fmtDateTime(d)} (${zone})`;
}

export function fmtNumber(n, maxDigits = 2) {
  if (n === null || n === undefined || n === '' || isNaN(Number(n))) return '—';
  return new Intl.NumberFormat(locale(), { maximumFractionDigits: maxDigits }).format(Number(n));
}

/** A retail price: whole units (the server already rounded up per night) and
    an explicit currency code, never a glyph -- "USD 1,240". */
export function fmtMoney(amount, currency) {
  if (amount === null || amount === undefined || isNaN(Number(amount))) return '—';
  const n = new Intl.NumberFormat(locale(), { maximumFractionDigits: 0 }).format(Math.ceil(Number(amount)));
  return currency ? `${currency} ${n}` : n;
}

/** A quotation amount: always two decimals ("USD 1,240.50"); quotations are
    priced to the cent, unlike the whole-unit search prices. */
export function fmtMoney2(amount, currency) {
  if (amount === null || amount === undefined || isNaN(Number(amount))) return '—';
  const n = new Intl.NumberFormat(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(Number(amount));
  return currency ? `${currency} ${n}` : n;
}

/** A card amount, which -- unlike a retail price -- may carry cents (a split
    leaves them on a card): whole units when whole, else exactly two decimals.
    "USD 471" / "USD 470.50". */
export function fmtMoneyExact(amount, currency) {
  if (amount === null || amount === undefined || isNaN(Number(amount))) return '—';
  const v = Math.round(Number(amount) * 100) / 100;
  const digits = Number.isInteger(v) ? 0 : 2;
  const n = new Intl.NumberFormat(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(v);
  return currency ? `${currency} ${n}` : n;
}

/** 12.5 -> "12.5%" (en-GB) / "%12,5" (tr-TR): the language's own placement. */
export function fmtPercent(n) {
  if (n === null || n === undefined || isNaN(Number(n))) return '—';
  return new Intl.NumberFormat(locale(), { style: 'percent', maximumFractionDigits: 2 }).format(Number(n) / 100);
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

const FRIENDLY = {
  network: 'error.network', unauthorized: 'error.unauthorized', forbidden: 'error.forbidden',
  invalid: 'error.invalid', invalid_request: 'error.invalid', not_found: 'error.not_found', conflict: 'error.conflict',
  rate_limited: 'error.rate_limited', rule_violation: 'error.rule_violation',
};

/** An alert: the translated, friendly reading of the code as the title and the
    server's own (English) message underneath, so nothing it said is lost. */
export function errorHTML(err) {
  const code = err instanceof ApiError ? err.code : 'internal';
  const title = t(FRIENDLY[code] || 'error.generic');
  const detail = err instanceof ApiError && err.message && err.code !== 'network' ? err.message : '';
  return `<div class="r-alert r-alert--danger" role="alert">${icon('alert-triangle')}
    <div><strong>${esc(title)}</strong>${detail ? `<p class="r-alert-detail">${esc(detail)}</p>` : ''}</div></div>`;
}

/** Shows an error in a form's error slot and marks the field the server named. */
export function showFormError(form, err) {
  const slot = form.querySelector('[data-error]');
  if (slot) slot.innerHTML = errorHTML(err);
  form.querySelectorAll('[aria-invalid]').forEach((el) => el.removeAttribute('aria-invalid'));
  const field = err && err.field;
  if (!field) { slot?.scrollIntoView({ block: 'nearest' }); return; }
  // The server names nested fields "admin.email"; the form uses the same names.
  const el = form.querySelector(`[name="${CSS.escape(field)}"]`) ||
    form.querySelector(`[name="${CSS.escape(field.split('.').pop())}"]`);
  if (el) { el.setAttribute('aria-invalid', 'true'); el.focus(); }
}

export function clearFormError(form) {
  const slot = form.querySelector('[data-error]');
  if (slot) slot.innerHTML = '';
  form.querySelectorAll('[aria-invalid]').forEach((el) => el.removeAttribute('aria-invalid'));
}

/** The error object a failed search carries ({code, message, field}),
    as an ApiError so it renders like any other refusal. */
export function searchError(e) {
  return new ApiError(200, (e && e.code) || 'internal', (e && e.message) || '', (e && e.field) || '');
}

/** A client-side refusal shaped like a server one, so it renders identically. */
export function localError(key, field) {
  return new ApiError(400, 'invalid', t(key), field);
}

/** Passwords are 10..128 characters (server rule); the check here only saves
    a round trip. */
export function checkPassword(pw, confirm, field = 'password') {
  if (pw.length < 10 || pw.length > 128) return localError('password.length', field);
  if (confirm !== undefined && pw !== confirm) return localError('password.mismatch', 'confirm');
  return null;
}

/** Disables a submit button with a busy label until the promise settles --
    whatever happens, so no spinner outlives its request. */
export async function busy(button, fn) {
  const label = button.innerHTML;
  button.disabled = true;
  button.innerHTML = `<span class="r-spinner" aria-hidden="true"></span><span>${esc(t('common.working'))}</span>`;
  try { return await fn(); } finally { button.disabled = false; button.innerHTML = label; }
}

// ---------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------

/** Inline flags (no image request, no emoji): Turkey and a simplified Union
    Jack. Flag colours are the flags' own, not brand tokens. */
const FLAGS = {
  tr: `<svg class="r-flag" viewBox="0 0 30 20" aria-hidden="true"><rect width="30" height="20" fill="#E30A17"/>
<circle cx="11" cy="10" r="5" fill="#fff"/><circle cx="12.25" cy="10" r="4" fill="#E30A17"/>
<polygon fill="#fff" points="14.80,10.00 16.49,9.41 16.53,7.62 17.61,9.05 19.32,8.53 18.30,10.00 19.32,11.47 17.61,10.95 16.53,12.38 16.49,10.59"/></svg>`,
  en: `<svg class="r-flag" viewBox="0 0 60 30" aria-hidden="true"><rect width="60" height="30" fill="#012169"/>
<path d="M0,0 60,30M60,0 0,30" stroke="#fff" stroke-width="6"/><path d="M0,0 60,30M60,0 0,30" stroke="#C8102E" stroke-width="2"/>
<path d="M30,0V30M0,15H60" stroke="#fff" stroke-width="10"/><path d="M30,0V30M0,15H60" stroke="#C8102E" stroke-width="6"/></svg>`,
};

/** The TR | EN toggle. Buttons carry data-lang; the caller wires the click. */
export function langSwitchHTML(active) {
  return `<div class="r-lang" role="group" aria-label="${esc(t('lang.switch'))}">${['tr', 'en'].map((code) =>
    `<button type="button" class="r-lang-btn" data-lang="${code}" aria-pressed="${code === active}"
       title="${esc(t('lang.' + code))}">${FLAGS[code]}<span>${code.toUpperCase()}</span></button>`).join('')}</div>`;
}

/** Status pill with a fixed mapping, so the vocabulary never drifts. */
export function statusPill(status) {
  const tone = status === 'active' ? 'success' : 'danger';
  return `<span class="r-pill r-pill--${tone}">${esc(t('status.' + status))}</span>`;
}

// Booking statuses (migration 0047's CHECK, widened by 0061) and their pill tones; the
// bstatus.* keys are pinned by retail_web_test.go.
export const BOOKING_STATUSES = ['pending', 'confirmed', 'on_request', 'failed', 'cancelling', 'cancel_review', 'cancelled'];
const BOOKING_TONES = {
  pending: 'info', confirmed: 'success', on_request: 'warning', failed: 'danger', cancelling: 'warning', cancel_review: 'warning', cancelled: 'neutral',
};

export function bookingStatusPill(status, confirming = false) {
  // A pending booking being confirmed with the supplier (the server's
  // `confirming`, contract §4.13) reads "Confirming", never "On request".
  if (confirming && status === 'pending') {
    return `<span class="r-pill r-pill--info" data-confirming>${esc(t('booking.confirming'))}</span>`;
  }
  return `<span class="r-pill r-pill--${BOOKING_TONES[status] || 'neutral'}">${esc(t('bstatus.' + status))}</span>`;
}

// Card authorisation statuses (internal/payments Status*); the pstatus.* keys
// are pinned by retail_web_test.go.
export const PAYMENT_PART_STATUSES = [
  'requires_payment_method', 'requires_action', 'processing', 'requires_capture', 'succeeded', 'canceled',
];
const PAYMENT_TONES = {
  requires_payment_method: 'warning', requires_action: 'warning', processing: 'info', requires_capture: 'info',
  succeeded: 'success', canceled: 'neutral',
};

export function paymentPartPill(status) {
  if (!PAYMENT_PART_STATUSES.includes(status)) return '';
  return `<span class="r-pill r-pill--${PAYMENT_TONES[status]}">${esc(t('pstatus.' + status))}</span>`;
}

// Ledger kinds (db.RetailLedger*); the ledger.* keys are pinned the same way.
export const LEDGER_KINDS = ['booking', 'booking_reversal', 'cancel_refund', 'payment', 'adjustment'];

export function ledgerKindLabel(kind) { return t('ledger.' + kind); }

// The e-mails the retail module records (migration 0050's CHECK, the Go
// constants retail.Notify*) and their delivery outcomes; the notif.* and
// nstatus.* keys are pinned by retail_web_test.go.
export const NOTIFICATION_KINDS = [
  'booking_confirmed', 'booking_on_request', 'booking_supplier_confirmed', 'booking_cancelled', 'booking_rooms_cancelled', 'booking_changed', 'credit_low', 'voucher_shared', 'invoice_uploaded', 'offer_sent', 'booking_failed',
];
export const NOTIFICATION_STATUSES = ['sent', 'failed', 'skipped'];
const NOTIFICATION_TONES = { sent: 'success', failed: 'danger', skipped: 'neutral' };

export function notificationKindLabel(kind) {
  return NOTIFICATION_KINDS.includes(kind) ? t('notif.' + kind) : kind;
}

export function notificationStatusPill(status) {
  if (!NOTIFICATION_STATUSES.includes(status)) return '';
  return `<span class="r-pill r-pill--${NOTIFICATION_TONES[status]}">${esc(t('nstatus.' + status))}</span>`;
}

/** A signed money amount: "+USD 1,240" / "−USD 300". */
export function fmtSignedMoney(amount, currency) {
  const n = Number(amount);
  if (!Number.isFinite(n)) return '—';
  const sign = n > 0 ? '+' : n < 0 ? '−' : '';
  return `${sign}${fmtMoney(Math.abs(n), currency)}`;
}

export function roleName(role) { return t('role.' + role); }

export function languageName(code) { return code ? t('lang.' + code) : t('lang.agencyDefault'); }

/** Agencies in tree order (each parent followed by its children, by name),
    whatever order the server sent them in. */
export function treeOrder(agencies) {
  const ids = new Set(agencies.map((a) => a.id));
  const kids = new Map();
  for (const a of agencies) {
    const p = a.parent_id != null && ids.has(a.parent_id) ? a.parent_id : null;
    if (!kids.has(p)) kids.set(p, []);
    kids.get(p).push(a);
  }
  for (const list of kids.values()) list.sort((x, y) => x.name.localeCompare(y.name));
  const out = [];
  const walk = (p) => (kids.get(p) || []).forEach((a) => { out.push(a); walk(a.id); });
  walk(null);
  return out;
}

/** <option>s for an agency picker, indented by depth. */
export function agencyOptions(agencies, selected) {
  return treeOrder(agencies).map((a) =>
    `<option value="${a.id}"${String(a.id) === String(selected) ? ' selected' : ''}>${
      '  '.repeat(a.depth || 0)}${a.depth ? '└ ' : ''}${esc(a.name)}</option>`).join('');
}

/** A modal built on <dialog>: in-page, focus-trapped by the browser, closed by
    Esc. Returns the dialog element; it removes itself when closed. */
export function openDialog(title, bodyHTML, { onClose } = {}) {
  const dlg = document.createElement('dialog');
  dlg.className = 'r-dialog';
  dlg.setAttribute('aria-label', title);
  dlg.innerHTML = `<div class="r-dialog-head"><h2>${esc(title)}</h2>
    <button type="button" class="r-btn r-btn--ghost r-btn--icon" data-close aria-label="${esc(t('common.close'))}">${icon('x')}</button></div>
    <div class="r-dialog-body">${bodyHTML}</div>`;
  document.body.append(dlg);
  dlg.addEventListener('click', (e) => {
    if (e.target.closest('[data-close]')) dlg.close();
  });
  dlg.addEventListener('close', () => { dlg.remove(); onClose?.(); });
  dlg.showModal();
  return dlg;
}

/** Brief confirmation that a save worked; screen readers hear it too.
    { warn: true } is for a save that only partly worked. */
export function toast(message, { warn = false } = {}) {
  let host = document.getElementById('r-toast');
  if (!host) {
    host = document.createElement('div');
    host.id = 'r-toast';
    host.className = 'r-toast';
    host.setAttribute('role', 'status');
    host.setAttribute('aria-live', 'polite');
    document.body.append(host);
  }
  host.innerHTML = `${icon(warn ? 'alert-triangle' : 'check-circle')}<span>${esc(message)}</span>`;
  host.classList.add('is-on');
  clearTimeout(host._timer);
  host._timer = setTimeout(() => host.classList.remove('is-on'), 3200);
}

export function loadingHTML() {
  return `<div class="r-loading"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('common.loading'))}</span></div>`;
}
