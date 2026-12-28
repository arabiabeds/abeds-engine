/* Help: /support is the assistant chat, the ticket form and the agent's
   tickets; /support/tickets/<id> is one ticket. The assistant only ever
   PROPOSES actions (internal/retail/support_assistant.go): sending a voucher
   and cancelling a booking are buttons here, and the press goes through the
   ordinary endpoints with the agent's own permissions. A conversation handed
   off as a ticket travels with it, so nothing is retyped. */

import { t } from './i18n.js';
import {
  api, esc, icon, fmtDateTime, fmtMoneyExact, errorHTML, loadingHTML, showFormError, clearFormError, localError,
  busy, toast,
} from './core.js';
import { disputeStatusPill } from './page-disputes.js';

const CONV_KEY = 'retail.support.conversation';
const MAX_SUBJECT = 80;

const readConv = () => { try { return Number(sessionStorage.getItem(CONV_KEY)) || 0; } catch { return 0; } };
const writeConv = (id) => {
  try { if (id) sessionStorage.setItem(CONV_KEY, String(id)); else sessionStorage.removeItem(CONV_KEY); } catch { /* private mode: the chat just starts fresh */ }
};

export async function render(ctx) {
  const rest = location.pathname.slice('/support'.length).replace(/^\//, '');
  const m = /^tickets\/(\d+)$/.exec(rest);
  if (m) return renderTicket(ctx, m[1]);
  if (rest) { ctx.navigate('/support', { replace: true }); return t('support.title'); }
  return renderHelp(ctx);
}

/* ---- the help screen ---------------------------------------------------- */

async function renderHelp(ctx) {
  ctx.main.innerHTML = `<section class="r-page">${loadingHTML()}</section>`;
  const cfg = await api.supportConfig();
  const bookingID = /^\d+$/.test(new URLSearchParams(location.search).get('booking_id') || '')
    ? Number(new URLSearchParams(location.search).get('booking_id')) : 0;
  let convID = cfg.assistant ? readConv() : 0;
  let messages = [];
  if (convID) {
    try {
      const c = await api.supportConversation(convID);
      messages = c.messages || [];
      if (c.ticket_id) { convID = 0; writeConv(0); messages = []; } // already handed off: start fresh
    } catch { convID = 0; writeConv(0); }
  }
  const tickets = (await api.supportTickets({ limit: 25 })).tickets || [];
  if (!ctx.alive()) return t('support.title');

  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <header class="r-page-head"><div><h1>${esc(t('support.title'))}</h1><p class="r-muted">${esc(t(cfg.assistant ? 'support.lead' : 'support.leadNoAssistant'))}</p></div></header>
    <div class="r-grid-2">
      ${cfg.assistant ? `<section class="r-card r-stack" aria-label="${esc(t('support.assistant.title'))}">
        <h2 class="r-card-title">${icon('sparkles')}<span>${esc(t('support.assistant.title'))}</span></h2>
        <ul class="r-thread" data-chat aria-live="polite"></ul>
        <form class="r-form" data-say novalidate><div data-error></div>
          <div class="r-field"><label for="s-say">${esc(t('support.assistant.ask'))}</label>
            <textarea class="r-input r-textarea" id="s-say" name="message" rows="2" maxlength="1000" placeholder="${esc(t('support.assistant.placeholder'))}"></textarea></div>
          <div class="r-form-actions">
            <button type="button" class="r-btn r-btn--ghost" data-new>${esc(t('support.assistant.new'))}</button>
            <button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('support.assistant.send'))}</span></button></div>
          <p class="r-hint">${esc(t('support.assistant.disclaimer'))}</p></form>
      </section>` : ''}
      <section class="r-card r-stack" data-ticket-card>
        <h2 class="r-card-title">${icon('message-square')}<span>${esc(t('support.ticket.title'))}</span></h2>
        <p class="r-muted">${esc(t('support.ticket.lead'))}</p>
        <form class="r-form" data-ticket novalidate><div data-error></div>
          <p class="r-note" data-attached hidden>${icon('info', 'r-i--sm')}<span>${esc(t('support.ticket.attached'))}</span></p>
          <div class="r-field"><label for="t-subject">${esc(t('support.ticket.subject'))}</label>
            <input class="r-input" id="t-subject" name="subject" maxlength="200" required></div>
          <div class="r-field"><label for="t-message">${esc(t('support.ticket.message'))}</label>
            <textarea class="r-input r-textarea" id="t-message" name="message" rows="5" maxlength="5000" required></textarea></div>
          <div class="r-form-actions"><button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('support.ticket.submit'))}</span></button></div>
        </form>
      </section>
    </div>
    <section class="r-stack"><h2 class="r-section-title">${esc(t('support.tickets.title'))}</h2>
    ${tickets.length ? `<div class="r-card r-card--flush"><table class="r-table">
      <thead><tr><th scope="col">${esc(t('disputes.reference'))}</th><th scope="col">${esc(t('support.ticket.subject'))}</th>
        <th scope="col">${esc(t('disputes.status'))}</th><th scope="col">${esc(t('disputes.next'))}</th><th scope="col">${esc(t('disputes.created'))}</th></tr></thead>
      <tbody>${tickets.map((k) => `<tr><td data-label="${esc(t('disputes.reference'))}"><a class="r-link r-mono" href="/support/tickets/${esc(k.id)}" data-link>${esc(k.reference)}</a></td>
        <td data-label="${esc(t('support.ticket.subject'))}" class="r-break">${esc(k.subject)}</td><td data-label="${esc(t('disputes.status'))}">${disputeStatusPill(k.status)}</td>
        <td data-label="${esc(t('disputes.next'))}">${esc(t('support.next.' + k.next_step))}</td><td data-label="${esc(t('disputes.created'))}" class="r-num">${esc(fmtDateTime(k.created_at))}</td></tr>`).join('')}</tbody></table></div>`
    : `<div class="r-card r-empty"><p>${esc(t('support.tickets.none'))}</p></div>`}</section>
  </section>`;

  const chat = ctx.main.querySelector('[data-chat]');
  const say = ctx.main.querySelector('[data-say]');
  const ticket = ctx.main.querySelector('[data-ticket]');

  /** Fills the ticket form from the conversation: nothing is retyped, the
      agent can still edit before sending. */
  const prefill = () => {
    const mine = messages.filter((m) => m.role === 'user').map((m) => m.body);
    if (mine.length) {
      if (!ticket.subject.value) ticket.subject.value = mine[0].slice(0, MAX_SUBJECT);
      if (!ticket.message.value) ticket.message.value = mine.join('\n\n').slice(0, 5000);
    }
    ticket.querySelector('[data-attached]').hidden = !(convID && messages.length);
  };
  const toHuman = () => { prefill(); ticket.scrollIntoView({ behavior: 'smooth', block: 'center' }); ticket.subject.focus(); };

  if (chat) {
    const paint = () => {
      chat.innerHTML = (messages.length ? messages : [{ role: 'assistant', body: t('support.assistant.welcome'), id: 0 }]).map(msgHTML).join('');
      chat.lastElementChild?.scrollIntoView({ block: 'nearest' });
    };
    const msgHTML = (m) => `<li class="r-thread-item${m.role === 'assistant' ? ' r-thread-item--ops' : ''}" data-id="${esc(m.id)}">
      <p class="r-thread-meta"><strong>${esc(m.role === 'assistant' ? t('support.assistant.name') : t('support.you'))}</strong></p>
      <p class="r-pre">${esc(m.body)}</p>${(m.actions || []).map(actionHTML).join('')}</li>`;
    paint();
    prefill();
    chat.addEventListener('click', (e) => onAction(e, { toHuman }));
    say.addEventListener('submit', async (e) => {
      e.preventDefault();
      clearFormError(say);
      const text = say.message.value.trim();
      if (!text) { showFormError(say, localError('support.assistant.empty', 'message')); return; }
      messages.push({ role: 'user', body: text, id: 'u' });
      say.message.value = '';
      paint();
      chat.insertAdjacentHTML('beforeend', `<li class="r-thread-item r-thread-item--ops" data-pending>${loadingHTML()}</li>`);
      try {
        const res = await busy(say.querySelector('[type=submit]'), () => api.supportSay(convID || 0, text));
        convID = res.conversation_id;
        writeConv(convID);
        messages.push(res.message);
      } catch (err) {
        showFormError(say, err);
      }
      if (ctx.alive()) { paint(); prefill(); }
    });
    say.message.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); say.requestSubmit(); }
    });
    say.querySelector('[data-new]').addEventListener('click', () => {
      convID = 0; messages = []; writeConv(0); paint(); prefill();
    });
  }

  if (bookingID) ticket.dataset.booking = String(bookingID);
  ticket.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(ticket);
    try {
      const made = await busy(ticket.querySelector('[type=submit]'), () => api.createSupportTicket({
        conversation_id: convID && messages.length ? convID : 0, booking_id: bookingID,
        subject: ticket.subject.value.trim(), message: ticket.message.value.trim(),
      }));
      writeConv(0);
      toast(t('support.ticket.created', { ref: made.reference }));
      if (ctx.alive()) ctx.navigate(`/support/tickets/${made.id}`);
    } catch (err) { showFormError(ticket, err); }
  });
  return t('support.title');
}

/* ---- proposed actions: buttons, never automatic ---------------------------- */

function actionHTML(a) {
  const ref = esc(a.itinerary_id || a.booking_id);
  switch (a.type) {
    case 'share_voucher':
      return `<div class="r-note" data-action="share_voucher" data-booking="${esc(a.booking_id)}" data-email="${esc(a.email || '')}">
        <button type="button" class="r-btn r-btn--outline" data-do="open-voucher">${icon('send')}<span>${esc(t('support.action.voucher'))} · ${esc(a.hotel_name || '')} ${ref}</span></button></div>`;
    case 'cancel_booking':
      return `<div class="r-note" data-action="cancel_booking" data-booking="${esc(a.booking_id)}">
        <button type="button" class="r-btn r-btn--outline" data-do="open-cancel">${icon('flag')}<span>${esc(t('support.action.cancel'))} · ${esc(a.hotel_name || '')} ${ref}</span></button></div>`;
    case 'open_ticket':
      return `<div class="r-note"><button type="button" class="r-btn r-btn--primary" data-do="human">${icon('message-square')}<span>${esc(t('support.action.human'))}</span></button></div>`;
    default:
      return '';
  }
}

async function onAction(e, { toHuman }) {
  const btn = e.target.closest('[data-do]');
  if (!btn) return;
  const box = btn.closest('[data-action]');
  const id = box?.dataset.booking;
  switch (btn.dataset.do) {
    case 'human':
      toHuman();
      break;
    case 'open-voucher': {
      const email = box.dataset.email || '';
      box.innerHTML = `<form class="r-form" data-voucher novalidate><div data-error></div>
        <div class="r-field"><label>${esc(t('support.action.voucherTo'))}
          <input class="r-input" name="email" type="email" value="${esc(email)}" required></label></div>
        <div class="r-form-actions"><button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('support.action.voucherSend'))}</span></button></div></form>`;
      const form = box.querySelector('form');
      form.addEventListener('submit', async (ev) => {
        ev.preventDefault();
        clearFormError(form);
        try {
          await busy(form.querySelector('[type=submit]'), () => api.shareVoucher(id, { email: form.email.value.trim(), lang: '', show_price: false }));
          box.innerHTML = `<span>${esc(t('support.action.voucherSent'))}</span>`;
        } catch (err) { showFormError(form, err); }
      });
      form.email.focus();
      break;
    }
    case 'open-cancel': {
      btn.disabled = true;
      try {
        const v = await api.cancellation(id);
        box.innerHTML = `<p>${esc(t('support.action.cancelTerms', { refund: fmtMoneyExact(v.refund, v.currency), penalty: fmtMoneyExact(v.penalty, v.currency) }))}</p>
          <div class="r-form-actions"><button type="button" class="r-btn r-btn--danger" data-do="confirm-cancel">${esc(t('support.action.cancelConfirm'))}</button></div><div data-error></div>`;
      } catch (err) { btn.disabled = false; box.querySelector('[data-error]')?.remove(); box.insertAdjacentHTML('beforeend', `<div data-error>${errorHTML(err)}</div>`); }
      break;
    }
    case 'confirm-cancel':
      try {
        await busy(btn, () => api.cancelBooking(id, 'Cancelled from the support assistant'));
        box.innerHTML = `<span>${esc(t('support.action.cancelled'))}</span>`;
        toast(t('support.action.cancelled'));
      } catch (err) { box.querySelector('[data-error]').innerHTML = errorHTML(err); }
      break;
    default:
  }
}

/* ---- one ticket -------------------------------------------------------- */

async function renderTicket(ctx, id) {
  const k = await api.supportTicket(id);
  if (!ctx.alive()) return t('support.title');
  paintTicket(ctx, k);
  return `${k.reference} · ${k.subject}`;
}

function paintTicket(ctx, k) {
  const msgs = k.messages || [];
  const tone = k.next_step === 'reply' ? 'warning' : 'info';
  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <div><a class="r-link" href="/support" data-link>${icon('arrow-left', 'r-i--sm')}${esc(t('support.back'))}</a></div>
    <header class="r-page-head"><div>
      <p class="r-eyebrow">${esc(t('disputes.reference'))} <span class="r-mono">${esc(k.reference)}</span></p>
      <h1 class="r-break">${esc(k.subject)}</h1>
      <div class="r-badges">${disputeStatusPill(k.status)}</div></div></header>
    ${k.next_step !== 'none' ? `<div class="r-alert r-alert--${tone}" role="status">${icon('info')}<div><strong>${esc(t('dispute.nextTitle'))}</strong>
      <p class="r-alert-detail">${esc(t('support.next.' + k.next_step))}</p></div></div>` : ''}
    <div class="r-grid-2">
      <section class="r-card r-stack">
        <h2 class="r-card-title">${icon('message-square')}<span>${esc(t('support.ticket.details'))}</span></h2>
        <dl class="r-dl"><div><dt>${esc(t('disputes.created'))}</dt><dd>${esc(fmtDateTime(k.created_at))}</dd></div>
          ${k.booking_id ? `<div><dt>${esc(t('disputes.booking'))}</dt><dd><a class="r-link" href="/bookings/${esc(k.booking_id)}" data-link>${esc(k.itinerary_id || k.booking_id)}</a></dd></div>` : ''}</dl>
        <p class="r-pre">${esc(k.message)}</p>
        ${k.conversation_id ? `<p class="r-note">${icon('info', 'r-i--sm')}<span>${esc(t('support.ticket.attached'))}</span></p>` : ''}
      </section>
      <section class="r-card r-stack">
        <h2 class="r-card-title">${icon('message-square')}<span>${esc(t('support.ticket.messages'))}</span></h2>
        ${msgs.length ? `<ul class="r-thread">${msgs.map((m) => `<li class="r-thread-item${m.from_operations ? ' r-thread-item--ops' : ''}">
          <p class="r-thread-meta"><strong>${esc(m.from_operations ? t('dispute.fromOps') : m.author)}</strong> · ${esc(fmtDateTime(m.created_at))}</p>
          <p class="r-pre">${esc(m.body)}</p></li>`).join('')}</ul>` : `<p class="r-muted">${esc(t('dispute.noMessages'))}</p>`}
        ${k.is_open ? `<form class="r-form" data-comment novalidate><div data-error></div>
          <div class="r-field"><label for="k-body">${esc(t('dispute.addComment'))}</label>
            <textarea class="r-input r-textarea" id="k-body" name="body" rows="3" maxlength="5000"></textarea></div>
          <div class="r-form-actions"><button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('dispute.send'))}</span></button></div></form>`
    : `<p class="r-note">${icon('info', 'r-i--sm')}<span>${esc(t('support.ticket.closed'))}</span></p>`}
      </section>
    </div></section>`;
  const comment = ctx.main.querySelector('[data-comment]');
  comment?.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(comment);
    const body = comment.body.value.trim();
    if (!body) { showFormError(comment, localError('dispute.commentEmpty', 'body')); return; }
    try {
      await busy(comment.querySelector('[type=submit]'), () => api.commentSupportTicket(k.id, body));
      toast(t('dispute.commentSent'));
      if (ctx.alive()) paintTicket(ctx, await api.supportTicket(k.id));
    } catch (err) { showFormError(comment, err); }
  });
}
