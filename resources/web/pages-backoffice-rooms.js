/* ============================================================================
   pages-backoffice-rooms.js — partial cancellation in the back-office
   ----------------------------------------------------------------------------
   Cancelling some rooms of a multi-room booking and keeping the rest, from the
   operator's side (owner decisions 2026-11-30):

     roomCancelGate(…)              whether the drawer offers "Cancel rooms",
                                    and the reason when it does not
     renderRoomsSection(…)          the drawer's per-room status list
     openRoomCancelDialog(…)        pick rooms → quote → reason → confirm: a
                                    REAL supplier cancel through the partner
                                    endpoint (DELETE /api/v1/bookings/{id}
                                    ?room_indexes=), never a local mark
     renderRoomCancellationsTab(…)  the "Room cancellations" work list
                                    (/admin/backoffice?tab=room-cancellations)
     openSettleRoomCancellationDialog(…)  settle an unknown outcome or a
                                    stale claim, with a mandatory note

   Everything here is operator-only: the back-office itself is, and the
   server refuses a viewer on every route these call. The gate below only
   decides what the drawer OFFERS; the server decides what happens, and every
   refusal it can answer is mapped to operator wording (roomCancelError).
   Loaded with pages-backoffice.js, never from an eager module.
   ========================================================================== */

import {
  $, $$, api, esc, icon, fmtMoney, fmtNumber, fmtDateTime, humanize, alertStrip, emptyState, errorState,
  skeletonLines, openOverlay, openConfirm, toast, isRoomCancelled,
} from './core.js';
import { openBookingDrawer } from './pages-backoffice-drawer.js';

/** A room's index as people read it: 0-based on the wire, "Room 1" on screen. */
const roomLabel = (idx) => `Room ${Number(idx) + 1}`;
const roomList = (indexes) => (indexes || []).map(roomLabel).join(', ');

/** Who owns the booking: a retail agency, an API client (its key), or the portal. */
export function bookingOwner(b) {
  const id = String((b && b.client_id) || '');
  if (id.startsWith('retail:agency:')) return { kind: 'retail', id };
  if (id) return { kind: 'api_client', id };
  return { kind: 'portal', id: '' };
}

/** The latest room-cancellation row of each room index (rows arrive oldest first). */
function latestRowByRoom(rows) {
  const byRoom = new Map();
  for (const r of rows || []) byRoom.set(Number(r.room_index), r);
  return byRoom;
}

/** A row still holding a room: in flight, or waiting for an operator. */
const isOpenRow = (r) => r && (r.status === 'claimed' || r.status === 'unknown');

/**
 * Whether the drawer offers "Cancel rooms", and why not. Decided only from what
 * the drawer already reads — the back-office booking, the supplier capability
 * matrix (`partial_cancellation`) and the booking's room-cancellation rows —
 * and mirroring the server's own refusals (internal/booking/cancel_rooms.go),
 * which still decide. `show: false` hides the control (a single-room or
 * cancelled booking has nothing to cancel room by room); `reason` is the text
 * a disabled control carries.
 */
export function roomCancelGate(b, m, rcRows) {
  const rooms = b.rooms || [];
  if (String(b.status || '').toUpperCase() === 'CANCELLED') return { show: false };
  if (rooms.length <= 1) {
    if (Number(b.room_count) > 1) {
      return { show: true, enabled: false, reason: 'This booking has no per-room breakdown, so its rooms cannot be cancelled one by one.' };
    }
    return { show: false };
  }
  const live = rooms.filter((r) => !isRoomCancelled(r));
  if (live.length <= 1) {
    return { show: true, enabled: false, reason: 'Only one room is still live. Use Execute Cancellation to cancel it.' };
  }
  const status = String(b.status || '').toUpperCase();
  if (status === 'PENDING') {
    return {
      show: true, enabled: false,
      reason: 'The booking is still PENDING confirmation from the supplier. Rooms can be cancelled one by one once it is CONFIRMED.',
    };
  }
  if (status !== 'CONFIRMED') {
    return { show: true, enabled: false, reason: `Only a CONFIRMED booking can have rooms cancelled one by one (this one is ${status || 'unknown'}).` };
  }
  if (!m.caps.partial_cancellation) {
    return {
      show: true, enabled: false,
      reason: `${m.supplierName} does not support partial cancellation, or the Partial Cancellation capability is off for it in Supplier Config.`,
    };
  }
  const activeLines = (m.lines || []).filter((l) => l.is_active !== false && l.status !== 'CANCELLED');
  if (activeLines.length !== 1) {
    return {
      show: true, enabled: false,
      reason: activeLines.length === 0
        ? 'The booking has no active supplier line to cancel rooms on.'
        : `The booking is spread over ${activeLines.length} active supplier lines; rooms can be cancelled one by one only on a single-line booking.`,
    };
  }
  if (rcRows === null) {
    return { show: true, enabled: false, reason: 'The room-cancellation history could not be read; reopen the booking to try again.' };
  }
  if ((rcRows || []).some(isOpenRow)) {
    return {
      show: true, enabled: false,
      reason: 'A room cancellation on this booking is in flight or awaiting settlement (see Rooms above). Settle it first.',
    };
  }
  return { show: true, enabled: true, reason: '' };
}

/* --------------------------------------------------------------------------
   Per-room status in the drawer
   -------------------------------------------------------------------------- */

function money(amount, currency) {
  return amount === null || amount === undefined || amount === '' ? 'Unknown' : fmtMoney(amount, currency);
}

/** The badge (and caption) of one room: Active, Cancelled, Cancelling…, Outcome unknown. */
function roomStatusHTML(room, row, currency) {
  if (isRoomCancelled(room)) {
    const parts = [];
    if (room.cancelled_at) parts.push(fmtDateTime(room.cancelled_at));
    if (room.refund_amount != null) parts.push(`refund ${fmtMoney(room.refund_amount, currency)}`);
    if (room.penalty_amount != null) parts.push(`penalty ${fmtMoney(room.penalty_amount, currency)}`);
    return `<span class="ab-badge ab-badge--danger">${icon('x', 'ab-i--xs')} Cancelled</span>
      ${parts.length ? `<span class="ab-caption ab-muted">${esc(parts.join(' · '))}</span>` : ''}`;
  }
  if (row && row.status === 'unknown') {
    return `<span class="ab-badge ab-badge--warning">${icon('alert-triangle', 'ab-i--xs')} Outcome unknown — settle</span>`;
  }
  if (row && row.status === 'claimed') {
    return row.stale
      ? `<span class="ab-badge ab-badge--warning">${icon('clock', 'ab-i--xs')} Cancelling… (stale) — settle</span>`
      : `<span class="ab-badge ab-badge--info">${icon('clock', 'ab-i--xs')} Cancelling…</span>`;
  }
  return `<span class="ab-badge ab-badge--success">${icon('check', 'ab-i--xs')} Active</span>`;
}

function roomFacts(r, currency) {
  const occupants = [`${Number(r.adults) || 0} adult${Number(r.adults) === 1 ? '' : 's'}`];
  const kids = (r.children_ages || []).length;
  if (kids) occupants.push(`${kids} child${kids === 1 ? '' : 'ren'}`);
  const facts = [r.room_name || r.room_id || 'Room', occupants.join(', ')];
  if (Number(r.total_amount) > 0) facts.push(fmtMoney(r.total_amount, currency));
  return facts.filter(Boolean).join(' · ');
}

/**
 * The drawer's Rooms card for a multi-room booking: every room with its
 * status, and a Settle button on a room whose cancellation waits for an
 * operator. '' for a booking of one room (nothing to show room by room).
 * `rcRows` null means the per-booking read failed.
 */
export function renderRoomsSection(b, rcRows, gate) {
  const rooms = b.rooms || [];
  if (rooms.length <= 1) return '';
  const latest = latestRowByRoom(rcRows);
  // A second trigger of the same dialog (operators look for it here): same
  // gate, same disabled reason (the paragraph under the Cancellation card's
  // button, which both describe), wired by attachRoomsSection's caller.
  const trigger = gate && gate.show
    ? `<button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-cancel-rooms${gate.enabled ? ''
      : ` disabled aria-disabled="true" aria-describedby="bo-cancel-rooms-why" title="${esc(gate.reason)}"`}>${icon('bed')}<span>Cancel rooms</span></button>`
    : '';
  return `
        <div class="ab-card ab-card--pad" id="bo-rooms">
          <div class="ab-stack-3">
            <div class="ab-pagehead-row">
              <div>
                <h4 class="ab-heading-icon">${icon('bed', 'ab-i--sm')} Rooms</h4>
                <p class="ab-caption ab-muted">Each room of the booking and whether it is still live.</p>
              </div>
              <div class="ab-inline ab-wrap">
                <span class="ab-badge ab-badge--outline">${rooms.filter((r) => !isRoomCancelled(r)).length} of ${rooms.length} live</span>
                ${trigger}
              </div>
            </div>
            ${rcRows === null ? alertStrip('The room-cancellation history could not be read; in-flight or unknown cancellations are not shown.', 'warning') : ''}
            <div class="ab-stack-2">
              ${rooms.map((r, i) => {
                const idx = r.room_index != null ? Number(r.room_index) : i;
                const row = latest.get(idx);
                return `
                <div class="ab-pagehead-row ab-pagehead-row--center bo-inset" data-room-row="${idx}">
                  <div class="ab-stack-1">
                    <span class="ab-td-strong">${esc(roomLabel(idx))}</span>
                    <span class="ab-caption ab-muted">${esc(roomFacts(r, b.currency))}</span>
                  </div>
                  <div class="ab-inline ab-wrap">
                    ${roomStatusHTML(r, isRoomCancelled(r) ? null : row, b.currency)}
                    ${!isRoomCancelled(r) && row && row.settleable
                      ? `<button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-room-settle="${esc(String(row.id))}">${icon('check')}<span>Settle</span></button>`
                      : ''}
                  </div>
                </div>`;
              }).join('')}
            </div>
          </div>
        </div>`;
}

/** Wire the Settle buttons of renderRoomsSection. */
export function attachRoomsSection(container, rcRows, onDone) {
  $$('[data-room-settle]', container).forEach((btn) => {
    const row = (rcRows || []).find((r) => String(r.id) === btn.dataset.roomSettle);
    if (row) btn.addEventListener('click', () => openSettleRoomCancellationDialog(row, onDone));
  });
}

/* --------------------------------------------------------------------------
   Server refusals → operator wording
   -------------------------------------------------------------------------- */

/**
 * What a refused room cancel (or its quote) means to an operator, keyed on
 * the §2 envelope's details.reason (internal/booking/cancel_rooms.go's error
 * table). `held: true` marks the one answer that leaves rooms waiting in the
 * Room cancellations work list.
 */
export function roomCancelError(err) {
  const d = (err && err.details) || {};
  if (d.cancellation_outcome === 'unknown') {
    const outcomes = (d.rooms || []).map((r) => `${roomLabel(r.room_index)}: ${humanize(r.outcome || 'unknown')}`).join('; ');
    return {
      held: true,
      title: 'Supplier outcome unknown',
      message: 'The supplier did not confirm whether the rooms were cancelled. They are held for settlement in Back-office → Room cancellations: '
        + 'check with the supplier, then settle each room there. Do not cancel them again.'
        + (outcomes ? ` (${outcomes})` : ''),
    };
  }
  const reasons = {
    partial_cancellation_not_supported: [
      'Partial cancellation not supported',
      'This booking\'s supplier cannot cancel single rooms (or the Partial Cancellation capability is off for it, or the booking has no per-room breakdown). Cancel the whole booking instead.',
    ],
    partial_cancellation_not_allowed: [
      'Supplier refuses a partial cancel',
      'The supplier does not allow single rooms of this booking to be cancelled. Cancel the whole booking, or take it up with the supplier.',
    ],
    already_cancelled: [
      'Room already cancelled',
      `${d.room_indexes && d.room_indexes.length ? `${roomList(d.room_indexes)} ${d.room_indexes.length === 1 ? 'is' : 'are'}` : 'Some selected rooms are'} already cancelled. Reopen the booking and select live rooms only.`,
    ],
    change_in_progress: [
      'Booking change in progress',
      'An amendment (rebook) is open on this booking. It can be cancelled once the amendment completes or fails — see the Amendments tab.',
    ],
    booking_pending_confirmation: [
      'Booking still pending',
      'The booking is still PENDING confirmation from the supplier. Single rooms can be cancelled once it is CONFIRMED.',
    ],
    cancellation_in_progress: [
      'Cancellation already in progress',
      'Another cancellation of this booking is in flight. Wait a minute, then reopen the booking.',
    ],
    booking_not_active: [
      'Booking not active',
      'The booking is no longer active: it is cancelled or has no active supplier line.',
    ],
    multiple_supplier_lines: [
      'Several supplier lines',
      'The booking is spread over several supplier lines; rooms can be cancelled one by one only on a single-line booking.',
    ],
    retail_booking_room_cancellation_not_supported: [
      'Retail booking',
      'Only an operator can cancel single rooms of a retail agency booking.',
    ],
  };
  const hit = reasons[d.reason];
  if (hit) return { held: false, title: hit[0], message: hit[1] };
  // "Refused" only when the server said no (a 4xx, or a reason this map does
  // not know yet); a 5xx or a request that never got an answer "failed".
  const status = Number(err && err.status) || 0;
  const refused = Boolean(d.reason) || (status >= 400 && status < 500);
  return {
    held: false,
    title: refused ? 'Cancellation refused' : 'Cancellation failed',
    message: (err && err.message) || 'The cancellation failed.',
  };
}

/* --------------------------------------------------------------------------
   The whole cancel ("Execute Cancellation") of a partly cancelled booking
   -------------------------------------------------------------------------- */

/** The live rooms of a booking, as "Room 1, Room 3". */
function liveRoomList(b) {
  return roomList((b.rooms || [])
    .map((r, i) => ({ r, idx: r.room_index != null ? Number(r.room_index) : i }))
    .filter(({ r }) => !isRoomCancelled(r))
    .map(({ idx }) => idx));
}

/**
 * A cancel or quote answer that covers a partly cancelled booking states the
 * CUMULATIVE refund (contract §4.5 "Cancelling some rooms": rooms cancelled
 * earlier are listed with already_cancelled). This splits it into what this
 * request refunds and what earlier rooms already did. null when the answer
 * carries no such room (nothing to split).
 */
export function refundSplit(answer) {
  const rooms = (answer && answer.rooms) || [];
  if (!rooms.some((r) => r.already_cancelled)) return null;
  const sum = (list) => Math.round(list.reduce((s, r) => s + (Number(r.refund_amount) || 0), 0) * 100) / 100;
  return {
    now: sum(rooms.filter((r) => !r.already_cancelled)),
    earlier: sum(rooms.filter((r) => r.already_cancelled)),
    total: Number(answer.refund_amount) || 0,
  };
}

/** The confirmation text of Execute Cancellation. */
export function wholeCancelConfirmText(b, partly) {
  if (!partly) {
    return `Cancelling ${b.itinerary_id} cancels every active fulfillment line on it and cannot be undone. `
      + 'The refund is whatever the penalty quote returns.';
  }
  const live = liveRoomList(b);
  return `Some rooms of ${b.itinerary_id} are already cancelled. This cancels the remaining rooms`
    + `${live ? ` (${live})` : ''} and the booking becomes CANCELLED; it cannot be undone. `
    + 'The refund the answer states is the whole booking\'s, including what the rooms cancelled earlier already refunded.';
}

/** The success toast of Execute Cancellation. */
export function wholeCancelResultText(res, partly) {
  const cur = res.currency;
  const split = refundSplit(res);
  if (split) {
    const cancelled = res.cancelled_room_indexes || [];
    return `Remaining rooms cancelled${cancelled.length ? ` (${roomList(cancelled)})` : ''}. `
      + `Refund for them: ${fmtMoney(split.now, cur)}; total refunded on the booking: ${fmtMoney(split.total, cur)}.`;
  }
  if (partly) {
    return `Booking cancelled. Total refunded on the booking, including rooms cancelled earlier: ${fmtMoney(res.refund_amount, cur)}.`;
  }
  return `Booking cancelled. Refund: ${fmtMoney(res.refund_amount, cur)}`;
}

/* --------------------------------------------------------------------------
   The Cancel rooms dialog
   -------------------------------------------------------------------------- */

const CANCEL_REASONS = [
  'Guest request',
  'Duplicate booking',
  'Property unable to honour the rate',
  'Supplier request',
];

/** The per-room quote table and its totals (GET cancel-penalties?room_indexes=). */
function quoteHTML(q, currency) {
  const cur = q.currency || currency;
  const rows = q.rooms || [];
  const penalty = Number(q.penalty_amount) || 0;
  return `
    <div class="ab-stack-3" data-room-quote>
      ${penalty > 0
        ? alertStrip(`Cancelling now costs a penalty of ${fmtMoney(q.penalty_amount, cur)}; the client is refunded ${fmtMoney(q.refund_amount, cur)}.`, 'warning', 'Penalty applies')
        : alertStrip(`Cancelling these rooms now is free; the client is refunded ${fmtMoney(q.refund_amount, cur)}.`, 'success', 'Free cancellation')}
      ${rows.length ? `
      <div class="ab-tablewrap">
        <table class="ab-table">
          <thead><tr><th>Room</th><th class="ab-num">Penalty</th><th class="ab-num">Refund</th><th>Free until</th></tr></thead>
          <tbody>
            ${rows.map((r) => `
              <tr>
                <td data-label="Room">${esc(roomLabel(r.room_index))}${r.already_cancelled ? ' <span class="ab-caption ab-muted">already cancelled</span>' : ''}</td>
                <td class="ab-num" data-label="Penalty"><span class="${Number(r.penalty_amount) > 0 ? 'ab-danger' : ''}">${esc(fmtMoney(r.penalty_amount, cur))}</span></td>
                <td class="ab-num" data-label="Refund"><span class="ab-success">${esc(fmtMoney(r.refund_amount, cur))}</span></td>
                <td data-label="Free until">${esc(r.cancel_deadline && new Date(r.cancel_deadline).getTime() > Date.now()
                  ? fmtDateTime(r.cancel_deadline)
                  // A deadline not in the future is no free window (charged from booking or since then).
                  : (Number(r.penalty_amount) > 0 || r.cancel_deadline ? 'Penalty applies now' : 'Not stated'))}</td>
              </tr>`).join('')}
            <tr class="ab-td-strong">
              <td data-label="Room">Total</td>
              <td class="ab-num" data-label="Penalty"><span class="${penalty > 0 ? 'ab-danger' : ''}">${esc(fmtMoney(q.penalty_amount, cur))}</span></td>
              <td class="ab-num" data-label="Refund"><span class="ab-success">${esc(fmtMoney(q.refund_amount, cur))}</span></td>
              <td></td>
            </tr>
          </tbody>
        </table>
      </div>` : ''}
      ${q.message ? `<p class="ab-caption ab-muted">${esc(q.message)}</p>` : ''}
    </div>`;
}

/** What an operator is told about the retail side of a room cancel. */
const RETAIL_ROOM_NOTE = {
  settled: 'The retail agency was refunded for these rooms and notified.',
  pending: 'The retail agency has NOT been refunded yet: use "Settle retail refund" on this booking.',
  review: 'The retail booking is under cancellation review; its refund was not settled.',
};

/** The outcome of a successful cancel, shown in the dialog before it closes. */
function resultHTML(res, b) {
  const cur = res.currency || b.currency;
  const cancelled = res.cancelled_room_indexes || [];
  const whole = String(res.status || '').toUpperCase() === 'CANCELLED';
  const lines = [];
  lines.push(cancelled.length ? `Cancelled at the supplier: ${roomList(cancelled)}.` : 'The booking was cancelled at the supplier.');
  lines.push(`Refund to the client: ${fmtMoney(res.refund_amount, cur)}${Number(res.penalty_amount) > 0 ? ` (penalty ${fmtMoney(res.penalty_amount, cur)})` : ''}.`);
  if (whole) {
    lines.push('No room is left: the booking is now CANCELLED.');
  } else if (res.active_room_count != null) {
    lines.push(`${fmtNumber(res.active_room_count)} room${Number(res.active_room_count) === 1 ? '' : 's'} still live`
      + `${res.active_total_amount != null ? `, worth ${fmtMoney(res.active_total_amount, cur)}` : ''}.`);
  }
  // A retail-owned booking answers retail_settlement: anything but settled
  // means the agency still has to be refunded, so the strip warns.
  const retail = res.retail_settlement;
  if (retail) lines.push(RETAIL_ROOM_NOTE[retail] || `Retail settlement: ${retail}.`);
  return `<div data-room-result>${alertStrip(lines.join(' '), !retail || retail === 'settled' ? 'success' : 'warning', 'Rooms cancelled')}</div>`;
}

/**
 * Pick rooms → Get quote → reason → confirm. The cancel is the partner
 * endpoint itself, reached with the operator's portal session (the same call
 * the whole cancel makes), so the supplier is really asked; nothing is marked
 * cancelled locally. `onDone` reloads the drawer once something changed.
 */
export function openRoomCancelDialog(b, onDone) {
  const rooms = (b.rooms || []).map((r, i) => ({ ...r, idx: r.room_index != null ? Number(r.room_index) : i }));
  const live = rooms.filter((r) => !isRoomCancelled(r));
  const anyCancelled = rooms.length !== live.length;
  const owner = bookingOwner(b);
  let changed = false;

  openOverlay({
    title: `Cancel rooms — ${b.itinerary_id}`,
    wide: true,
    body: `<form id="rc-form" class="ab-stack-4" novalidate>
      ${owner.kind === 'api_client'
        ? `<div data-api-client-notice>${alertStrip(
          `This booking belongs to API client ${owner.id}. The client sees the cancelled rooms in its booking read and receives a booking.rooms_cancelled push.`,
          'info', 'API client booking')}</div>`
        : ''}
      <fieldset class="ab-stack-1" style="border:0;padding:0;margin:0;min-width:0">
        <legend class="ab-td-strong">Rooms to cancel</legend>
        ${rooms.map((r) => isRoomCancelled(r)
          ? `<div class="ab-check ab-muted"><input type="checkbox" disabled aria-label="${esc(roomLabel(r.idx))} (cancelled)">
              <span class="ab-check-label">${esc(roomLabel(r.idx))} · ${esc(roomFacts(r, b.currency))} · already cancelled</span></div>`
          : `<label class="ab-check"><input type="checkbox" name="room" value="${r.idx}" data-room-pick>
              <span class="ab-check-label">${esc(roomLabel(r.idx))} · ${esc(roomFacts(r, b.currency))}</span></label>`).join('')}
      </fieldset>
      <div id="rc-all-note"></div>
      <div class="ab-btnrow">
        <button type="button" class="ab-btn ab-btn--outline" id="rc-quote-btn" disabled>${icon('dollar-sign')}<span>Get quote</span></button>
      </div>
      <div id="rc-quote"><p class="ab-caption ab-muted">Select rooms, then get the supplier's penalty and refund for them before cancelling.</p></div>
      <div class="ab-field">
        <label for="rc-reason">Reason</label>
        <select class="ab-select" id="rc-reason" name="reason">
          ${CANCEL_REASONS.map((r) => `<option value="${esc(r)}">${esc(r)}</option>`).join('')}
          <option value="__other">Other — type a reason</option>
        </select>
      </div>
      <div class="ab-field" id="rc-other-wrap" hidden>
        <label for="rc-other">Custom reason</label>
        <input class="ab-input" id="rc-other" type="text" maxlength="200" placeholder="Why are these rooms being cancelled?">
      </div>
      <div id="rc-error"></div>
    </form>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Close</button>
      <button type="submit" form="rc-form" class="ab-btn ab-btn--danger" id="rc-go" disabled>${icon('x')}<span>Cancel selected rooms</span></button>`,
    onClose: () => { if (changed && onDone) onDone(); },
    onMount: (h) => {
      const form = $('#rc-form', h.body);
      const quoteBtn = $('#rc-quote-btn', h.body);
      const go = $('#rc-go', h.host);
      const quoteBox = $('#rc-quote', h.body);
      const errBox = $('#rc-error', h.body);
      const sel = $('#rc-reason', h.body);
      const otherWrap = $('#rc-other-wrap', h.body);
      let quoted = null; // { key, indexes, quote }

      const picked = () => $$('[data-room-pick]', h.body).filter((c) => c.checked).map((c) => Number(c.value));
      // Every live room selected on a booking with none cancelled yet IS the
      // whole cancel, so it goes as one (no room_indexes); finishing a partly
      // cancelled booking names the remaining rooms, which the server accepts.
      const sendIndexes = (indexes) => (!anyCancelled && indexes.length === live.length ? undefined : indexes);

      const refresh = () => {
        const idx = picked();
        quoteBtn.disabled = idx.length === 0;
        const all = idx.length > 0 && idx.length === live.length;
        $('#rc-all-note', h.body).innerHTML = all
          ? alertStrip(anyCancelled
            ? 'You selected every remaining room: this cancels the rest of the booking, which becomes CANCELLED.'
            : 'You selected every room: this cancels the whole booking, the same as Execute Cancellation.', 'warning')
          : '';
        if (quoted && quoted.key !== idx.join(',')) {
          quoted = null;
          quoteBox.innerHTML = '<p class="ab-caption ab-muted">The selection changed: get the quote again.</p>';
        }
        go.disabled = !quoted;
      };
      $$('[data-room-pick]', h.body).forEach((c) => c.addEventListener('change', refresh));
      sel.addEventListener('change', () => {
        otherWrap.hidden = sel.value !== '__other';
        if (!otherWrap.hidden) $('#rc-other', h.body).focus();
      });

      quoteBtn.addEventListener('click', async () => {
        const idx = picked();
        if (!idx.length) return;
        errBox.innerHTML = '';
        quoteBox.innerHTML = skeletonLines(2, ['100%', '70%']);
        quoteBtn.disabled = true;
        try {
          const q = await api.cancelPenalties(b.itinerary_id, sendIndexes(idx));
          quoted = { key: idx.join(','), indexes: idx, quote: q };
          quoteBox.innerHTML = quoteHTML(q, b.currency);
        } catch (err) {
          const e = roomCancelError(err);
          quoteBox.innerHTML = alertStrip(e.message, 'danger', e.title);
        } finally {
          quoteBtn.disabled = picked().length === 0;
          go.disabled = !quoted;
        }
      });

      form.addEventListener('submit', (e) => {
        e.preventDefault();
        if (!quoted) return;
        const reason = sel.value === '__other' ? $('#rc-other', h.body).value.trim() : sel.value;
        if (!reason) {
          errBox.innerHTML = alertStrip('Give a reason so the cancellation is auditable.', 'warning');
          return;
        }
        const { indexes, quote } = quoted;
        const cur = quote.currency || b.currency;
        openConfirm({
          title: `Cancel ${roomList(indexes)}`,
          body: `${roomList(indexes)} of ${b.itinerary_id} will be cancelled at the supplier. `
            + `Penalty ${fmtMoney(quote.penalty_amount, cur)}, refund to the client ${fmtMoney(quote.refund_amount, cur)}. This cannot be undone.`,
          confirmLabel: `Cancel ${indexes.length} room${indexes.length === 1 ? '' : 's'}`,
          confirmIcon: 'x',
          irreversible: true,
          onConfirm: async () => {
            go.disabled = true;
            quoteBtn.disabled = true;
            $('span', go).textContent = 'Cancelling…';
            errBox.innerHTML = '';
            try {
              const res = await api.cancelBooking(b.itinerary_id, reason, sendIndexes(indexes));
              changed = true;
              form.innerHTML = resultHTML(res, b);
              go.hidden = true;
              toast('Rooms cancelled', 'success');
            } catch (err) {
              const m = roomCancelError(err);
              if (m.held) changed = true;
              errBox.innerHTML = alertStrip(m.message, m.held ? 'warning' : 'danger', m.title);
              $('span', go).textContent = 'Cancel selected rooms';
              go.disabled = m.held;
              quoteBtn.disabled = m.held || picked().length === 0;
            }
          },
        });
      });
    },
  });
}

/* --------------------------------------------------------------------------
   Settle a room cancellation (unknown outcome / stale claim)
   -------------------------------------------------------------------------- */

function settleError(err) {
  const d = (err && err.details) || {};
  if (d.reason === 'already_settled') return 'This room cancellation was already settled (by someone else, or a moment ago). The list is refreshed.';
  if (d.reason === 'claim_in_flight') {
    const s = Number(d.retry_after_sec);
    return `The cancellation is still in flight at the supplier; try again in ${s > 0 ? `${s} s` : 'a moment'}.`;
  }
  if (err && err.status === 404) return 'This room cancellation no longer exists. The list is refreshed.';
  return (err && err.message) || 'Settling failed.';
}

/**
 * Settle one room cancellation: cancelled at the supplier, or not cancelled.
 * The partner figures are never typed here — the server uses the ones stored
 * on the row (an unknown outcome) or our policy at request time (a stale
 * claim); the supplier's figures are optional, for the record.
 */
export function openSettleRoomCancellationDialog(row, onDone) {
  const cur = row.currency;
  const owner = row.owner_kind === 'api_client' || (row.client_id && !String(row.client_id).startsWith('retail:agency:'))
    ? 'The API client is pushed booking.rooms_cancelled and sees the room cancelled in its booking read.'
    : 'The booking owner sees the room cancelled in its booking read.';
  const overlay = openOverlay({
    title: `Settle ${roomLabel(row.room_index)} — ${row.itinerary_id}`,
    body: `
      <form id="rcs-form" class="ab-stack-4 bo-wrap" novalidate>
        <div class="ab-card ab-card--pad bo-inset">
          <p class="ab-body-sm">
            ${esc(row.hotel_name || 'Hotel')} · ${esc(roomLabel(row.room_index))} ·
            ${row.status === 'unknown' ? 'the supplier\'s answer was unknown' : 'the cancel request never finished (stale claim)'}.
            Requested by <span class="ab-mono">${esc(row.requested_by || '—')}</span> (${esc(row.channel || '—')}) on ${esc(fmtDateTime(row.created_at))}.
          </p>
          ${row.reason ? `<p class="ab-caption ab-muted">Reason: ${esc(row.reason)}</p>` : ''}
          ${row.error_message ? `<p class="ab-caption ab-muted">Error: ${esc(row.error_message)}</p>` : ''}
        </div>
        <fieldset class="ab-stack-1" style="border:0;padding:0;margin:0;min-width:0">
          <legend class="ab-td-strong">Outcome</legend>
          <label class="ab-check"><input type="radio" name="outcome" value="cancelled" checked>
            <span class="ab-check-label">Cancelled at the supplier</span></label>
          <label class="ab-check"><input type="radio" name="outcome" value="not_cancelled">
            <span class="ab-check-label">Not cancelled — the room is still booked at the supplier</span></label>
        </fieldset>
        <div id="rcs-effect"></div>
        <div class="ab-searchgrid" id="rcs-supplier">
          <div class="ab-field">
            <label for="rcs-srefund">Supplier refund (optional)</label>
            <input class="ab-input" id="rcs-srefund" type="number" min="0" step="0.01" inputmode="decimal">
          </div>
          <div class="ab-field">
            <label for="rcs-spenalty">Supplier penalty (optional)</label>
            <input class="ab-input" id="rcs-spenalty" type="number" min="0" step="0.01" inputmode="decimal">
          </div>
          <div class="ab-field">
            <label for="rcs-scur">Supplier currency</label>
            <input class="ab-input ab-mono" id="rcs-scur" type="text" maxlength="3" placeholder="e.g. USD" value="${esc(row.supplier_currency || '')}">
          </div>
        </div>
        <div class="ab-field">
          <label for="rcs-note">Note (required)</label>
          <textarea class="ab-textarea" id="rcs-note" rows="3" maxlength="2000" placeholder="What the supplier confirmed, and how you checked"></textarea>
        </div>
        <div id="rcs-error"></div>
        <div class="bo-modal-actions">
          <button type="button" class="ab-btn ab-btn--outline" data-close>Close</button>
          <button type="submit" class="ab-btn ab-btn--brand" id="rcs-submit">${icon('check')}<span>Settle</span></button>
        </div>
      </form>`,
  });
  const form = $('#rcs-form', overlay.body);
  const outcome = () => ($('input[name="outcome"]:checked', form) || {}).value;
  const paint = () => {
    const cancelled = outcome() === 'cancelled';
    $('#rcs-supplier', form).hidden = !cancelled;
    $('#rcs-effect', form).innerHTML = cancelled
      ? alertStrip(`${roomLabel(row.room_index)} is marked cancelled with the stored partner refund `
        + `${row.partner_refund != null ? fmtMoney(row.partner_refund, cur) : '(our policy at request time)'}`
        + `${row.partner_penalty != null ? ` and penalty ${fmtMoney(row.partner_penalty, cur)}` : ''}. ${owner} `
        + 'If it is the last live room, the whole booking becomes CANCELLED.', 'warning', 'Effect')
      : alertStrip(`${roomLabel(row.room_index)} stays live and the cancellation claim is released, so the room can be cancelled again later. `
        + 'Nothing is refunded.', 'info', 'Effect');
  };
  $$('input[name="outcome"]', form).forEach((r) => r.addEventListener('change', paint));
  paint();

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const errBox = $('#rcs-error', form);
    const note = $('#rcs-note', form).value.trim();
    if (!note) {
      errBox.innerHTML = alertStrip('A note is required: say what the supplier confirmed.', 'warning');
      return;
    }
    const payload = { outcome: outcome(), note };
    if (payload.outcome === 'cancelled') {
      const refund = $('#rcs-srefund', form).value.trim();
      const penalty = $('#rcs-spenalty', form).value.trim();
      const currency = $('#rcs-scur', form).value.trim().toUpperCase();
      if (refund !== '') payload.supplier_refund = Number(refund);
      if (penalty !== '') payload.supplier_penalty = Number(penalty);
      if ((refund !== '' || penalty !== '') && !/^[A-Z]{3}$/.test(currency)) {
        errBox.innerHTML = alertStrip('Give the supplier currency (three letters) with a supplier amount.', 'warning');
        return;
      }
      if (refund !== '' || penalty !== '') payload.supplier_currency = currency;
    }
    const submit = $('#rcs-submit', form);
    submit.disabled = true;
    try {
      const res = await api.backoffice.settleRoomCancellation(row.itinerary_id, row.id, payload);
      overlay.close();
      toast(res && res.booking_cancelled
        ? `${roomLabel(row.room_index)} settled: the booking is now CANCELLED`
        : `${roomLabel(row.room_index)} settled`, 'success');
      // A retail-owned booking answers retail_settlement; the same notes as
      // the drawer's reportRetailSettlement when the agency is not refunded.
      const retail = res && res.retail_settlement;
      if (retail === 'pending') toast('The retail agency has NOT been refunded yet. Use "Settle retail refund" on this booking.', 'danger');
      else if (retail === 'review') toast('The retail booking is under cancellation review; its refund was not settled.', 'danger');
      if (onDone) onDone();
    } catch (err) {
      submit.disabled = false;
      const d = (err && err.details) || {};
      errBox.innerHTML = alertStrip(settleError(err), 'danger', err.field ? `Check ${err.field}` : 'Not settled');
      if (d.reason === 'already_settled' || err.status === 404) {
        submit.disabled = true;
        if (onDone) onDone();
      }
    }
  });
}

/* --------------------------------------------------------------------------
   The Room cancellations work list (?tab=room-cancellations)
   -------------------------------------------------------------------------- */

const ROOM_CANCEL_STATUSES = [
  { value: 'attention', label: 'Needs attention' },
  { value: 'unknown', label: 'Outcome unknown' },
  { value: 'claimed', label: 'In flight / claimed' },
  { value: 'cancelled', label: 'Cancelled' },
  { value: 'released', label: 'Not cancelled (released)' },
  { value: '', label: 'All' },
];

function rowBadge(r) {
  if (r.status === 'unknown') return '<span class="ab-badge ab-badge--danger">Outcome unknown</span>';
  if (r.status === 'claimed') {
    return r.stale ? '<span class="ab-badge ab-badge--warning">Stale claim</span>' : '<span class="ab-badge ab-badge--info">In flight</span>';
  }
  if (r.status === 'cancelled') return '<span class="ab-badge ab-badge--success">Cancelled</span>';
  if (r.status === 'released') return '<span class="ab-badge ab-badge--outline">Not cancelled</span>';
  return `<span class="ab-badge ab-badge--outline">${esc(humanize(r.status || ''))}</span>`;
}

export async function renderRoomCancellationsTab(mount, suppliers) {
  mount.innerHTML = `
    <section class="ab-stack-4">
      <div class="ab-pagehead-row">
        <div>
          <h3>Room cancellations</h3>
          <p class="ab-body-sm ab-muted">Single rooms cancelled out of multi-room bookings. "Needs attention" lists the ones whose supplier outcome is unknown, and the ones whose cancel request never finished: check with the supplier, then settle each as cancelled or not cancelled.</p>
        </div>
        <div class="ab-field">
          <label for="bo-rc-status">Status</label>
          <select class="ab-select" id="bo-rc-status">
            ${ROOM_CANCEL_STATUSES.map((s) => `<option value="${esc(s.value)}"${s.value === 'attention' ? ' selected' : ''}>${esc(s.label)}</option>`).join('')}
          </select>
        </div>
      </div>
      <div id="bo-rc-host"></div>
    </section>`;
  const host = $('#bo-rc-host', mount);
  const select = $('#bo-rc-status', mount);
  const reload = () => loadRoomCancellations(host, select.value, suppliers, reload);
  select.addEventListener('change', reload);
  await reload();
}

async function loadRoomCancellations(host, status, suppliers, reload) {
  host.innerHTML = `<div class="ab-card ab-card--pad">${skeletonLines(4, ['100%', '85%', '90%', '75%'])}</div>`;
  try {
    const res = await api.backoffice.roomCancellations({ status, limit: 100 });
    const rows = res.room_cancellations || [];
    if (rows.length === 0) {
      host.innerHTML = emptyState('No room cancellations', status === 'attention'
        ? 'Nothing needs an operator: every room cancellation has a known outcome.'
        : 'No room cancellation has this status.', 'check');
      return;
    }
    const staleMin = Math.round((Number(res.stale_after_seconds) || 900) / 60);
    host.innerHTML = `
      <div class="ab-card ab-card--pad" id="bo-rc-list">
        <div class="ab-tablewrap">
          <table class="ab-table">
            <thead>
              <tr>
                <th>Itinerary</th>
                <th>Hotel</th>
                <th>Room</th>
                <th>Status</th>
                <th>Requested by</th>
                <th class="ab-num">Partner refund / penalty</th>
                <th class="ab-num">Supplier refund / penalty</th>
                <th>Created</th>
                <th>Error</th>
                <th class="ab-num">Actions</th>
              </tr>
            </thead>
            <tbody>
              ${rows.map((r) => `
                <tr data-rc-row="${esc(String(r.id))}">
                  <td data-label="Itinerary">
                    <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm ab-mono" data-rc-itin="${esc(r.itinerary_id)}">${esc(r.itinerary_id)}</button>
                    <span class="ab-caption ab-muted">${esc(humanize(r.booking_status || ''))}</span>
                  </td>
                  <td data-label="Hotel"><div class="ab-stack-1"><span class="ab-td-strong">${esc(r.hotel_name || '—')}</span>
                    <span class="ab-caption ab-muted" style="white-space:nowrap">${esc(r.checkin_date || '')}${r.checkout_date ? ` → ${esc(r.checkout_date)}` : ''}</span></div></td>
                  <td class="ab-nowrap" data-label="Room">${esc(roomLabel(r.room_index))}</td>
                  <td data-label="Status"><div class="ab-stack-1"><span>${rowBadge(r)}</span>
                    ${r.settled_at ? `<span class="ab-caption">${esc(r.settled_by || '')} · ${esc(fmtDateTime(r.settled_at))}</span>` : ''}
                    ${r.settle_note ? `<span class="ab-caption ab-muted" data-rc-note>${esc(r.settle_note)}</span>` : ''}
                  </div></td>
                  <td data-label="Requested by"><div class="ab-stack-1">
                    <span class="ab-mono" data-rc-requested-by>${esc(r.requested_by || '—')}</span>
                    <span class="ab-caption ab-muted">${esc(humanize(r.channel || ''))}${r.owner_kind === 'api_client' && r.client_id ? ` · client ${esc(r.client_id)}` : ''}</span>
                    ${r.reason ? `<span class="ab-caption ab-muted" data-rc-reason>${esc(r.reason)}</span>` : ''}
                  </div></td>
                  <td class="ab-num" data-label="Partner refund / penalty"><div class="ab-stack-1">
                    <span style="white-space:nowrap">refund ${esc(money(r.partner_refund, r.currency))}</span>
                    <span class="ab-caption" style="white-space:nowrap">penalty ${esc(money(r.partner_penalty, r.currency))}</span></div></td>
                  <td class="ab-num" data-label="Supplier refund / penalty"><div class="ab-stack-1">
                    <span style="white-space:nowrap">refund ${esc(money(r.supplier_refund, r.supplier_currency))}</span>
                    <span class="ab-caption" style="white-space:nowrap">penalty ${esc(money(r.supplier_penalty, r.supplier_currency))}</span></div></td>
                  <td class="ab-nowrap ab-caption" data-label="Created">${esc(fmtDateTime(r.created_at))}</td>
                  <td data-label="Error"><span class="ab-caption ab-muted" data-rc-error>${esc(r.error_message || '—')}</span></td>
                  <td class="ab-num" data-label="Actions">
                    ${r.settleable
                      ? `<button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-rc-settle="${esc(String(r.id))}">${icon('check')}<span>Settle</span></button>`
                      : '<span class="ab-muted">—</span>'}
                  </td>
                </tr>`).join('')}
            </tbody>
          </table>
        </div>
        <p class="ab-caption ab-muted">A claim is stale after ${fmtNumber(staleMin)} minutes without an answer.${res.total > rows.length ? ` Showing ${fmtNumber(rows.length)} of ${fmtNumber(res.total)}.` : ''}</p>
      </div>`;
    $$('[data-rc-itin]', host).forEach((btn) => {
      btn.addEventListener('click', () => openBookingDrawer(btn.dataset.rcItin, suppliers));
    });
    $$('[data-rc-settle]', host).forEach((btn) => {
      const row = rows.find((r) => String(r.id) === btn.dataset.rcSettle);
      btn.addEventListener('click', () => openSettleRoomCancellationDialog(row, reload));
    });
  } catch (err) {
    host.innerHTML = errorState('Failed to load room cancellations', err.message);
  }
}
