/* Checkout (/checkout?q=<quote_id>): the quote the agent picked, the lead
   guest and the payment. The quote lives in memory only (quote-store.js) --
   a supplier hold of ~15 minutes is not something a reload or a shared link
   should resurrect -- so a cold load explains that and sends the agent back
   to search.

   Payment is the agency's credit, one card, or a split across up to
   max_parts cards (Phase F3). A card payment is a server session holding one
   authorisation per card: each is confirmed in the browser with the gateway's card form
   (card-pay.js: Stripe.js, or Checkout.com Frames plus a server-made hold
   and, for 3-D Secure, a redirect and a return to this screen), one at a
   time, and only then is the booking made -- the cards are charged after the
   hotel confirms, and released if it does not. A 3-D Secure challenge that
   is failed or abandoned authorises nothing, so nothing is booked.
   What the card is charged depends on the agency's card commission mode
   (q.card_charge): its net, or the sale price with the markup refunded.
   A session left behind (method switched, screen left, hold expired) is
   aborted so the customer's money is not held for nothing. */

import { t } from './i18n.js';
import {
  api, esc, icon, fmtDay, fmtMoney, fmtMoneyExact, errorHTML, showFormError, clearFormError, localError, busy, toast,
  ApiError,
} from './core.js';
import { quoteEntry, requestQuote, remember } from './quote-store.js';
import { adultsText, boardLabel, nightsText, showNet, setShowNet } from './search-ui.js';
import { cancelTermsHTML, hasChildren, remarksHTML, roomsRowsHTML, roomsPartyText, hotelPoliciesHTML } from './fragments.js';
import { taxIncludedHTML, taxAtPropertyHTML, taxNoticeHTML } from './taxes.js';
import {
  paymentConfig, mountCardForm, trackSession, forgetSession, releaseSession, hasCardForm, saveResume, takeResume,
} from './card-pay.js';

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const AMOUNT = /^\d+(?:\.\d{1,2})?$/;
const MAX_PARTS = 4;
const MIN_PART = 1;
const round2 = (x) => Math.round(x * 100) / 100;
/** An amount as an input value: "471" or "470.50". */
const amountText = (x) => (Number.isInteger(round2(x)) ? String(round2(x)) : round2(x).toFixed(2));

/** A payment option's hint line. */
const hint = (text) => `<span class="r-hint">${esc(text)}</span>`;

/** The empty state for a quote this page load no longer holds. */
function goneHTML() {
  return `<section class="r-page r-page--narrow"><div class="r-card r-empty">${icon('clock', 'r-i--xl')}
      <h1>${esc(t('checkout.goneTitle'))}</h1><p>${esc(t('checkout.goneBody'))}</p>
      <a class="r-btn r-btn--outline" href="/search" data-link>${icon('search')}<span>${esc(t('checkout.searchAgain'))}</span></a></div></section>`;
}

/** The checkout page: the quote summary, the lead guest, the payment options and the submit row. */
function checkoutPageHTML(q, entry, method, canPay, cr, cardsOn, splitOn, maxParts, cfg) {
  return `<section class="r-page r-page--wide r-checkout-page">
    <div><a class="r-link" href="/search" data-link data-back>${icon('arrow-left', 'r-i--sm')}${esc(t('checkout.back'))}</a></div>
    <header class="r-page-head"><div>
      <h1>${esc(t('checkout.title'))}</h1>
      <p class="r-muted">${esc(t('checkout.intro'))}</p>
    </div></header>
    <div class="r-checkout">
      <aside class="r-checkout-side">${summaryHTML(q)}</aside>
      <form class="r-checkout-main r-form" novalidate>
        <div data-error></div>
        ${q.price_changed ? `<p class="r-alert r-alert--warning" role="status">${icon('alert-triangle')}<span>${esc(t('checkout.priceChanged', {
          from: fmtMoney(q.shown_total, q.currency), to: fmtMoney(q.total, q.currency) }))}</span></p>` : ''}
        ${remarksHTML(q.remarks, q.terms_links)}
        ${hotelPoliciesHTML(q.hotel_policies, { limit: 3, id: 'checkout-policies-title' })}
        <section class="r-card r-stack" aria-labelledby="guest-title">
          <h2 class="r-card-title" id="guest-title">${icon('user')}<span>${esc(t('checkout.guest'))}</span></h2>
          <p class="r-hint">${esc(t('checkout.guestHint'))}</p>
          ${guestFieldsHTML(entry.draft || {})}
          <div class="r-field"><label for="c-special">${esc(t('checkout.special'))}</label>
            <textarea class="r-input r-textarea" id="c-special" name="special_requests" maxlength="1000" rows="3">${esc(entry.draft?.special_requests || '')}</textarea>
            <p class="r-hint">${esc(t('checkout.specialHint'))}</p></div>
        </section>
        <section class="r-card r-stack" aria-labelledby="pay-title">
          <h2 class="r-card-title" id="pay-title">${icon('wallet')}<span>${esc(t('checkout.payment'))}</span></h2>
          <fieldset class="r-fieldset r-pay"><legend class="r-sr">${esc(t('checkout.payment'))}</legend>
            ${payOptionHTML('credit', method, canPay, t('checkout.payCredit'),
              `<span class="r-hint r-num">${esc(t('checkout.availableCredit', { amount: cr.unlimited ? t('credit.unlimited') : fmtMoney(cr.available, cr.currency) }))}</span>`)}
            ${payOptionHTML('card', method, cardsOn, t('checkout.payCard'), hint(cardsOn ? t('checkout.payCardHint') : t('checkout.comingSoon')))}
            ${payOptionHTML('split', method, splitOn, t('checkout.paySplit'),
              hint(splitOn ? t('checkout.paySplitHint', { n: maxParts }) : t('checkout.comingSoon')))}
          </fieldset>
          <div class="r-stack" data-pay-info></div>
          ${cardsOn ? cardFlowHTML(hasCardForm(cfg)) : ''}
        </section>
        <div class="r-checkout-actions">
          <p class="r-hint">${esc(t('checkout.terms'))}</p>
          <button type="submit" class="r-btn r-btn--accent r-btn--lg" data-submit></button>
        </div>
      </form>
    </div>
  </section>`;
}

export async function render(ctx) {
  const qp = new URLSearchParams(location.search);
  const id = qp.get('q') || '';
  // Back from a 3-D Secure challenge: the page state saved before the redirect.
  const resume = qp.get('ps') ? takeResume(qp.get('ps')) : null;
  if (resume) remember(resume.quote, resume.searchId, resume.offerIds, resume.draft);
  const entry = quoteEntry(id);
  window.scrollTo(0, 0);
  if (!entry) {
    ctx.main.innerHTML = goneHTML();
    return t('checkout.title');
  }
  const cfg = await paymentConfig();
  if (!ctx.alive()) return t('checkout.title');
  const { quote: q } = entry;
  const cur = q.currency;
  // What a card pays: the sale total, or -- under deduct_at_payment -- the agency's net.
  const total = round2(Number(q.card_charge > 0 ? q.card_charge : q.total));
  const canPay = ctx.can('pay_with_credit');
  const cr = q.credit || {};
  // Insufficient credit blocks the credit option only; cards stay open.
  const creditBlocked = !canPay || !cr.sufficient || cr.upstream_blocked;
  const cardsOn = !!cfg.card_enabled;
  const maxParts = Math.max(1, Math.min(MAX_PARTS, Number(cfg.max_parts) || 1));
  const splitOn = cardsOn && maxParts >= 2;
  let method = resume && cardsOn ? resume.method : (creditBlocked && cardsOn ? 'card' : 'credit');

  ctx.main.innerHTML = checkoutPageHTML(q, entry, method, canPay, cr, cardsOn, splitOn, maxParts, cfg);

  const main = ctx.main;
  const form = main.querySelector('form');
  const submit = form.querySelector('[data-submit]');
  const timer = main.querySelector('[data-countdown]');
  const payInfo = main.querySelector('[data-pay-info]');
  const cardFlow = main.querySelector('[data-card-flow]');
  let expired = false;

  // The card payment in progress: the server's session (one hold per card),
  // the card being authorised, and whether a call is in flight. dead = this
  // quote can no longer be booked from this screen (used up or expired).
  const flow = { session: null, idx: 0, working: false, dead: false, payer: '' };
  // The split editor: how many cards and what each pays. The last card always
  // takes the remainder, so the parts add up to the total by construction.
  const split = { n: 2, amounts: equalSplit(total, 2) };
  let card = null;
  let cardReady = null;

  // Leaving the screen (or re-rendering it) releases an open session's holds.
  ctx.onLeave?.(() => {
    releaseSession();
    card?.destroy();
  });

  main.querySelector('[data-back]').addEventListener('click', (e) => {
    // Back to the screen the rate was picked on, keeping its state.
    if (history.length > 1) { e.preventDefault(); e.stopPropagation(); history.back(); }
  });

  main.querySelector('[data-net-toggle]')?.addEventListener('change', (e) => {
    setShowNet(e.target.checked);
    for (const el of main.querySelectorAll('[data-net]')) el.hidden = !e.target.checked;
  });

  const draft = () => ({
    first_name: form.first_name.value, last_name: form.last_name.value, email: form.email.value,
    phone: form.phone.value, special_requests: form.special_requests.value,
  });

  async function requote(btn) {
    try {
      const fresh = await busy(btn, () => requestQuote(entry.searchId, entry.offerIds, draft()));
      if (!ctx.alive()) return;
      ctx.navigate(`/checkout?q=${encodeURIComponent(fresh.quote_id)}`, { replace: true });
    } catch (e) {
      if (!ctx.alive()) return;
      const slot = form.querySelector('[data-error]');
      slot.innerHTML = errorHTML(e) + searchAgainHTML();
      slot.scrollIntoView({ block: 'nearest' });
    }
  }

  const requoteHTML = () => (entry.searchId
    ? `<button type="button" class="r-btn r-btn--primary" data-requote>${icon('refresh')}<span>${esc(t('checkout.quoteAgain'))}</span></button>`
    : searchAgainHTML());

  // ---- Painting -----------------------------------------------------------

  function submitState() {
    let label;
    if (method === 'credit') label = t('checkout.book', { total: fmtMoney(q.total, cur) });
    else if (method === 'card') label = t('checkout.payNow', { total: fmtMoneyExact(total, cur) });
    else label = t('checkout.paySplitNow', { total: fmtMoneyExact(total, cur), n: split.n });
    submit.innerHTML = `${icon(method === 'credit' ? 'check' : 'lock')}<span>${esc(label)}</span>`;
    submit.disabled = expired || flow.dead || flow.working || (method === 'credit' && creditBlocked);
    // During a split the stepper's "Authorise card N" is the one action.
    submit.hidden = method === 'split' && !!flow.session;
  }

  function paintPayInfo() {
    if (method === 'credit') payInfo.innerHTML = creditNoticeHTML(cr, canPay);
    else if (method === 'card') payInfo.innerHTML = `${cardTermsHTML(q)}<p class="r-note">${icon('shield', 'r-i--sm')}${esc(t('checkout.cardChargedLater'))}</p>`;
    else payInfo.innerHTML = `${cardTermsHTML(q)}<p class="r-note">${icon('shield', 'r-i--sm')}${esc(t('checkout.splitChargedLater'))}</p>${splitEditorHTML(split, maxParts, cur, !!flow.session)}`;
  }

  function paintCardFlow() {
    if (!cardFlow) return;
    const show = method === 'card' || (method === 'split' && !!flow.session);
    cardFlow.hidden = !show;
    if (!show) return;
    cardFlow.querySelector('[data-steps]').innerHTML = method === 'split' && flow.session ? cardStepsHTML(flow.session, flow.idx) : '';
    paintActions();
    ensureCard().catch(() => { /* shown in the card slot */ });
  }

  function paintActions() {
    if (!cardFlow) return;
    const slot = cardFlow.querySelector('[data-step-actions]');
    const part = flow.session && flow.session.parts[flow.idx];
    if (!flow.session || expired || flow.dead) { slot.innerHTML = ''; return; }
    const off = flow.working ? ' disabled' : '';
    slot.innerHTML = `<button type="button" class="r-btn r-btn--ghost" data-card-cancel${off}>${icon('x')}<span>${esc(t('checkout.cancelCard'))}</span></button>
      ${method === 'split' && part ? `<button type="button" class="r-btn r-btn--accent" data-authorise${off}>${icon('lock')}<span>${
        esc(t('checkout.authorise', { n: part.seq }))}</span></button>` : ''}`;
  }

  function cardMessage(msg, title = '') {
    if (!cardFlow) return;
    const slot = cardFlow.querySelector('[data-card-error]');
    if (!msg) { slot.innerHTML = ''; return; }
    slot.innerHTML = title ? alertHTML('danger', title, msg)
      : `<p class="r-alert r-alert--danger" role="alert">${icon('alert-triangle')}<span>${esc(msg)}</span></p>`;
  }

  function cardStatus(html) {
    if (cardFlow) cardFlow.querySelector('[data-card-status]').innerHTML = html;
  }

  function lockGuest(on) {
    for (const n of ['first_name', 'last_name', 'email', 'phone', 'special_requests']) form.elements[n].readOnly = on;
  }

  /** The card form, mounted once and kept across method switches. */
  function ensureCard() {
    if (!card) {
      const host = cardFlow.querySelector('[data-card-element]');
      card = mountCardForm(host, cfg, (msg) => cardMessage(msg));
      cardReady = card.ready.catch((e) => {
        card = null;
        if (host) host.innerHTML = '';
        if (ctx.alive()) {
          cardFlow.querySelector('[data-card-error]').innerHTML = `${alertHTML('danger', t('checkout.cardLoadFailedTitle'), t('checkout.cardLoadFailed'))}
            <button type="button" class="r-btn r-btn--outline r-btn--sm" data-card-retry>${icon('refresh')}<span>${esc(t('common.retry'))}</span></button>`;
        }
        throw e;
      });
    }
    return cardReady;
  }

  /** Ends the open session. release=false when the server already closed it. */
  function closeSession({ release = true } = {}) {
    if (flow.session) {
      if (release) releaseSession();
      else forgetSession(flow.session.session_id);
    }
    flow.session = null;
    flow.idx = 0;
    lockGuest(false);
  }

  function showExpired() {
    expired = true;
    if (flow.session && !flow.working) {
      // The hold is gone, so the cards cannot buy anything: release them now.
      closeSession();
      cardStatus(`<p class="r-note">${icon('info', 'r-i--sm')}${esc(t('checkout.cardsReleased'))}</p>`);
    }
    paintActions();
    submitState();
    timer.innerHTML = `<p class="r-alert r-alert--danger" role="alert">${icon('clock')}<span>${esc(t('checkout.expired'))}</span></p>
      ${entry.searchId ? `<button type="button" class="r-btn r-btn--primary r-btn--block" data-requote>${icon('refresh')}<span>${esc(t('checkout.quoteAgain'))}</span></button>` : searchAgainHTML()}`;
  }

  // ---- Events -------------------------------------------------------------

  main.addEventListener('click', (e) => {
    const rq = e.target.closest('[data-requote]');
    if (rq) { requote(rq); return; }
    if (e.target.closest('[data-card-cancel]') && !flow.working) {
      closeSession();
      paintPayInfo();
      paintCardFlow();
      submitState();
      cardMessage('');
      cardStatus('');
      toast(t('checkout.cardCancelled'));
      return;
    }
    const au = e.target.closest('[data-authorise]');
    if (au && !flow.working) { authoriseCurrent(au); return; }
    if (e.target.closest('[data-card-retry]')) {
      cardMessage('');
      ensureCard().catch(() => { /* shown again */ });
    }
  });

  form.addEventListener('change', (e) => {
    if (e.target.name === 'payment_method') {
      // Switching away from a card payment mid-way releases its holds.
      const had = !!flow.session;
      if (flow.working) { e.target.checked = false; form.querySelector(`[name=payment_method][value="${method}"]`).checked = true; return; }
      closeSession();
      if (had) toast(t('checkout.cardCancelled'));
      method = e.target.value;
      clearFormError(form);
      cardMessage('');
      cardStatus('');
      paintPayInfo();
      paintCardFlow();
      submitState();
    } else if (e.target.name === 'split_count') {
      split.n = Number(e.target.value);
      split.amounts = equalSplit(total, split.n);
      paintPayInfo();
      submitState();
      payInfo.querySelector('#c-split-n')?.focus();
    }
  });

  form.addEventListener('input', (e) => {
    if (e.target.dataset.part === undefined) return;
    const i = Number(e.target.dataset.part);
    split.amounts[i] = parseAmount(e.target.value);
    e.target.removeAttribute('aria-invalid');
    // The last card takes whatever the others leave.
    const lastIdx = split.n - 1;
    let others = 0;
    for (let k = 0; k < lastIdx; k++) others += Number.isFinite(split.amounts[k]) ? split.amounts[k] : 0;
    const rest = round2(total - others);
    split.amounts[lastIdx] = rest;
    const lastInput = payInfo.querySelector(`[data-part="${lastIdx}"]`);
    if (lastInput) lastInput.value = amountText(rest);
    const slot = payInfo.querySelector('[data-split-error]');
    slot.innerHTML = rest < MIN_PART
      ? `<p class="r-alert r-alert--warning" role="status">${icon('alert-triangle')}<span>${esc(t('checkout.splitRemainderLow', { n: split.n }))}</span></p>`
      : '';
  });

  // The countdown: mm:ss to expires_at, then the quote is dead.
  const end = new Date(q.expires_at).getTime();
  const out = timer.querySelector('[data-left]');
  const tick = () => {
    if (!ctx.alive() || !document.body.contains(timer)) return false;
    const left = Math.max(0, Math.floor((end - Date.now()) / 1000));
    if (left <= 0) { showExpired(); return false; }
    out.textContent = `${String(Math.floor(left / 60)).padStart(2, '0')}:${String(left % 60).padStart(2, '0')}`;
    timer.classList.toggle('is-low', left < 120);
    return true;
  };
  if (tick()) {
    const iv = setInterval(() => { if (!tick()) clearInterval(iv); }, 1000);
  }

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    clearFormError(form);
    if (expired || flow.dead || flow.working) return;
    const g = draft();
    const guest = { first_name: g.first_name.trim(), last_name: g.last_name.trim(), email: g.email.trim(), phone: g.phone.trim() };
    if (!guest.first_name) return showFormError(form, localError('checkout.firstNameRequired', 'first_name'));
    if (!guest.last_name) return showFormError(form, localError('checkout.lastNameRequired', 'last_name'));
    if (!EMAIL.test(guest.email)) return showFormError(form, localError('checkout.emailInvalid', 'email'));
    if (method === 'credit') {
      if (!creditBlocked) bookWithCredit(guest, g.special_requests.trim());
      return;
    }
    flow.payer = `${guest.first_name} ${guest.last_name}`;
    payByCard(guest, g.special_requests.trim());
  });

  // ---- Credit -------------------------------------------------------------

  async function bookWithCredit(guest, requests) {
    try {
      const b = await busy(submit, () => api.book({
        quote_id: q.quote_id, guest, special_requests: requests, payment_method: 'credit',
      }));
      if (!ctx.alive()) return;
      toast(t(b.confirming ? 'checkout.bookedConfirming' : b.status === 'on_request' ? 'checkout.bookedOnRequest' : 'checkout.booked'));
      ctx.navigate(`/bookings/${encodeURIComponent(b.id)}`, { replace: true });
    } catch (err) {
      if (!ctx.alive()) return;
      bookFailed(err);
    }
  }

  /** Why the booking did not happen, in the agent's words, and what to do. */
  function bookFailed(err) {
    const slot = form.querySelector('[data-error]');
    if (err instanceof ApiError && err.code === 'rule_violation' && err.details && err.details.available !== undefined) {
      slot.innerHTML = alertHTML('danger', t('checkout.creditShortTitle'), t('checkout.creditShort', {
        available: fmtMoney(err.details.available, err.details.currency), needed: fmtMoney(err.details.needed, err.details.currency) }));
    } else if (err instanceof ApiError && err.code === 'rule_violation' && err.details && err.details.scope === 'upstream') {
      slot.innerHTML = alertHTML('danger', t('checkout.upstreamTitle'), t('checkout.upstream'));
    } else if (err instanceof ApiError && err.status === 400 && err.field) {
      showFormError(form, err);
      return;
    } else {
      // Any other refusal (the supplier's included): the server's message, and
      // the promise that nothing was charged. The quote is used up either way.
      slot.innerHTML = `${errorHTML(err)}<p class="r-note">${icon('info', 'r-i--sm')}${esc(t('checkout.notCharged'))}</p>`;
    }
    // A booking attempt consumes the quote: the way on is a fresh one.
    flow.dead = true;
    submitState();
    paintActions();
    slot.insertAdjacentHTML('beforeend', requoteHTML());
    slot.scrollIntoView({ block: 'nearest' });
  }

  // ---- Cards --------------------------------------------------------------

  /** Card / split submit: open the session (once), then -- for one card --
      authorise it and book. A split continues in the stepper. */
  async function payByCard(guest, requests) {
    let parts = null;
    if (method === 'split' && !flow.session) {
      parts = readSplit();
      if (!parts) return;
    }
    if (method === 'card') {
      try { await ensureCard(); } catch { return; }
      if (!card.fake && !card.complete()) { cardMessage(t('checkout.cardIncomplete')); return; }
    }
    if (!flow.session) {
      let s;
      flow.working = true;
      try {
        s = await busy(submit, () => api.startCardPayment({
          quote_id: q.quote_id, guest, special_requests: requests, ...(parts ? { parts } : {}),
        }));
      } catch (err) {
        flow.working = false;
        if (ctx.alive()) startFailed(err);
        return;
      }
      flow.working = false;
      if (!ctx.alive()) { api.abortCardPayment(s.session_id).catch(() => { /* janitor */ }); return; }
      flow.session = s;
      flow.idx = 0;
      trackSession(s.session_id);
      lockGuest(true);
      if (method === 'split') {
        paintPayInfo();
        paintCardFlow();
        submitState();
        cardFlow.scrollIntoView({ block: 'nearest' });
        return;
      }
      paintActions();
    }
    await authoriseCurrent(submit);
  }

  /** Authorises the current card with the provider; after the last one,
      completes the booking. A declined card stays current: the agent can
      retry it with another card (Stripe allows a second confirm). */
  async function authoriseCurrent(btn) {
    const s = flow.session;
    const part = s && s.parts[flow.idx];
    if (!part) return;
    try { await ensureCard(); } catch { return; }
    if (!card.fake && !card.complete()) { cardMessage(t('checkout.cardIncomplete')); return; }
    cardMessage('');
    cardStatus('');
    flow.working = true;
    cardFlow.querySelector('[data-card-cancel]')?.setAttribute('disabled', '');
    const name = (form.elements.card_name?.value || '').trim() || flow.payer;
    let res;
    // A 3-D Secure redirect leaves this page: keep what the return needs, and
    // stop the unload from aborting the session.
    const beforeRedirect = () => {
      forgetSession(s.session_id);
      saveResume({
        session: s, idx: flow.idx, method, payer: flow.payer, quote: q, searchId: entry.searchId,
        offerIds: entry.offerIds, draft: draft(),
      });
    };
    try {
      res = await busy(btn, () => card.authorise(part, name, { sessionId: s.session_id, beforeRedirect }));
    } catch {
      res = { ok: false, message: '' };
    }
    if (res.redirecting) return; // on its way to the challenge
    flow.working = false;
    if (!ctx.alive() || flow.session !== s) return; // cancelled or expired meanwhile
    if (!res.ok) {
      paintActions();
      submitState();
      cardMessage(`${res.message || t('checkout.cardNotAuthorised')} ${t('checkout.tryAnotherCard')}`, t('checkout.cardDeclinedTitle'));
      return;
    }
    await afterHeld(s, part);
  }

  /** A card is held: on to the next one, or -- the last -- book. */
  async function afterHeld(s, part) {
    flow.idx += 1;
    if (flow.idx < s.parts.length) {
      card?.clear();
      if (form.elements.card_name) form.elements.card_name.value = '';
      paintCardFlow();
      cardStatus(`<p class="r-alert r-alert--success" role="status">${icon('check-circle')}<span>${esc(t('checkout.cardHeld', {
        n: part.seq, next: s.parts[flow.idx].seq }))}</span></p>`);
      return;
    }
    await completePayment();
  }

  /** Back from the 3-D Secure challenge: ask the server what became of the card. */
  async function resumeThreeDS(r) {
    const s = r.session;
    for (const [name, value] of Object.entries(r.draft || {})) {
      if (form.elements[name]) form.elements[name].value = value;
    }
    flow.session = s;
    flow.idx = r.idx;
    flow.payer = r.payer || '';
    trackSession(s.session_id);
    lockGuest(true);
    if (s.parts.length > 1) { split.n = s.parts.length; split.amounts = s.parts.map((p) => p.amount); }
    paintPayInfo();
    paintCardFlow();
    const part = s.parts[r.idx];
    flow.working = true;
    submitState();
    paintActions();
    cardStatus(`<div class="r-card-working" role="status"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('checkout.checkingCard'))}</span></div>`);
    let st;
    try {
      st = await api.cardPartState(s.session_id, part.seq);
    } catch (err) {
      flow.working = false;
      if (!ctx.alive()) return;
      cardStatus('');
      paintActions();
      submitState();
      cardMessage(err instanceof ApiError ? err.message : '', t('checkout.cardDeclinedTitle'));
      return;
    }
    flow.working = false;
    if (!ctx.alive() || flow.session !== s) return;
    cardStatus('');
    if (st.status === 'requires_capture') { await afterHeld(s, part); return; }
    // A failed or abandoned challenge authorised nothing: the card stays to be
    // done again (another card, or the same one), and nothing is booked.
    paintActions();
    submitState();
    const why = st.risk_flagged ? t('checkout.cardFlagged') : (st.reason || t('checkout.cardNotAuthorised'));
    cardMessage(`${why} ${t('checkout.tryAnotherCard')}`, t('checkout.cardDeclinedTitle'));
  }

  /** Every card is held: book. The server captures only after the hotel says yes. */
  async function completePayment() {
    const s = flow.session;
    flow.working = true;
    if (method === 'split') paintCardFlow();
    paintActions();
    submitState();
    cardStatus(`<div class="r-card-working" role="status"><span class="r-spinner" aria-hidden="true"></span><span>${esc(t('checkout.completing'))}</span></div>`);
    // From here the server owns the session: leaving must not abort it.
    forgetSession(s.session_id);
    let b;
    try {
      b = await api.completeCardPayment(s.session_id);
    } catch (err) {
      flow.working = false;
      if (!ctx.alive()) return;
      cardStatus('');
      completeFailed(err, s);
      return;
    }
    flow.session = null;
    flow.working = false;
    if (!ctx.alive()) return;
    toast(t(b.confirming ? 'checkout.bookedConfirming' : b.status === 'on_request' ? 'checkout.bookedOnRequest' : 'checkout.booked'));
    ctx.navigate(`/bookings/${encodeURIComponent(b.id)}`, { replace: true });
  }

  function completeFailed(err, s) {
    const slot = form.querySelector('[data-error]');
    // A card the provider does not show as held: the session is open again,
    // so that card can be authorised once more.
    if (err instanceof ApiError && err.status === 409 && err.details && err.details.part) {
      const n = Number(err.details.part);
      flow.idx = Math.max(0, s.parts.findIndex((p) => p.seq === n));
      trackSession(s.session_id);
      paintCardFlow();
      submitState();
      cardMessage(t('checkout.partNotAuthorised', { n }), t('checkout.partNotAuthorisedTitle'));
      return;
    }
    flow.session = null;
    flow.dead = true;
    lockGuest(false);
    paintActions();
    submitState();
    if (err instanceof ApiError && err.code === 'network') {
      // No answer is not a refusal: the booking may have been made.
      slot.innerHTML = `${alertHTML('warning', t('checkout.completeUnknownTitle'), t('checkout.completeUnknown'))}
        <a class="r-btn r-btn--outline" href="/bookings" data-link>${icon('calendar-check')}<span>${esc(t('nav.bookings'))}</span></a>`;
    } else {
      slot.innerHTML = (err instanceof ApiError && err.status === 404
        ? alertHTML('danger', t('checkout.holdExpiredCardsTitle'), t('checkout.holdExpiredCards'))
        : errorHTML(err)) +
        `<p class="r-note">${icon('info', 'r-i--sm')}${esc(t('checkout.cardsReleased'))}</p>${requoteHTML()}`;
    }
    slot.scrollIntoView({ block: 'nearest' });
  }

  /** The session could not be opened: nothing is held. */
  function startFailed(err) {
    const slot = form.querySelector('[data-error]');
    if (err instanceof ApiError && err.status === 400 && err.field === 'parts') {
      const sl = payInfo.querySelector('[data-split-error]');
      if (sl) { sl.innerHTML = errorHTML(err); return; }
    }
    if (err instanceof ApiError && err.status === 400 && err.field) { showFormError(form, err); return; }
    if (err instanceof ApiError && err.status === 404) {
      flow.dead = true;
      submitState();
      slot.innerHTML = alertHTML('danger', t('checkout.expiredTitle'), t('checkout.expired')) + requoteHTML();
    } else if (err instanceof ApiError && err.status === 501) {
      slot.innerHTML = alertHTML('danger', t('checkout.cardsOffTitle'), t('checkout.cardsOff'));
    } else {
      slot.innerHTML = `${errorHTML(err)}<p class="r-note">${icon('info', 'r-i--sm')}${esc(t('checkout.notCharged'))}</p>`;
    }
    slot.scrollIntoView({ block: 'nearest' });
  }

  /** The split amounts, validated; null (with the reason shown) if wrong. */
  function readSplit() {
    const slot = payInfo.querySelector('[data-split-error]');
    const fail = (i, key, params) => {
      slot.innerHTML = `<p class="r-alert r-alert--danger" role="alert">${icon('alert-triangle')}<span>${esc(t(key, params))}</span></p>`;
      const el = i >= 0 ? payInfo.querySelector(`[data-part="${i}"]`) : null;
      if (el) { el.setAttribute('aria-invalid', 'true'); el.focus(); }
      slot.scrollIntoView({ block: 'nearest' });
      return null;
    };
    const lastIdx = split.n - 1;
    for (let i = 0; i < lastIdx; i++) {
      const a = split.amounts[i];
      if (!Number.isFinite(a) || a < MIN_PART) return fail(i, 'checkout.splitAmountInvalid', { n: i + 1 });
    }
    if (!(split.amounts[lastIdx] >= MIN_PART)) return fail(-1, 'checkout.splitRemainderLow', { n: split.n });
    const sum = round2(split.amounts.reduce((acc, a) => acc + a, 0));
    if (Math.abs(sum - total) > 0.005) return fail(-1, 'checkout.splitSumInvalid', { total: fmtMoneyExact(total, cur) });
    slot.innerHTML = '';
    return split.amounts.map(round2);
  }

  paintPayInfo();
  paintCardFlow();
  submitState();
  form.first_name.focus({ preventScroll: true });
  if (resume && cardsOn) resumeThreeDS(resume);
  return t('checkout.title');
}

/** What the card will be charged under the agency's card commission mode, and
    what happens to its own markup. Nothing to say when there is no markup. */
function cardTermsHTML(q) {
  const markup = round2(Number(q.card_markup) || 0);
  if (markup <= 0) return '';
  const key = q.card_commission_mode === 'invoice_refund' ? 'checkout.cardTermsInvoice' : 'checkout.cardTermsDeduct';
  return `<p class="r-note r-card-terms">${icon('info', 'r-i--sm')}<span>${esc(t(key, {
    charge: fmtMoneyExact(q.card_charge, q.currency), markup: fmtMoneyExact(markup, q.currency) }))}</span></p>`;
}

/** The split-payment editor: how many cards, and what each pays (the last
    takes the remainder). Locked while a card session is open. */
function splitEditorHTML(split, maxParts, cur, locked) {
  const counts = [];
  for (let n = 2; n <= maxParts; n++) {
    counts.push(`<option value="${n}"${n === split.n ? ' selected' : ''}>${esc(t('checkout.splitCards', { n }))}</option>`);
  }
  const rows = split.amounts.map((a, i) => {
    const last = i === split.n - 1;
    const label = last ? t('checkout.splitRemainder', { n: i + 1 }) : t('checkout.splitCardN', { n: i + 1 });
    return `<div class="r-field"><label for="c-part-${i}">${esc(label)}</label>
        <div class="r-money"><span class="r-money-cur" aria-hidden="true">${esc(cur)}</span>
          <input class="r-input r-num" id="c-part-${i}" name="part_${i}" data-part="${i}" type="text" inputmode="decimal"
            autocomplete="off" value="${esc(Number.isFinite(a) ? amountText(a) : '')}"${last ? ' readonly' : ''}${locked ? ' disabled' : ''}></div></div>`;
  }).join('');
  return `<div class="r-split" data-split>
      <div class="r-field r-split-count"><label for="c-split-n">${esc(t('checkout.splitCount'))}</label>
        <select class="r-input r-input--short" id="c-split-n" name="split_count"${locked ? ' disabled' : ''}>${counts.join('')}</select></div>
      <div class="r-split-rows">${rows}</div>
      <div data-split-error></div>
    </div>`;
}

/** The split payment's card stepper: each card done, current or to do, and
    the current card's title. */
function cardStepsHTML(s, idx) {
  const states = { done: t('checkout.stepDone'), current: t('checkout.stepCurrent'), todo: t('checkout.stepTodo') };
  const now = s.parts[idx];
  return `<ol class="r-cardsteps">${s.parts.map((p, i) => {
    const st = i < idx ? 'done' : i === idx ? 'current' : 'todo';
    return `<li class="r-cardstep is-${st}"${st === 'current' ? ' aria-current="step"' : ''}>
        <span class="r-cardstep-dot" aria-hidden="true">${st === 'done' ? icon('check', 'r-i--sm') : esc(p.seq)}</span>
        <span class="r-cardstep-text"><strong>${esc(t('checkout.splitCardN', { n: p.seq }))}</strong>
          <span class="r-num">${esc(fmtMoneyExact(p.amount, s.currency))}</span></span>
        <span class="r-cardstep-state">${esc(states[st])}</span></li>`;
  }).join('')}</ol>
    ${now ? `<h3 class="r-cardstep-title r-num">${esc(t('checkout.stepTitle', {
    n: now.seq, count: s.parts.length, amount: fmtMoneyExact(now.amount, s.currency) }))}</h3>` : ''}`;
}

/** One payment method; a disabled one says why in its hint. */
function payOptionHTML(value, method, enabled, title, hintHTML) {
  return `<label class="r-role r-pay-opt${enabled ? '' : ' is-disabled'}">
    <input type="radio" name="payment_method" value="${value}"${value === method ? ' checked' : ''}${enabled ? '' : ' disabled'}>
    <span><strong>${esc(title)}</strong>${hintHTML}</span>
  </label>`;
}

/** The card area: the steps of a split, the provider's card field (or, for
    the test gateway, a notice) and the step's own actions. */
function cardFlowHTML(stripe) {
  return `<div class="r-cardflow r-stack" data-card-flow hidden>
    <div data-steps></div>
    ${stripe ? `<div class="r-field"><label for="c-card-name">${esc(t('checkout.cardName'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
        <input class="r-input" id="c-card-name" name="card_name" type="text" autocomplete="cc-name" maxlength="100">
        <p class="r-hint">${esc(t('checkout.cardNameHint'))}</p></div>
      <div class="r-field"><span class="r-field-label" id="c-card-label">${esc(t('checkout.cardDetails'))}</span>
        <div class="r-card-input" data-card-element role="group" aria-labelledby="c-card-label"></div></div>
      <p class="r-note">${icon('lock', 'r-i--sm')}${esc(t('checkout.cardSecure'))}</p>`
    : `<p class="r-alert r-alert--info" role="note">${icon('info')}<span>${esc(t('checkout.fakeGateway'))}</span></p>`}
    <div data-card-error></div>
    <div data-card-status></div>
    <div class="r-form-actions" data-step-actions></div>
  </div>`;
}

/** n parts in whole units, the last taking the remainder (cents included). */
function equalSplit(total, n) {
  const base = Math.floor(total / n);
  const out = Array(n - 1).fill(base);
  out.push(round2(total - base * (n - 1)));
  return out;
}

/** "471", "470,5" or "470.50" -> a number; NaN unless at most two decimals. */
function parseAmount(v) {
  const s = String(v || '').trim().replace(',', '.');
  return AMOUNT.test(s) ? Number(s) : NaN;
}

function alertHTML(tone, title, body) {
  return `<div class="r-alert r-alert--${tone}" role="alert">${icon('alert-triangle')}
    <div><strong>${esc(title)}</strong><p class="r-alert-detail">${esc(body)}</p></div></div>`;
}

function searchAgainHTML() {
  return `<a class="r-btn r-btn--outline" href="/search" data-link>${icon('search')}<span>${esc(t('checkout.searchAgain'))}</span></a>`;
}

function guestFieldsHTML(d) {
  const f = (name, label, type, auto, req) => `<div class="r-field"><label for="c-${name}">${esc(label)}${
    req ? '' : ` <span class="r-optional">${esc(t('common.optional'))}</span>`}</label>
    <input class="r-input" id="c-${name}" name="${name}" type="${type}" autocomplete="${auto}" maxlength="${name === 'phone' ? 40 : 100}"
      value="${esc(d[name] || '')}"${req ? ' required' : ''}></div>`;
  return `<div class="r-grid-2">
    ${f('first_name', t('checkout.firstName'), 'text', 'off', true)}
    ${f('last_name', t('checkout.lastName'), 'text', 'off', true)}
    ${f('email', t('checkout.email'), 'email', 'off', true)}
    ${f('phone', t('checkout.phone'), 'tel', 'off', false)}
  </div>`;
}

/** The credit state under the payment options: why Book is disabled, if it is. */
export function creditNoticeHTML(cr, canPay) {
  if (!canPay) return alertHTML('danger', t('checkout.noPayTitle'), t('checkout.noPay'));
  if (cr.upstream_blocked) return alertHTML('danger', t('checkout.upstreamTitle'), t('checkout.upstream'));
  if (!cr.sufficient) {
    return alertHTML('danger', t('checkout.creditShortTitle'), t('checkout.creditShort', {
      available: fmtMoney(cr.available, cr.currency), needed: fmtMoney(cr.needed, cr.currency) }));
  }
  return `<p class="r-note r-num">${icon('check-circle', 'r-i--sm')}${esc(t('checkout.creditOk', {
    needed: fmtMoney(cr.needed, cr.currency), available: cr.unlimited ? t('credit.unlimited') : fmtMoney(cr.available, cr.currency) }))}</p>`;
}

export function summaryHTML(q) {
  const net = showNet();
  const multi = (q.rooms || []).length > 1;
  const markup = Number(q.markup_percent) > 0;
  return `<div class="r-card r-checkout-summary">
    <div class="r-countdown" data-countdown role="timer" aria-live="off">
      ${icon('clock')}<span>${esc(t('checkout.holdFor'))}</span><strong class="r-num" data-left>--:--</strong>
    </div>
    <div class="r-stack r-stack--sm">
      <h2 class="r-sum-hotel r-break">${esc(q.hotel_name)}</h2>
      ${multi ? '' : `<p class="r-sum-room r-break">${icon('bed', 'r-i--sm')}<span>${esc(q.room_name || t('search.roomUnnamed'))}</span></p>`}
    </div>
    <dl class="r-dl">
      ${multi ? roomsRowsHTML(q.rooms, q.currency) : `<div><dt>${esc(t('booking.board'))}</dt><dd>${esc(boardLabel(q.board_type))}${
        q.board_name && q.board_name.toLowerCase() !== boardLabel(q.board_type).toLowerCase() ? ` <small class="r-muted">(${esc(q.board_name)})</small>` : ''}</dd></div>`}
      ${q.bed_type ? `<div data-bed-type><dt>${esc(t('bed.label'))}</dt><dd><span class="r-break">${esc(q.bed_type)}</span>
        <small class="r-bed-note">${esc(t('bed.requestOnly'))}</small></dd></div>` : ''}
      <div><dt>${esc(t('booking.checkin'))}</dt><dd class="r-num">${esc(fmtDay(q.checkin))}</dd></div>
      <div><dt>${esc(t('booking.checkout'))}</dt><dd class="r-num">${esc(fmtDay(q.checkout))}</dd></div>
      <div><dt>${esc(t('booking.stay'))}</dt><dd>${esc(nightsText(q.nights))} · ${esc(multi || hasChildren(q.rooms) ? roomsPartyText(q.rooms) : adultsText(q.adults))}</dd></div>
    </dl>
    <div class="r-terms">${cancelTermsHTML(q.refundability, q.cancel_deadline, q.deadline_known, q.cancel_schedule,
      { currency: q.currency, net: markup ? 'toggle' : false, netOn: net })}${q.confirmation === 'on_request'
      ? `<span class="r-pill r-pill--warning">${icon('clock', 'r-i--sm')}${esc(t('rate.onRequest'))}</span>
         <span class="r-terms-line">${esc(t('checkout.onRequestHint'))}</span>` : ''}</div>
    ${taxIncludedHTML(q.taxes)}
    <div class="r-sum-price">
      <span class="r-muted">${esc(t('checkout.total'))}</span>
      <span class="r-price r-price--xl r-num">${esc(fmtMoney(q.total, q.currency))}</span>
      <span class="r-muted r-num">${esc(t('price.perNightAvg', { price: fmtMoney(q.nightly, q.currency) }))}</span>
      ${markup ? `<label class="r-switch"><input type="checkbox" data-net-toggle${net ? ' checked' : ''}><span>${esc(t('price.showNet'))}</span></label>
        <span class="r-net r-num" data-net${net ? '' : ' hidden'}>${esc(t('checkout.yourPrice', { price: fmtMoney(q.net_total, q.currency) }))}</span>` : ''}
    </div>
    ${taxAtPropertyHTML(q.taxes)}${taxNoticeHTML(q.taxes)}
  </div>`;
}
