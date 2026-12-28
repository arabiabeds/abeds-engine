/* One quotation (/offers/{id}): the editor. Hotels and room types the agent
   picked from search results, each line with the agency's own cost (net), a
   commission and a markup, and the customer price that comes out. The
   customer document (PDF / e-mail) shows only the customer price. A line is a
   snapshot of what the search showed: "Book" searches again, so the price is
   re-quoted and never booked from here. Not the quote of quote-store.js. */

import { t } from './i18n.js';
import {
  api, esc, icon, fmtDay, fmtDateTime, fmtMoney2, errorHTML, busy, openDialog, toast, localError, offerPDFURL,
  languageName,
} from './core.js';
import { boardLabel, nightsText, starsHTML, partyText, fromServerParty, toQuery, parseParams, refundPillHTML, cancelLineText } from './search-ui.js';
import { notificationHTML } from './fragments.js';
import { currentOffer, setCurrentOffer } from './offer-store.js';

export async function render(ctx) {
  const id = decodeURIComponent(location.pathname.slice('/offers/'.length)).trim();
  const o = await api.offer(id);
  if (!ctx.alive()) return t('nav.offers');
  const view = new URLSearchParams(location.search).get('view') === 'compare' ? 'compare' : 'list';
  const st = { o, view };
  paint(ctx, st);
  loadNotifications(ctx, st);
  return o.title || t('offer.untitled');
}

/** The search that books a line again: the same hotel, dates and party. */
function bookURL(l) {
  const q = new URLSearchParams({ pid: l.property_id, ci: l.checkin, co: l.checkout });
  const p = parseParams(q.toString());
  const party = fromServerParty(l.occupancies);
  if (party.length) { p.party = party; p.a = party[0].adults; p.r = party.length; }
  p.near = false;
  return `/search?${toQuery({ ...p, sort: 'distance' })}`;
}

function groupHotels(lines) {
  const order = [];
  const by = new Map();
  for (const l of lines) {
    if (!by.has(l.property_id)) { by.set(l.property_id, []); order.push(l.property_id); }
    by.get(l.property_id).push(l);
  }
  return order.map((pid) => ({ pid, lines: by.get(pid) }));
}

function cancelText(l) {
  if (l.refundability === 'non_refundable') return t('offer.nonRefundable');
  const line = cancelLineText(l.refundability, l.cancel_deadline, l.deadline_known);
  if (l.refundability === 'partially_refundable') return line ? `${t('refund.partially_refundable')} · ${line}` : t('refund.partially_refundable');
  return line || t('refund.refundable');
}

/** A hotel's cancellation in the comparison: its best line's state. Free
    cancellation only for a refundable line whose free window is still open
    (or not stated yet); a partially refundable one is its own state. */
function compareCancelHTML(h, now = Date.now()) {
  const open = (l) => !l.cancel_deadline || new Date(l.cancel_deadline).getTime() > now;
  if (h.lines.some((l) => l.refundability === 'refundable' && open(l))) {
    return `<span class="r-pill r-pill--success" data-refund="refundable">${icon('free-cancellation', 'r-i--sm')}${esc(t('rate.freeCancellation'))}</span>`;
  }
  if (h.lines.some((l) => l.refundability === 'partially_refundable')) return refundPillHTML('partially_refundable');
  // A refundable line whose free window has passed: refundable, not free any more.
  if (h.lines.some((l) => l.refundability === 'refundable')) return refundPillHTML('refundable');
  return refundPillHTML('non_refundable');
}

function paint(ctx, st) {
  const { o } = st;
  const cur = currentOffer();
  const edit = o.can_edit;
  const hotels = groupHotels(o.lines);
  const cc = o.currency;
  const ro = edit ? '' : ' disabled';
  ctx.main.innerHTML = `<section class="r-page r-page--wide r-offer">
    <div><a class="r-link" href="/offers" data-link>${icon('arrow-left', 'r-i--sm')}${esc(t('offer.back'))}</a></div>
    <header class="r-page-head"><div>
      <h1 class="r-break">${esc(o.title || t('offer.untitled'))}</h1>
      <p class="r-muted">${esc(t('offer.byLine', { user: o.user_name, agency: o.agency_name }))} · ${esc(fmtDateTime(o.updated_at))}
        <span class="r-pill r-pill--${o.status === 'sent' ? 'success' : 'neutral'}">${esc(t(o.status === 'sent' ? 'offers.status.sent' : 'offers.status.draft'))}</span>
        ${cur && cur.id === o.id ? `<span class="r-pill r-pill--info">${esc(t('offers.current'))}</span>` : ''}</p>
    </div>
    <div class="r-form-actions r-form-actions--start">
      ${edit && !(cur && cur.id === o.id) ? `<button type="button" class="r-btn r-btn--outline" data-current>${icon('check')}<span>${esc(t('offer.makeCurrent'))}</span></button>` : ''}
      <a class="r-btn r-btn--outline" href="/search" data-link>${icon('plus')}<span>${esc(t('offer.addMore'))}</span></a>
    </div></header>
    <div data-msg role="status"></div>
    <form class="r-card r-form" data-head novalidate>
      <div class="r-grid-2">
        <div class="r-field"><label for="of-title">${esc(t('offer.fieldTitle'))}</label>
          <input class="r-input" id="of-title" name="title" maxlength="200" value="${esc(o.title)}" placeholder="${esc(t('offer.untitled'))}"${ro}></div>
        <div class="r-field"><label for="of-cust">${esc(t('offer.fieldCustomer'))}</label>
          <input class="r-input" id="of-cust" name="customer_name" maxlength="200" value="${esc(o.customer_name)}"${ro}></div>
      </div>
      <div class="r-field"><label for="of-notes">${esc(t('offer.fieldNotes'))}</label>
        <textarea class="r-input r-textarea" id="of-notes" name="notes" rows="2" maxlength="2000"${ro}>${esc(o.notes)}</textarea>
        <p class="r-hint">${esc(t('offer.notesHint'))}</p></div>
      ${edit ? `<div class="r-form-actions r-form-actions--start"><button type="submit" class="r-btn r-btn--outline">${icon('save')}<span>${esc(t('common.save'))}</span></button></div>` : ''}
    </form>
    ${o.lines.length ? `
    <div class="r-offer-bar">
      <div class="r-offer-views" role="group" aria-label="${esc(t('offer.view'))}">
        <button type="button" class="r-btn r-btn--sm ${st.view === 'list' ? 'r-btn--primary' : 'r-btn--outline'}" data-view="list" aria-pressed="${st.view === 'list'}">${icon('list')}<span>${esc(t('offer.viewList'))}</span></button>
        <button type="button" class="r-btn r-btn--sm ${st.view === 'compare' ? 'r-btn--primary' : 'r-btn--outline'}" data-view="compare" aria-pressed="${st.view === 'compare'}">${icon('layout-grid')}<span>${esc(t('offer.viewCompare'))}</span></button>
      </div>
    </div>
    ${st.view === 'compare' ? compareHTML(hotels, cc, edit) : hotels.map((h) => hotelHTML(h, cc, edit)).join('')}
    ${totalsHTML(o)}
    ${documentHTML(o, edit)}`
    : `<div class="r-card r-empty">${icon('file-text', 'r-i--xl')}<h2>${esc(t('offer.empty'))}</h2><p>${esc(t('offer.emptyHint'))}</p>
        <a class="r-btn r-btn--primary" href="/search" data-link>${icon('search')}<span>${esc(t('nav.search'))}</span></a></div>`}
    <section class="r-card" aria-labelledby="of-mails"><h2 class="r-card-title" id="of-mails">${icon('mail')}<span>${esc(t('notifs.title'))}</span></h2>
      <div data-notifs-body><p class="r-muted">${esc(t('common.loading'))}</p></div></section>
    ${edit ? `<div class="r-form-actions r-form-actions--start"><button type="button" class="r-btn r-btn--ghost r-danger" data-delete>${icon('trash-2')}<span>${esc(t('offer.delete'))}</span></button></div>` : ''}
  </section>`;
  wire(ctx, st);
}

function hotelHTML({ pid, lines }, cc, edit) {
  const f = lines[0];
  const sub = lines.reduce((n, l) => n + l.customer, 0);
  const place = [f.hotel_address].filter(Boolean).join(', ');
  const stay = `${fmtDay(f.checkin)} – ${fmtDay(f.checkout)} · ${nightsText(f.nights)} · ${partyText(fromServerParty(f.occupancies))}`;
  return `<section class="r-card r-offer-hotel" data-hotel="${esc(pid)}">
    <div class="r-offer-hotel-head">
      <div class="r-offer-thumb">${f.image_url ? `<img src="${esc(f.image_url)}" alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer">` : icon('image', 'r-i--xl')}</div>
      <div class="r-offer-hotel-info">
        <h2 class="r-card-title r-break">${esc(f.hotel_name)}</h2>
        ${starsHTML(f.hotel_stars)}
        ${place ? `<p class="r-hotel-place">${icon('map-pin', 'r-i--sm')}<span>${esc(place)}</span></p>` : ''}
        <p class="r-muted r-num">${esc(stay)}</p>
      </div>
      <div class="r-offer-hotel-actions">
        <a class="r-btn r-btn--primary r-btn--sm" href="${esc(bookURL(f))}" data-link>${icon('arrow-right', 'r-i--sm')}<span>${esc(t('offer.book'))}</span></a>
        ${edit ? `<button type="button" class="r-btn r-btn--ghost r-btn--sm" data-remove-hotel="${esc(pid)}">${icon('trash-2', 'r-i--sm')}<span>${esc(t('offer.removeHotel'))}</span></button>` : ''}
      </div>
    </div>
    <div class="r-table-wrap"><table class="r-table r-offer-table">
      <thead><tr>
        <th scope="col">${esc(t('offer.colRoom'))}</th><th scope="col">${esc(t('offer.colCancel'))}</th>
        <th scope="col" class="r-right">${esc(t('offer.colNet'))}</th><th scope="col">${esc(t('offer.colCommission'))}</th>
        <th scope="col">${esc(t('offer.colMarkup'))}</th><th scope="col" class="r-right">${esc(t('offer.colCustomer'))}</th><th scope="col"><span class="r-sr">${esc(t('offer.colActions'))}</span></th>
      </tr></thead>
      <tbody>${lines.map((l) => lineHTML(l, cc, edit)).join('')}</tbody>
      <tfoot><tr><th scope="row" colspan="5" class="r-right">${esc(t('offer.hotelSubtotal'))}</th><td class="r-right r-num"><strong>${esc(fmtMoney2(sub, cc))}</strong></td><td></td></tr></tfoot>
    </table></div>
  </section>`;
}

function lineHTML(l, cc, edit) {
  const ro = edit ? '' : ' disabled';
  const pct = l.markup_mode === 'percent';
  return `<tr data-line="${esc(l.id)}">
    <td data-label="${esc(t('offer.colRoom'))}"><span><strong class="r-break">${esc(l.room_name || t('search.roomUnnamed'))}</strong><br><small class="r-muted">${esc(boardLabel(l.board_type))}${
      l.board_name && l.board_name.toLowerCase() !== boardLabel(l.board_type).toLowerCase() ? ` · ${esc(l.board_name)}` : ''}</small></span></td>
    <td data-label="${esc(t('offer.colCancel'))}"><small class="r-num">${esc(cancelText(l))}</small></td>
    <td data-label="${esc(t('offer.colNet'))}" class="r-right r-num">${esc(fmtMoney2(l.net, cc))}</td>
    <td data-label="${esc(t('offer.colCommission'))}"><div class="r-offer-cell"><div class="r-offer-input"><input class="r-input r-input--num" name="commission_percent" type="number" inputmode="decimal" min="0" max="1000" step="0.01"
        value="${esc(l.commission_percent)}" aria-label="${esc(t('offer.commissionPct'))}"${ro}><span class="r-muted">%</span></div>
      <small class="r-muted r-num">+ ${esc(fmtMoney2(l.commission, cc))}</small></div></td>
    <td data-label="${esc(t('offer.colMarkup'))}"><div class="r-offer-cell"><div class="r-offer-input"><input class="r-input r-input--num" name="markup_value" type="number" inputmode="decimal" min="0" step="0.01"
        value="${esc(l.markup_value)}" aria-label="${esc(t('offer.markupValue'))}"${ro}>
      <select class="r-input r-input--mode" name="markup_mode" aria-label="${esc(t('offer.markupMode'))}"${ro}>
        <option value="amount"${pct ? '' : ' selected'}>${esc(cc)}</option><option value="percent"${pct ? ' selected' : ''}>%</option></select></div>
      <small class="r-muted r-num">+ ${esc(fmtMoney2(l.markup, cc))}</small></div></td>
    <td data-label="${esc(t('offer.colCustomer'))}" class="r-right r-num"><strong>${esc(fmtMoney2(l.customer, cc))}</strong></td>
    <td class="r-right">${edit ? `<button type="button" class="r-btn r-btn--ghost r-btn--icon-sm" data-remove-line="${esc(l.id)}" title="${esc(t('offer.removeRoom'))}">${icon('trash-2', 'r-i--sm')}<span class="r-sr">${esc(t('offer.removeRoom'))}</span></button>` : ''}</td>
  </tr>`;
}

/** Side by side: one column per hotel, to shortlist before sending. */
function compareHTML(hotels, cc, edit) {
  const row = (label, cell) => `<tr><th scope="row">${esc(label)}</th>${hotels.map((h) => `<td>${cell(h)}</td>`).join('')}</tr>`;
  const lowest = (h, k) => Math.min(...h.lines.map((l) => l[k]));
  return `<div class="r-card r-card--flush r-table-wrap r-compare-wrap" tabindex="0" role="region" aria-label="${esc(t('offer.viewCompare'))}"><table class="r-table r-compare">
    <thead><tr><td></td>${hotels.map((h) => `<th scope="col"><span class="r-break">${esc(h.lines[0].hotel_name)}</span></th>`).join('')}</tr></thead>
    <tbody>
      ${row(t('offer.cmpPhoto'), (h) => (h.lines[0].image_url
        ? `<img class="r-compare-img" src="${esc(h.lines[0].image_url)}" alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer">` : icon('image', 'r-i--xl')))}
      ${row(t('offer.cmpStars'), (h) => starsHTML(h.lines[0].hotel_stars) || '—')}
      ${row(t('offer.cmpAddress'), (h) => esc(h.lines[0].hotel_address || '—'))}
      ${row(t('offer.cmpStay'), (h) => `<span class="r-num">${esc(fmtDay(h.lines[0].checkin))} – ${esc(fmtDay(h.lines[0].checkout))}<br>${esc(nightsText(h.lines[0].nights))}</span>`)}
      ${row(t('offer.cmpRooms'), (h) => `<ul class="r-compare-rooms">${h.lines.map((l) => `<li><span class="r-break">${esc(l.room_name || t('search.roomUnnamed'))}</span>
        <small class="r-muted"> · ${esc(boardLabel(l.board_type))}</small><br><span class="r-num">${esc(fmtMoney2(l.customer, cc))}</span></li>`).join('')}</ul>`)}
      ${row(t('offer.cmpFrom'), (h) => `<strong class="r-num">${esc(fmtMoney2(lowest(h, 'customer'), cc))}</strong>`)}
      ${row(t('offer.cmpNetFrom'), (h) => `<span class="r-num r-muted">${esc(fmtMoney2(lowest(h, 'net'), cc))}</span>`)}
      ${row(t('offer.cmpCancel'), (h) => compareCancelHTML(h))}
      <tr><td></td>${hotels.map((h) => `<td><div class="r-offer-hotel-actions">
        <a class="r-btn r-btn--primary r-btn--sm" href="${esc(bookURL(h.lines[0]))}" data-link>${icon('arrow-right', 'r-i--sm')}<span>${esc(t('offer.book'))}</span></a>
        ${edit ? `<button type="button" class="r-btn r-btn--outline r-btn--sm" data-remove-hotel="${esc(h.pid)}">${icon('trash-2', 'r-i--sm')}<span>${esc(t('offer.removeHotel'))}</span></button>` : ''}
      </div></td>`).join('')}</tr>
    </tbody></table></div>`;
}

function totalsHTML(o) {
  const cc = o.currency;
  const tot = o.total;
  return `<section class="r-card r-offer-totals" aria-labelledby="of-totals">
    <h2 class="r-card-title" id="of-totals">${icon('calculator')}<span>${esc(t('offer.totals'))}</span></h2>
    <dl class="r-offer-sum">
      <div><dt>${esc(t('offer.totalNet'))}</dt><dd class="r-num">${esc(fmtMoney2(tot.net, cc))}</dd></div>
      <div><dt>${esc(t('offer.totalCommission'))}</dt><dd class="r-num">+ ${esc(fmtMoney2(tot.commission, cc))}</dd></div>
      <div><dt>${esc(t('offer.totalMarkup'))}</dt><dd class="r-num">+ ${esc(fmtMoney2(tot.markup, cc))}</dd></div>
      <div class="r-offer-sum-main"><dt>${esc(t('offer.totalCustomer'))}</dt><dd class="r-num">${esc(fmtMoney2(tot.customer, cc))}</dd></div>
    </dl>
    <p class="r-hint">${esc(t('offer.totalsHint', { n: o.lines.length, hotels: o.hotels }))}</p>
  </section>`;
}

function documentHTML(o, edit) {
  return `<section class="r-card r-stack" aria-labelledby="of-doc" data-doc>
    <h2 class="r-card-title" id="of-doc">${icon('printer')}<span>${esc(t('offer.document'))}</span></h2>
    <p class="r-hint">${esc(t('offer.documentHint'))}</p>
    <div class="r-field"><label for="of-lang">${esc(t('offer.docLanguage'))}</label>
      <select class="r-input" id="of-lang" name="lang">
        <option value="">${esc(t('lang.agencyDefault'))}</option>
        <option value="tr">${esc(t('lang.tr'))}</option>
        <option value="en">${esc(t('lang.en'))}</option>
      </select></div>
    <div class="r-form-actions r-form-actions--start">
      <a class="r-btn r-btn--primary" data-pdf-open target="_blank" rel="noopener">${icon('external-link')}<span>${esc(t('offer.docOpen'))}</span></a>
      <a class="r-btn r-btn--outline" data-pdf-download target="_blank" rel="noopener">${icon('download')}<span>${esc(t('voucher.download'))}</span></a>
      ${edit ? `<button type="button" class="r-btn r-btn--outline" data-email>${icon('send')}<span>${esc(t('offer.email'))}</span></button>` : ''}
    </div>
  </section>`;
}

function wire(ctx, st) {
  // Listeners go on the section this paint made, not on ctx.main: main outlives
  // every repaint and would collect one more listener each time.
  const main = ctx.main.firstElementChild;
  const msg = main.querySelector('[data-msg]');
  const fail = (e) => { msg.innerHTML = errorHTML(e); msg.scrollIntoView({ block: 'nearest' }); };
  // Every change answers the whole offer: repaint from it, keeping the scroll.
  const apply = (o) => {
    st.o = o;
    if (currentOffer() && currentOffer().id === o.id) setCurrentOffer(o);
    const y = window.scrollY;
    paint(ctx, st);
    window.scrollTo(0, y);
    loadNotifications(ctx, st);
  };

  main.querySelector('[data-head]')?.addEventListener('submit', async (e) => {
    e.preventDefault();
    const f = e.currentTarget.elements;
    try {
      const o = await busy(e.submitter || e.currentTarget.querySelector('[type=submit]'),
        () => api.updateOffer(st.o.id, { title: f.title.value, customer_name: f.customer_name.value, notes: f.notes.value }));
      apply(o);
      toast(t('offer.saved'));
    } catch (err) { fail(err); }
  });

  main.querySelector('[data-current]')?.addEventListener('click', () => { setCurrentOffer(st.o); paint(ctx, st); loadNotifications(ctx, st); toast(t('offer.isCurrent')); });

  main.querySelector('.r-offer-bar')?.addEventListener('click', (e) => {
    const b = e.target.closest('[data-view]');
    if (!b || b.dataset.view === st.view) return;
    st.view = b.dataset.view;
    history.replaceState(null, '', st.view === 'compare' ? `/offers/${st.o.id}?view=compare` : `/offers/${st.o.id}`);
    paint(ctx, st);
    loadNotifications(ctx, st);
  });

  // Commission and markup: one change saves the line's three figures.
  main.addEventListener('change', async (e) => {
    const tr = e.target.closest('tr[data-line]');
    if (!tr || !e.target.name) return;
    const val = (n) => tr.querySelector(`[name=${n}]`).value;
    const commission = Number(val('commission_percent'));
    const markup = Number(val('markup_value'));
    if (!Number.isFinite(commission) || commission < 0 || !Number.isFinite(markup) || markup < 0 || val('commission_percent') === '' || val('markup_value') === '') {
      fail(localError('offer.badNumber', 'commission_percent'));
      return;
    }
    tr.querySelectorAll('input,select').forEach((x) => { x.disabled = true; });
    try {
      apply(await api.updateOfferLine(st.o.id, tr.dataset.line, { commission_percent: commission, markup_mode: val('markup_mode'), markup_value: markup }));
    } catch (err) {
      tr.querySelectorAll('input,select').forEach((x) => { x.disabled = false; });
      fail(err);
    }
  });

  main.addEventListener('click', async (e) => {
    const line = e.target.closest('[data-remove-line]');
    const hotel = e.target.closest('[data-remove-hotel]');
    try {
      if (line) apply(await busy(line, () => api.deleteOfferLine(st.o.id, line.dataset.removeLine)));
      else if (hotel) apply(await busy(hotel, () => api.deleteOfferHotel(st.o.id, hotel.dataset.removeHotel)));
    } catch (err) { fail(err); }
  });

  main.querySelector('[data-delete]')?.addEventListener('click', () => confirmDelete(ctx, st));

  const doc = main.querySelector('[data-doc]');
  if (doc) {
    const lang = doc.querySelector('[name=lang]');
    const update = () => {
      doc.querySelector('[data-pdf-open]').href = offerPDFURL(st.o.id, { lang: lang.value });
      doc.querySelector('[data-pdf-download]').href = offerPDFURL(st.o.id, { lang: lang.value, download: true });
    };
    lang.addEventListener('change', update);
    update();
    doc.querySelector('[data-email]')?.addEventListener('click', () => openEmail(ctx, st, lang.value));
  }
}

function confirmDelete(ctx, st) {
  const dlg = openDialog(t('offer.delete'), `<div class="r-stack"><p>${esc(t('offer.deleteConfirm', { title: st.o.title || t('offer.untitled') }))}</p>
    <div data-err></div>
    <div class="r-form-actions"><button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
    <button type="button" class="r-btn r-btn--danger" data-go>${icon('trash-2')}<span>${esc(t('offer.delete'))}</span></button></div></div>`);
  dlg.querySelector('[data-go]').addEventListener('click', async (e) => {
    try {
      await busy(e.currentTarget, () => api.deleteOffer(st.o.id));
      const cur = currentOffer();
      if (cur && cur.id === st.o.id) setCurrentOffer(null);
      dlg.close();
      if (ctx.alive()) ctx.navigate('/offers');
    } catch (err) { dlg.querySelector('[data-err]').innerHTML = errorHTML(err); }
  });
}

/** E-mail the PDF to the customer: queued server-side, recorded below. */
function openEmail(ctx, st, lang) {
  const dlg = openDialog(t('offer.email'), `<form class="r-form" data-form novalidate>
    <div data-err role="alert"></div>
    <div class="r-field"><label for="em-to">${esc(t('offer.emailTo'))}</label>
      <input class="r-input" id="em-to" name="email" type="email" autocomplete="off" maxlength="254"></div>
    <div class="r-field"><label for="em-lang">${esc(t('offer.docLanguage'))}</label>
      <select class="r-input" id="em-lang" name="lang">
        <option value=""${lang === '' ? ' selected' : ''}>${esc(languageName(''))}</option>
        <option value="tr"${lang === 'tr' ? ' selected' : ''}>${esc(t('lang.tr'))}</option>
        <option value="en"${lang === 'en' ? ' selected' : ''}>${esc(t('lang.en'))}</option>
      </select></div>
    <div class="r-field"><label for="em-msg">${esc(t('offer.emailMessage'))}</label>
      <textarea class="r-input r-textarea" id="em-msg" name="message" rows="3" maxlength="1000"></textarea>
      <p class="r-hint">${esc(t('offer.emailHint'))}</p></div>
    <div class="r-form-actions"><button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
    <button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('offer.emailSend'))}</span></button></div>
  </form>`);
  const form = dlg.querySelector('[data-form]');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const f = form.elements;
    const email = f.email.value.trim();
    const err = dlg.querySelector('[data-err]');
    if (!email) { err.innerHTML = errorHTML(localError('voucher.shareEmailRequired', 'email')); return; }
    try {
      await busy(form.querySelector('[type=submit]'), () => api.sendOffer(st.o.id, { email, lang: f.lang.value, message: f.message.value }));
      dlg.close();
      if (!ctx.alive()) return;
      const m = ctx.main.querySelector('[data-msg]');
      if (m) m.innerHTML = `<p class="r-alert r-alert--success">${icon('check')}<span>${esc(t('offer.emailQueued', { email }))}</span></p>`;
      // The e-mail history now has a row for it.
      setTimeout(() => { if (ctx.alive()) loadNotifications(ctx, st); }, 4000);
    } catch (e2) { err.innerHTML = errorHTML(e2); }
  });
}

async function loadNotifications(ctx, st) {
  const body = ctx.main.querySelector('[data-notifs-body]');
  if (!body) return;
  let list;
  try {
    list = (await api.offerNotifications(st.o.id)).notifications || [];
  } catch (e) {
    if (ctx.alive() && body.isConnected) body.innerHTML = errorHTML(e);
    return;
  }
  if (!ctx.alive() || !body.isConnected) return;
  body.innerHTML = list.length
    ? `<ul class="r-notifs">${list.map(notificationHTML).join('')}</ul>`
    : `<p class="r-muted">${esc(t('offer.noMails'))}</p>`;
}
