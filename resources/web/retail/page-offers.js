/* Quotations (/offers): the offers an agent has built for its customers, most
   recently changed first. A sales agent sees only its own, an agency admin its
   agency's and its sub-agencies' (the server filters). Not the quote of
   quote-store.js, which is the price check before checkout. */

import { t } from './i18n.js';
import { api, esc, icon, fmtDateTime, fmtMoney2, fmtNumber, errorHTML, busy } from './core.js';
import { currentOffer, setCurrentOffer } from './offer-store.js';

const PAGE = 50;

export async function render(ctx) {
  const q = new URLSearchParams(location.search);
  const text = (q.get('q') || '').trim();
  const page = Math.max(1, parseInt(q.get('page'), 10) || 1);
  const data = await api.offers({ q: text, limit: PAGE, offset: (page - 1) * PAGE });
  if (!ctx.alive()) return t('nav.offers');
  const rows = data.offers || [];
  const total = data.total || 0;
  const cur = currentOffer();
  const mine = ctx.me.agency.id;
  const showOwner = rows.some((o) => o.agency_id !== mine || o.user_id !== ctx.me.user.id);

  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <header class="r-page-head"><div>
      <h1>${esc(t('offers.title'))}</h1>
      <p class="r-muted">${esc(t(ctx.can('view_all_bookings') ? 'offers.intro' : 'offers.introOwn'))}</p>
    </div>
    <button type="button" class="r-btn r-btn--primary" data-new>${icon('plus')}<span>${esc(t('offers.new'))}</span></button>
    </header>
    <div data-msg></div>
    <form class="r-card r-filterbar" role="search" data-filter>
      <div class="r-field r-filterbar-q"><label for="o-q">${esc(t('offers.search'))}</label>
        <input class="r-input" id="o-q" name="q" type="search" value="${esc(text)}" placeholder="${esc(t('offers.searchPlaceholder'))}" autocomplete="off"></div>
      <div class="r-filterbar-actions">
        <button type="submit" class="r-btn r-btn--primary">${icon('filter')}<span>${esc(t('bookings.apply'))}</span></button>
        ${text ? `<a class="r-btn r-btn--ghost" href="/offers" data-link>${esc(t('filter.clear'))}</a>` : ''}
      </div>
    </form>
    ${rows.length ? `<div class="r-card r-card--flush r-table-wrap"><table class="r-table r-table--click">
      <thead><tr>
        <th scope="col">${esc(t('offers.colTitle'))}</th><th scope="col">${esc(t('offers.colCustomer'))}</th>
        <th scope="col">${esc(t('offers.colHotels'))}</th><th scope="col">${esc(t('offers.colRooms'))}</th>
        ${showOwner ? `<th scope="col">${esc(t('offers.colOwner'))}</th>` : ''}
        <th scope="col">${esc(t('offers.colStatus'))}</th>
        <th scope="col" class="r-right">${esc(t('offers.colTotal'))}</th><th scope="col">${esc(t('offers.colUpdated'))}</th>
      </tr></thead>
      <tbody>${rows.map((o) => rowHTML(o, cur, showOwner)).join('')}</tbody></table></div>
      ${pagerHTML(text, page, total, rows.length)}`
    : `<div class="r-card r-empty">${icon('file-text', 'r-i--xl')}<h2>${esc(t(text ? 'offers.noneFiltered' : 'offers.none'))}</h2>
        <p>${esc(t('offers.noneHint'))}</p>
        ${text ? `<a class="r-btn r-btn--outline" href="/offers" data-link>${esc(t('filter.clear'))}</a>`
    : `<a class="r-btn r-btn--outline" href="/search" data-link>${icon('search')}<span>${esc(t('nav.search'))}</span></a>`}</div>`}
  </section>`;

  ctx.main.querySelector('[data-filter]').addEventListener('submit', (e) => {
    e.preventDefault();
    const v = e.currentTarget.elements.q.value.trim();
    ctx.navigate(v ? `/offers?q=${encodeURIComponent(v)}` : '/offers', { replace: true });
  });
  ctx.main.querySelector('[data-new]').addEventListener('click', async (e) => {
    try {
      const o = await busy(e.currentTarget, () => api.createOffer({}));
      setCurrentOffer(o);
      if (ctx.alive()) ctx.navigate(`/offers/${o.id}`);
    } catch (err) {
      if (ctx.alive()) ctx.main.querySelector('[data-msg]').innerHTML = errorHTML(err);
    }
  });
  ctx.main.querySelector('tbody')?.addEventListener('click', (e) => {
    if (e.target.closest('a')) return;
    const tr = e.target.closest('tr[data-id]');
    if (tr) ctx.navigate(`/offers/${encodeURIComponent(tr.dataset.id)}`);
  });
  ctx.main.querySelector('[data-pager]')?.addEventListener('click', (e) => {
    const b = e.target.closest('[data-page]');
    if (!b) return;
    const p = new URLSearchParams();
    if (text) p.set('q', text);
    if (Number(b.dataset.page) > 1) p.set('page', b.dataset.page);
    ctx.navigate(`/offers${p.toString() ? `?${p}` : ''}`);
    window.scrollTo(0, 0);
  });
  return t('nav.offers');
}

function rowHTML(o, cur, showOwner) {
  const title = o.title || t('offer.untitled');
  const isCur = cur && cur.id === o.id;
  const status = o.status === 'sent' ? t('offers.status.sent') : t('offers.status.draft');
  return `<tr data-id="${esc(o.id)}">
    <td data-label="${esc(t('offers.colTitle'))}"><span class="r-cell-pills"><a class="r-link r-break" href="/offers/${esc(o.id)}" data-link>${esc(title)}</a>${
      isCur ? ` <span class="r-pill r-pill--info">${esc(t('offers.current'))}</span>` : ''}</span></td>
    <td data-label="${esc(t('offers.colCustomer'))}" class="r-break">${esc(o.customer_name || '—')}</td>
    <td data-label="${esc(t('offers.colHotels'))}" class="r-num">${esc(o.hotels)}</td>
    <td data-label="${esc(t('offers.colRooms'))}" class="r-num">${esc(o.line_count)}</td>
    ${showOwner ? `<td data-label="${esc(t('offers.colOwner'))}"><span class="r-break">${esc(o.user_name)}<br><small class="r-muted">${esc(o.agency_name)}</small></span></td>` : ''}
    <td data-label="${esc(t('offers.colStatus'))}"><span class="r-pill r-pill--${o.status === 'sent' ? 'success' : 'neutral'}">${esc(status)}</span></td>
    <td data-label="${esc(t('offers.colTotal'))}" class="r-right r-num">${o.line_count ? esc(fmtMoney2(o.total.customer, o.currency)) : '—'}</td>
    <td data-label="${esc(t('offers.colUpdated'))}" class="r-num">${esc(fmtDateTime(o.updated_at))}</td>
  </tr>`;
}

function pagerHTML(text, page, total, shown) {
  const pages = Math.max(1, Math.ceil(total / PAGE));
  if (pages <= 1) return '';
  const first = (page - 1) * PAGE + 1;
  return `<nav class="r-pager" data-pager aria-label="${esc(t('pager.label'))}">
    <span class="r-muted r-num">${esc(t('pager.range', { first: fmtNumber(first), last: fmtNumber(first + shown - 1), total: fmtNumber(total) }))}</span>
    <span class="r-pager-btns">
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-page="${page - 1}"${page <= 1 ? ' disabled' : ''}>${icon('chevron-left')}<span>${esc(t('pager.prev'))}</span></button>
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-page="${page + 1}"${page >= pages ? ' disabled' : ''}><span>${esc(t('pager.next'))}</span>${icon('chevron-right')}</button>
    </span></nav>`;
}
