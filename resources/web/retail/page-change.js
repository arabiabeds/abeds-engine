/* Change checkout (/checkout?q=<quote_id>&change=<booking_id>, Phase F4): the
   new stay the agent picked in change mode, set against the booking it
   replaces. Confirming makes the new booking FIRST -- so the guest is never
   left without a room -- and only then cancels the old one under its own
   terms; the money follows on its own (the new booking charges the credit,
   the cancellation refunds it). The guest is the old booking's and is not
   edited here; special requests may be.

   Only a credit-paid booking of the agent's own agency is changed this way
   (the server refuses anything else with 422): a card-paid one is changed by
   booking the new stay and cancelling the old, because the customer's cards
   cannot move between bookings.

   If the new booking is made but the old one cannot be cancelled, the server
   still answers 201 with a warning: the agent lands on the new booking with
   that warning on top and a link to cancel the old one by hand.

   An API booking (change=api:<itinerary_id>, contract §4.13 "Changing an API
   booking") is replaced the same way, with its own old-booking card: the API
   price and the API's deadline and terms (no buffer), the API's cancel
   coming only once the new booking is confirmed, and the one line that the
   API integration hears of it only through its booking.cancelled webhook.
   The outcome is read from the answer's facts -- previous, the new booking's
   status and itinerary -- never from the warning sentence, and the new
   booking's screen names the old itinerary only in a one-time message: the
   two bookings are not linked. */

import { t } from './i18n.js';
import {
  api, esc, icon, fmtDay, fmtMoney, fmtMoney2, fmtSignedMoney, errorHTML, busy, toast, ApiError,
} from './core.js';
import { quoteEntry, requestQuote } from './quote-store.js';
import { boardLabel, nightsText, setShowNet } from './search-ui.js';
import { summaryHTML, creditNoticeHTML } from './page-checkout.js';
import { termsHTML, flashBooking, changeSearchURL, apiChangeSearchURL } from './page-booking.js';
import { termsHTML as apiTermsHTML } from './page-api-booking.js';
import { cancelTermsHTML } from './fragments.js';
import { forgetChangeBooking, CHANGE_PARAM, apiChangeItinerary, apiChangeParam, changeBackURL } from './change-mode.js';

export async function render(ctx) {
  const qs = new URLSearchParams(location.search);
  const changeId = qs.get('change') || '';
  if (!CHANGE_PARAM.test(changeId)) { ctx.navigate('/bookings', { replace: true }); return t('change.title'); }
  const entry = quoteEntry(qs.get('q') || '');
  window.scrollTo(0, 0);
  const backToBooking = `<a class="r-btn r-btn--outline" href="${esc(changeBackURL(changeId))}" data-link>${icon('arrow-left')}<span>${esc(t('change.backToBooking'))}</span></a>`;
  if (!entry) {
    ctx.main.innerHTML = `<section class="r-page r-page--narrow"><div class="r-card r-empty">${icon('clock', 'r-i--xl')}
      <h1>${esc(t('checkout.goneTitle'))}</h1><p>${esc(t('change.goneBody'))}</p>${backToBooking}</div></section>`;
    return t('change.title');
  }
  const itin = apiChangeItinerary(changeId);
  if (itin) return renderAPI(ctx, entry, itin, backToBooking);

  const old = await api.booking(changeId);
  if (!ctx.alive()) return t('change.title');
  const refusal = !old.own_agency ? 'change.notOwn'
    : old.payment_method !== 'credit' ? 'change.cardPaid'
      : !old.can_modify ? 'change.notLive' : '';
  if (refusal) {
    ctx.main.innerHTML = `<section class="r-page r-page--narrow"><div class="r-card r-empty">${icon('lock', 'r-i--xl')}
      <h1>${esc(t('change.notPossible'))}</h1><p>${esc(t(refusal))}</p>${backToBooking}</div></section>`;
    return t('change.title');
  }
  paint(ctx, entry, old, retailSide(old));
  return t('change.title');
}

/** The API branch: the API booking as the API states it. Only a live
    booking this user may change is offered (the server decides again). */
async function renderAPI(ctx, entry, itin, backToBooking) {
  const old = await api.apiBooking(itin);
  if (!ctx.alive()) return t('change.title');
  const live = old.status === 'confirmed' || old.status === 'on_request';
  const refusal = !live ? 'change.notLive' : !old.can_modify ? 'apiChange.notAllowed' : '';
  if (refusal) {
    ctx.main.innerHTML = `<section class="r-page r-page--narrow"><div class="r-card r-empty">${icon('lock', 'r-i--xl')}
      <h1>${esc(t('change.notPossible'))}</h1><p>${esc(t(refusal))}</p>${backToBooking}</div></section>`;
    return t('change.title');
  }
  paint(ctx, entry, old, apiSide(old));
  return t('change.title');
}

/** What the change screen needs to know of a retail booking being replaced. */
function retailSide(old) {
  const ref = old.itinerary_id || `#${old.id}`;
  return {
    ref,
    href: `/bookings/${old.id}`,
    change: String(old.id),
    searchURL: changeSearchURL(old),
    oldHTML: () => retailOldHTML(old, ref),
    terms: () => api.cancellation(old.id),
    termsHTML: (terms) => termsHTML(terms, old),
    effectHTML: (q, terms) => effectHTML(q, old, terms),
    note: '',
    confirmHint: t('change.confirmHint', { ref }),
    send: (q, special) => api.changeBooking(old.id, q.quote_id, special),
    forget: () => forgetChangeBooking(old.id),
    done: (res) => {
      const nb = res.booking || {};
      if (res.warning && nb.status !== 'confirmed') {
        // The new booking is not confirmed yet: the server cancels the old one
        // once it is. Asking the agent to cancel it now could leave the guest
        // with no booking.
        flashBooking(nb.id, waitingHTML(ref));
        toast(t('change.doneOnRequest'));
      } else if (res.warning) {
        flashBooking(nb.id, warningHTML(old, res.warning));
        toast(t('change.doneNotCancelled'));
      } else {
        flashBooking(nb.id, doneHTML(old, res.previous));
        toast(t('change.done'));
      }
      return nb;
    },
    refusal: () => '',
  };
}

/** What the change screen needs to know of an API booking being replaced. */
function apiSide(old) {
  const ref = old.itinerary_id;
  return {
    ref,
    href: `/api-bookings/${encodeURIComponent(ref)}`,
    change: apiChangeParam(ref),
    searchURL: apiChangeSearchURL(old),
    oldHTML: () => apiOldHTML(old),
    terms: () => api.apiCancellation(ref),
    termsHTML: (terms) => apiTermsHTML(terms, old, null),
    effectHTML: (q, terms) => apiEffectHTML(q, old, terms),
    note: `<p class="r-note" data-webhook-note>${icon('info', 'r-i--sm')}<span>${esc(t('apiChange.webhookNote', { ref }))}</span></p>`,
    confirmHint: t('apiChange.confirmHint', { ref }),
    send: (q, special) => api.apiChangeBooking(ref, q.quote_id, special),
    forget: () => {},
    done: (res) => {
      const nb = res.booking || {};
      const outcome = apiOutcome(res);
      flashBooking(nb.id, apiOutcomeHTML(outcome, ref, res.previous));
      toast(t(API_TOASTS[outcome]));
      return nb;
    },
    refusal: (err) => apiRefusalHTML(err, ref),
  };
}

function paint(ctx, entry, old, side) {
  const { quote: q } = entry;
  const cr = q.credit || {};
  const canPay = ctx.can('pay_with_credit');
  const blocked = !canPay || !cr.sufficient || cr.upstream_blocked;
  const { ref } = side;
  const guest = [old.guest_first_name, old.guest_last_name].filter(Boolean).join(' ');

  ctx.main.innerHTML = `<section class="r-page r-page--wide r-checkout-page r-change-page">
    <div><a class="r-link" href="${esc(side.searchURL)}" data-link data-back>${icon('arrow-left', 'r-i--sm')}${esc(t('checkout.back'))}</a></div>
    <header class="r-page-head"><div>
      <p class="r-eyebrow">${esc(t('change.eyebrow', { ref }))}</p>
      <h1>${esc(t('change.title'))}</h1>
      <p class="r-muted">${esc(t('change.intro'))}</p>
    </div></header>
    <div class="r-checkout">
      <aside class="r-checkout-side r-stack r-stack--sm">
        <p class="r-eyebrow">${esc(t('change.newStay'))}</p>
        ${summaryHTML(q)}
      </aside>
      <form class="r-checkout-main r-form" novalidate>
        <div data-error></div>
        ${q.price_changed ? `<p class="r-alert r-alert--warning" role="status">${icon('alert-triangle')}<span>${esc(t('checkout.priceChanged', {
          from: fmtMoney(q.shown_total, q.currency), to: fmtMoney(q.total, q.currency) }))}</span></p>` : ''}
        <section class="r-card r-stack" aria-labelledby="old-title">
          <h2 class="r-card-title" id="old-title">${icon('calendar-check')}<span>${esc(t('change.oldTitle'))}</span></h2>
          ${side.oldHTML()}
          <div class="r-stack r-stack--sm" data-terms>
            <p class="r-label">${esc(t('change.termsTitle'))}</p>
            <div class="r-loading r-loading--inline"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('cancel.asking'))}</span></div>
          </div>
        </section>
        <section class="r-card r-stack" aria-labelledby="effect-title">
          <h2 class="r-card-title" id="effect-title">${icon('shuffle')}<span>${esc(t('change.effectTitle'))}</span></h2>
          <div data-effect>${side.effectHTML(q, null)}</div>
          ${creditNoticeHTML(cr, canPay)}
          <p class="r-hint">${esc(t('change.creditFirst'))}</p>${side.note}
        </section>
        <section class="r-card r-stack" aria-labelledby="guest-title">
          <h2 class="r-card-title" id="guest-title">${icon('user')}<span>${esc(t('checkout.guest'))}</span></h2>
          <p class="r-hint">${esc(t('change.guestHint'))}</p>
          <dl class="r-dl">
            <div><dt>${esc(t('booking.guestName'))}</dt><dd class="r-break">${esc(guest || '—')}</dd></div>
            <div><dt>${esc(t('checkout.email'))}</dt><dd class="r-break">${esc(old.guest_email || '—')}</dd></div>
            <div><dt>${esc(t('checkout.phone'))}</dt><dd class="r-break">${esc(old.guest_phone || '—')}</dd></div>
          </dl>
          <div class="r-field"><label for="c-special">${esc(t('checkout.special'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
            <textarea class="r-input r-textarea" id="c-special" name="special_requests" maxlength="1000" rows="3">${esc(old.special_requests || '')}</textarea>
            <p class="r-hint">${esc(t('change.specialHint'))}</p></div>
        </section>
        <div class="r-checkout-actions">
          <p class="r-hint">${esc(side.confirmHint)}</p>
          <div class="r-form-actions">
            <a class="r-btn r-btn--ghost" href="${esc(side.href)}" data-link>${esc(t('change.keep'))}</a>
            <button type="submit" class="r-btn r-btn--accent r-btn--lg" data-submit>${icon('check')}<span>${esc(t('change.confirm'))}</span></button>
          </div>
        </div>
      </form>
    </div>
  </section>`;

  const main = ctx.main;
  const form = main.querySelector('form');
  const submit = form.querySelector('[data-submit]');
  const errSlot = form.querySelector('[data-error]');
  const timer = main.querySelector('[data-countdown]');
  let expired = false;
  let done = false;
  const setSubmit = () => { submit.disabled = expired || done || blocked; };
  setSubmit();

  main.querySelector('[data-back]').addEventListener('click', (e) => {
    // Back to the rooms the rate was picked from, keeping that screen's state.
    if (history.length > 1) { e.preventDefault(); e.stopPropagation(); history.back(); }
  });
  main.querySelector('[data-net-toggle]')?.addEventListener('change', (e) => {
    setShowNet(e.target.checked);
    for (const el of main.querySelectorAll('[data-net]')) el.hidden = !e.target.checked;
  });
  main.addEventListener('click', (e) => {
    const rq = e.target.closest('[data-requote]');
    if (rq) requote(rq);
  });

  // The old booking's cancellation terms, asked live (a few seconds).
  (async () => {
    const slot = main.querySelector('[data-terms]');
    try {
      const terms = await side.terms();
      if (!ctx.alive() || !slot.isConnected) return;
      slot.innerHTML = `<p class="r-label">${esc(t('change.termsTitle'))}</p>${side.termsHTML(terms)}`;
      main.querySelector('[data-effect]').innerHTML = side.effectHTML(q, terms);
    } catch (err) {
      if (!ctx.alive() || !slot.isConnected) return;
      slot.innerHTML = `<p class="r-label">${esc(t('change.termsTitle'))}</p>${errorHTML(err)}`;
    }
  })();

  // The countdown: mm:ss to expires_at, then the quote is dead.
  const end = new Date(q.expires_at).getTime();
  const out = timer.querySelector('[data-left]');
  const tick = () => {
    if (!ctx.alive() || !document.body.contains(timer)) return false;
    const left = Math.max(0, Math.floor((end - Date.now()) / 1000));
    if (left <= 0) {
      expired = true;
      setSubmit();
      timer.innerHTML = `<p class="r-alert r-alert--danger" role="alert">${icon('clock')}<span>${esc(t('checkout.expired'))}</span></p>${requoteHTML()}`;
      return false;
    }
    out.textContent = `${String(Math.floor(left / 60)).padStart(2, '0')}:${String(left % 60).padStart(2, '0')}`;
    timer.classList.toggle('is-low', left < 120);
    return true;
  };
  if (tick()) {
    const iv = setInterval(() => { if (!tick()) clearInterval(iv); }, 1000);
  }

  function requoteHTML() {
    return entry.searchId
      ? `<button type="button" class="r-btn r-btn--primary" data-requote>${icon('refresh')}<span>${esc(t('checkout.quoteAgain'))}</span></button>`
      : `<a class="r-btn r-btn--outline" href="${esc(side.searchURL)}" data-link>${icon('search')}<span>${esc(t('checkout.searchAgain'))}</span></a>`;
  }

  async function requote(btn) {
    try {
      const fresh = await busy(btn, () => requestQuote(entry.searchId, entry.offerIds));
      if (!ctx.alive()) return;
      ctx.navigate(`/checkout?q=${encodeURIComponent(fresh.quote_id)}&change=${encodeURIComponent(side.change)}`, { replace: true });
    } catch (e) {
      if (!ctx.alive()) return;
      errSlot.innerHTML = errorHTML(e) + `<a class="r-btn r-btn--outline" href="${esc(side.searchURL)}" data-link>${icon('search')}<span>${
        esc(t('checkout.searchAgain'))}</span></a>`;
      errSlot.scrollIntoView({ block: 'nearest' });
    }
  }

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (expired || done || blocked) return;
    errSlot.innerHTML = '';
    let res;
    try {
      res = await busy(submit, () => side.send(q, form.special_requests.value.trim()));
    } catch (err) {
      if (!ctx.alive()) return;
      changeFailed(err);
      return;
    }
    done = true;
    setSubmit();
    side.forget();
    if (!ctx.alive()) return;
    const nb = side.done(res);
    ctx.navigate(`/bookings/${encodeURIComponent(nb.id)}`, { replace: true });
  });

  function changeFailed(err) {
    if (err instanceof ApiError && err.code === 'network') {
      // No answer is not a refusal: the new booking may have been made.
      done = true;
      setSubmit();
      errSlot.innerHTML = `<div class="r-alert r-alert--warning" role="alert">${icon('alert-triangle')}
        <div><strong>${esc(t('checkout.completeUnknownTitle'))}</strong><p class="r-alert-detail">${esc(t('change.unknown', { ref }))}</p></div></div>
        <div class="r-form-actions r-form-actions--start">
          <a class="r-btn r-btn--outline" href="/bookings" data-link>${icon('calendar-check')}<span>${esc(t('nav.bookings'))}</span></a></div>`;
    } else if (side.refusal(err)) {
      // A refusal no fresh quote can overcome (an API booking that cannot be
      // changed here): the reason, and nothing to retry.
      done = true;
      setSubmit();
      errSlot.innerHTML = side.refusal(err);
    } else {
      // A refusal before anything was booked: the quote may be spent, so a
      // fresh one is offered alongside the reason.
      errSlot.innerHTML = `${errorHTML(err)}<p class="r-note">${icon('info', 'r-i--sm')}${esc(t('change.nothingChanged', { ref }))}</p>
        <div class="r-form-actions r-form-actions--start">${requoteHTML()}</div>`;
    }
    errSlot.scrollIntoView({ block: 'nearest' });
  }
}

/** The retail booking being replaced: its reference, hotel, rooms, dates
    and what it costs the agency. */
function retailOldHTML(old, ref) {
  return `<dl class="r-dl">
            <div><dt>${esc(t('booking.reference'))}</dt><dd><a class="r-link r-mono" href="/bookings/${esc(old.id)}" data-link>${esc(ref)}</a></dd></div>
            <div><dt>${esc(t('change.hotel'))}</dt><dd class="r-break">${esc(old.hotel_name)}</dd></div>
            ${oldRoomsHTML(old)}
            <div><dt>${esc(t('change.dates'))}</dt><dd class="r-num">${esc(fmtDay(old.checkin))} – ${esc(fmtDay(old.checkout))} · ${esc(nightsText(old.nights))}</dd></div>
            ${old.partially_cancelled && old.active_my_cost != null
              ? `<div><dt>${esc(t('booking.yourCostRemaining'))}</dt><dd class="r-num">${esc(fmtMoney2(old.active_my_cost, old.currency))}</dd></div>`
              : `<div><dt>${esc(t('booking.yourCost'))}</dt><dd class="r-num">${esc(fmtMoney(old.my_cost, old.currency))}</dd></div>`}
          </dl>`;
}

/** The API booking being replaced, as the API states it: the API price (to
    the cent; what is still booked once rooms were cancelled) and the API's
    own refundability and deadline, with no retail buffer. */
function apiOldHTML(old) {
  const partly = old.partially_cancelled && old.active_total_amount != null;
  return `<p class="r-note">${icon('info', 'r-i--sm')}<span>${esc(t('apiBookings.madeViaApi'))}</span></p>
          <dl class="r-dl">
            <div><dt>${esc(t('apiBookings.itinerary'))}</dt><dd><a class="r-link r-mono r-break" href="/api-bookings/${esc(encodeURIComponent(old.itinerary_id))}" data-link>${esc(old.itinerary_id)}</a></dd></div>
            <div><dt>${esc(t('change.hotel'))}</dt><dd class="r-break">${esc(old.hotel_name)}</dd></div>
            ${apiOldRoomsHTML(old)}
            <div><dt>${esc(t('change.dates'))}</dt><dd class="r-num">${esc(fmtDay(old.checkin))} – ${esc(fmtDay(old.checkout))} · ${esc(nightsText(old.nights))}</dd></div>
            ${partly
              ? `<div><dt>${esc(t('apiBookings.priceActive', { n: old.active_room_count }))}</dt><dd class="r-num">${esc(fmtMoney2(old.active_total_amount, old.currency))}</dd></div>`
              : `<div><dt>${esc(t('apiBookings.price'))}</dt><dd class="r-num">${esc(fmtMoney2(old.total_amount, old.currency))}</dd></div>`}
          </dl>
          <div class="r-terms">${cancelTermsHTML(old.refundability, old.cancel_deadline, true)}</div>`;
}

/** An API booking's live room(s), as oldRoomsHTML: one room's name and
    board, or each room still booked. */
function apiOldRoomsHTML(old) {
  const rooms = old.rooms || [];
  if (rooms.length <= 1) {
    const r = rooms[0] || {};
    return `<div><dt>${esc(t('booking.room'))}</dt><dd class="r-break">${esc(r.room_name || old.room_name || t('search.roomUnnamed'))} · ${esc(boardLabel(r.board_type || old.board_type || 'RO'))}</dd></div>`;
  }
  return rooms.filter((r) => r.status !== 'cancelled').map((r) => `<div><dt>${esc(t('party.roomN', { n: Number(r.room_index) + 1 }))}</dt>
    <dd class="r-break">${esc(r.room_name || t('search.roomUnnamed'))} · ${esc(boardLabel(r.board_type || 'RO'))}</dd></div>`).join('');
}

/** What an API change does: the new website booking charges the agency's
    credit; the API booking is cancelled under the API's terms only once the
    new one is confirmed (an on-request new stay keeps it until the hotel
    confirms). The difference is shown only when both are in one currency;
    every amount is an answer's own. terms is null until the API answered. */
function apiEffectHTML(q, old, terms) {
  const cr = q.credit || {};
  const ref = old.itinerary_id;
  const cur = cr.currency || q.currency;
  const lines = [
    `<li>${esc(t('change.stepNew', { amount: fmtMoney(cr.needed ?? q.net_total, cur) }))}</li>`,
  ];
  if (!terms) {
    lines.push(`<li>${esc(t('apiChange.stepOld', { ref }))}</li>`);
  } else if (!(Number(terms.refund_amount) > 0)) {
    lines.push(`<li>${esc(t('apiChange.stepOldNoRefund', { ref, penalty: fmtMoney2(terms.penalty_amount, terms.currency) }))}</li>`);
  } else {
    lines.push(`<li>${esc(t('apiChange.stepOldRefund', { ref, refund: fmtMoney2(terms.refund_amount, terms.currency) }))}</li>`);
  }
  let net = '';
  if (terms && terms.currency === cur && cr.needed !== undefined) {
    // To the cent: the API refund carries cents a whole-unit figure would hide.
    const diff = Number(cr.needed) - (Number(terms.refund_amount) || 0);
    const sign = diff > 0.004 ? '+' : diff < -0.004 ? '−' : '';
    net = `<dl class="r-dl r-change-net"><div><dt>${esc(t('apiChange.net'))}</dt><dd class="r-num"><strong>${esc(sign + fmtMoney2(Math.abs(diff), cur))}</strong></dd></div></dl>`;
  }
  const onRequest = q.confirmation === 'on_request'
    ? `<p class="r-alert r-alert--warning">${icon('clock')}<span>${esc(t('apiChange.onRequest', { ref }))}</span></p>` : '';
  return `<ol class="r-change-steps">${lines.join('')}</ol>${net}${onRequest}`;
}

/** Which of the three outcomes an API change answered (contract §4.13),
    from its facts and never from the warning sentence: 'done' (previous is
    the API booking's cancel), 'waiting' (the new booking awaits the hotel;
    the API booking stays active until it confirms), 'unsettled' (the new
    booking is made, the API booking is not cancelled; operations settle it). */
export function apiOutcome(res) {
  const nb = (res && res.booking) || {};
  if (res && res.previous) return 'done';
  if (nb.itinerary_id && nb.status !== 'confirmed') return 'waiting';
  return 'unsettled';
}

/** The new booking's one-time message after an API change. The old
    itinerary is named, never linked: the two bookings stay unlinked. */
function apiOutcomeHTML(outcome, ref, prev) {
  if (outcome === 'done') {
    const cur = prev.currency;
    const figures = `<dl class="r-dl r-dl--inline">
      <div><dt>${esc(t('cancel.refund'))}</dt><dd class="r-num">${esc(fmtMoney2(prev.refund_amount, cur))}</dd></div>
      ${prev.penalty_amount != null ? `<div><dt>${esc(t('cancel.penalty'))}</dt><dd class="r-num">${esc(fmtMoney2(prev.penalty_amount, cur))}</dd></div>` : ''}
    </dl>`;
    return `<div class="r-alert r-alert--success" role="status" data-api-change-outcome="done">${icon('check-circle')}
      <div><strong>${esc(t('apiChange.doneTitle'))}</strong><p class="r-alert-detail">${esc(t('apiChange.done', { ref }))}</p>${figures}</div></div>`;
  }
  if (outcome === 'waiting') {
    return `<div class="r-alert r-alert--warning" role="status" data-api-change-outcome="waiting">${icon('clock')}
      <div><strong>${esc(t('apiChange.waitingTitle'))}</strong><p class="r-alert-detail">${esc(t('apiChange.waiting', { ref }))}</p></div></div>`;
  }
  return `<div class="r-alert r-alert--danger r-change-warning" role="alert" data-api-change-outcome="unsettled">${icon('alert-triangle')}
    <div><strong>${esc(t('apiChange.unsettledTitle', { ref }))}</strong><p class="r-alert-detail">${esc(t('apiChange.unsettled', { ref }))}</p></div></div>`;
}

/** The refusals of an API change no fresh quote overcomes, in this screen's
    words; '' for any other (the ordinary change handling). */
function apiRefusalHTML(err, ref) {
  if (!(err instanceof ApiError)) return '';
  let key = '';
  let vars = { ref };
  if (err.status === 409 && err.details?.reason === 'change_in_progress') key = 'apiChange.inProgress';
  // The API booking's state: a plain conflict naming no field and no reason
  // (the new stay's own refusals name one, or carry another code).
  else if (err.status === 409 && err.code === 'conflict' && !err.field && !err.details?.reason) key = 'apiChange.notActive';
  else if (err.status === 422 && err.field === 'itinerary_id') key = 'apiChange.ended';
  else if (err.status === 400 && err.field.startsWith('guest.')) {
    key = 'apiChange.guestInvalid';
    vars = { ref, field: t(GUEST_FIELDS[err.field] || 'booking.guestTitle') };
  }
  if (!key) return '';
  return `<div class="r-alert r-alert--warning" role="alert" data-api-change-refusal>${icon('alert-triangle')}
      <div><strong>${esc(t('change.notPossible'))}</strong><p class="r-alert-detail">${esc(t(key, vars))}</p></div></div>
    <div class="r-form-actions r-form-actions--start">
      <a class="r-btn r-btn--outline" href="/api-bookings/${esc(encodeURIComponent(ref))}" data-link>${icon('arrow-left')}<span>${esc(t('change.backToBooking'))}</span></a></div>`;
}

// The toast of each API change outcome (apiOutcome).
const API_TOASTS = { done: 'apiChange.toastDone', waiting: 'apiChange.toastWaiting', unsettled: 'apiChange.toastUnsettled' };

// The API booking's guest fields the website checks, by the server's field name.
const GUEST_FIELDS = {
  'guest.first_name': 'checkout.firstName', 'guest.last_name': 'checkout.lastName',
  'guest.email': 'checkout.email', 'guest.phone': 'checkout.phone',
};

/** The net effect of the change in the agency's terms: what the new booking
    charges, what cancelling the old one gives back, and the difference
    (when both are in the same currency). terms is null until the supplier
    answered. */
function effectHTML(q, old, terms) {
  const cr = q.credit || {};
  const ref = old.itinerary_id || `#${old.id}`;
  const lines = [
    `<li>${esc(t('change.stepNew', { amount: fmtMoney(cr.needed ?? q.net_total, cr.currency || q.currency) }))}</li>`,
  ];
  if (!terms) {
    lines.push(`<li>${esc(t('change.stepOld', { ref }))}</li>`);
  } else if (terms.in_buffer || !(Number(terms.refund) > 0)) {
    lines.push(`<li>${esc(t('change.stepOldNoRefund', { ref, penalty: fmtMoney(terms.penalty, terms.currency) }))}</li>`);
  } else {
    lines.push(`<li>${esc(t('change.stepOldRefund', { ref, refund: fmtMoney(terms.refund, terms.currency) }))}</li>`);
  }
  let net = '';
  const cur = cr.currency || q.currency;
  if (terms && terms.currency === cur && cr.needed !== undefined) {
    const diff = Number(cr.needed) - (Number(terms.refund) || 0);
    net = `<dl class="r-dl r-change-net"><div><dt>${esc(t('change.net'))}</dt><dd class="r-num"><strong class="${
      diff > 0 ? 'r-amt-owe' : diff < 0 ? 'r-amt-credit' : ''}">${esc(fmtSignedMoney(diff, cur))}</strong></dd></div></dl>
      <p class="r-hint">${esc(t('change.netHint'))}</p>`;
  }
  const onRequest = q.confirmation === 'on_request'
    ? `<p class="r-alert r-alert--warning">${icon('clock')}<span>${esc(t('change.onRequest', { ref }))}</span></p>` : '';
  return `<ol class="r-change-steps">${lines.join('')}</ol>${net}${onRequest}`;
}

/** The old booking's room(s): its room and board, or -- for a multi-room
    booking -- each room still booked (a cancelled room is not replaced). */
function oldRoomsHTML(old) {
  const rooms = (old.rooms || []).filter((r) => r.status !== 'cancelled');
  if ((old.rooms || []).length <= 1) {
    return `<div><dt>${esc(t('booking.room'))}</dt><dd class="r-break">${esc(old.room_name || t('search.roomUnnamed'))} · ${esc(boardLabel(old.board_type))}</dd></div>`;
  }
  return rooms.map((r) => `<div><dt>${esc(t('party.roomN', { n: Number(r.room_index) + 1 }))}</dt>
    <dd class="r-break">${esc(r.room_name || t('search.roomUnnamed'))} · ${esc(boardLabel(r.board_type || 'RO'))}</dd></div>`).join('');
}

/** The new booking's screen, after a clean change. */
function doneHTML(old, prev) {
  const ref = old.itinerary_id || `#${old.id}`;
  let line = t('change.doneOld', { ref });
  if (prev && prev.status === 'cancelling') line = t('change.doneOldCancelling', { ref });
  else if (prev && Number(prev.refund) > 0) line = t('change.doneOldRefund', { ref, refund: fmtMoney(prev.refund, prev.currency) });
  return `<div class="r-alert r-alert--success" role="status">${icon('check-circle')}
    <div><strong>${esc(t('change.doneTitle'))}</strong><p class="r-alert-detail">${esc(line)}
      <a class="r-link" href="/bookings/${esc(old.id)}" data-link>${esc(t('change.openOld', { ref }))}</a></p></div></div>`;
}

/** The new booking's screen while the hotel has not confirmed it yet: the old
    booking stays and is cancelled by itself afterwards. */
function waitingHTML(ref) {
  return `<div class="r-alert r-alert--warning" role="status" data-change-waiting>${icon('clock')}
    <div><strong>${esc(t('change.waitingTitle'))}</strong><p class="r-alert-detail">${esc(t('change.waiting', { ref }))}</p></div></div>`;
}

/** The new booking's screen when the old booking could not be cancelled. */
function warningHTML(old, warning) {
  const ref = old.itinerary_id || `#${old.id}`;
  return `<div class="r-alert r-alert--danger r-change-warning" role="alert">${icon('alert-triangle')}
    <div class="r-stack r-stack--sm"><strong>${esc(t('change.warningTitle', { ref }))}</strong>
      <p class="r-alert-detail">${esc(t('change.warning', { ref }))}</p>
      <p class="r-alert-detail">${esc(warning)}</p>
      <div><a class="r-btn r-btn--danger-outline r-btn--sm" href="/bookings/${esc(old.id)}" data-link>${icon('x-circle', 'r-i--sm')}<span>${
        esc(t('change.cancelOld', { ref }))}</span></a></div></div></div>`;
}

