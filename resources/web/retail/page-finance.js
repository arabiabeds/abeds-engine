/* Finance (/finance?agency=<id>&page=<n>): an agency's credit position and
   its ledger -- the caller's own by default, any agency of its subtree for a
   role that manages sub-agencies. A parent records the payments its
   sub-agency made to it here; an agency never records its own (the server
   refuses with 403, so the button is not offered).

   /finance?view=reports (Phase F4) is the same route's second view: a
   period's bookings and money per agency of the subtree, every agency's
   balance with its parent, and the same bookings as a CSV or Excel file
   (page-reports.js). */

import { t, currentLang } from './i18n.js';
import {
  api, esc, icon, fmtDateTime, fmtDay, fmtMoney, fmtSignedMoney, fmtNumber, agencyOptions, ledgerKindLabel,
  openDialog, showFormError, clearFormError, localError, busy, toast, ledgerExportURL,
} from './core.js';
import { subtree } from './agency-cache.js';
import { render as renderReports, financeTabsHTML } from './page-reports.js';

const PAGE = 50;

export async function render(ctx) {
  const q = new URLSearchParams(location.search);
  if (q.get('view') === 'reports') return renderReports(ctx);
  const page = Math.max(1, parseInt(q.get('page'), 10) || 1);
  const agencies = await subtree(ctx);
  if (!ctx.alive()) return t('nav.finance');
  const wanted = q.get('agency');
  const agency = agencies.find((a) => String(a.id) === wanted)
    || { id: ctx.me.agency.id, name: ctx.me.agency.name, depth: 0 };
  const own = agency.id === ctx.me.agency.id;

  const [credit, ledger, commissions] = await Promise.all([
    api.credit(agency.id),
    api.ledger(agency.id, { limit: PAGE, offset: (page - 1) * PAGE }),
    // The commissions owed back on card bookings (the caller's subtree);
    // a failure leaves the section out rather than the screen.
    own ? api.commissions(20, 0).catch(() => null) : Promise.resolve(null),
  ]);
  if (!ctx.alive()) return t('nav.finance');
  const entries = ledger.entries || [];
  const total = ledger.total || 0;
  const canPay = !own && ctx.can('manage_subagencies');
  // The server asks for both permissions; the button is offered on the same terms.
  const canExport = ctx.can('export') && ctx.can('view_finance');

  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <header class="r-page-head"><div>
      <h1>${esc(t('finance.title'))}</h1>
      <p class="r-muted">${esc(t('finance.intro'))}</p>
    </div>
    ${canPay ? `<button type="button" class="r-btn r-btn--accent" data-pay>${icon('banknote')}<span>${esc(t('finance.recordPayment'))}</span></button>` : ''}
    </header>
    ${financeTabsHTML('ledger')}
    ${agencies.length > 1 ? `<div class="r-toolbar"><div class="r-field r-field--inline"><label for="fin-agency">${esc(t('finance.agency'))}</label>
      <select class="r-input" id="fin-agency">${agencyOptions(agencies, agency.id)}</select></div></div>` : ''}
    ${creditHTML(credit, agency, own)}
    ${commissionsHTML(commissions)}
    <section class="r-stack" aria-labelledby="ledger-title">
      <div class="r-section-head">
        <h2 class="r-section-title" id="ledger-title">${esc(t('finance.ledger'))}</h2>
        ${canExport ? `<div class="r-export" role="group" aria-label="${esc(t('finance.exportLedger'))}">
          <a class="r-btn r-btn--outline r-btn--sm" data-export="csv" href="${esc(ledgerExportURL(agency.id, 'csv', currentLang()))}" download>${icon('download', 'r-i--sm')}<span>${esc(t('reports.exportCsvShort'))}</span></a>
          <a class="r-btn r-btn--outline r-btn--sm" data-export="xlsx" href="${esc(ledgerExportURL(agency.id, 'xlsx', currentLang()))}" download>${icon('download', 'r-i--sm')}<span>${esc(t('reports.exportXlsxShort'))}</span></a>
        </div>` : ''}
      </div>
      ${entries.length ? `<div class="r-card r-card--flush"><table class="r-table">
        <thead><tr>
          <th scope="col">${esc(t('finance.date'))}</th><th scope="col">${esc(t('finance.kind'))}</th>
          <th scope="col" class="r-right">${esc(t('finance.amount'))}</th><th scope="col">${esc(t('finance.note'))}</th>
          <th scope="col">${esc(t('finance.booking'))}</th><th scope="col">${esc(t('finance.by'))}</th>
        </tr></thead>
        <tbody>${entries.map(rowHTML).join('')}</tbody></table></div>
        ${pagerHTML(page, total, entries.length)}`
      : `<div class="r-card r-empty">${icon('receipt', 'r-i--xl')}<p>${esc(t('finance.empty'))}</p></div>`}
      <p class="r-hint">${esc(t('finance.signHint'))}</p>
    </section>
  </section>`;

  const main = ctx.main;
  const url = (agencyId, p) => {
    const s = new URLSearchParams();
    if (agencyId && String(agencyId) !== String(ctx.me.agency.id)) s.set('agency', String(agencyId));
    if (p > 1) s.set('page', String(p));
    return s.toString() ? `/finance?${s}` : '/finance';
  };
  main.querySelector('#fin-agency')?.addEventListener('change', (e) => ctx.navigate(url(e.target.value, 1), { replace: true }));
  main.querySelector('[data-pager]')?.addEventListener('click', (e) => {
    const b = e.target.closest('[data-page]');
    if (b) { ctx.navigate(url(agency.id, Number(b.dataset.page))); window.scrollTo(0, 0); }
  });
  main.querySelector('[data-pay]')?.addEventListener('click', () => openPayment(ctx, agency, credit));
  return t('nav.finance');
}

/** Card commissions owed back to the agency (invoice_refund bookings); nothing when there are none. */
function commissionsHTML(c) {
  const rows = (c && c.commissions) || [];
  if (!rows.length) return '';
  const payable = Object.entries(c.payable || {}).map(([cur, v]) => fmtMoney(v, cur)).join(' · ');
  return `<section class="r-stack" aria-labelledby="commission-title" data-commissions>
    <div class="r-section-head"><h2 class="r-section-title" id="commission-title">${esc(t('finance.commissions'))}</h2>
      <span class="r-badge-soft r-num">${esc(t('finance.commissionsPayable'))}: ${esc(payable || '—')}</span></div>
    <p class="r-hint">${esc(t('finance.commissionsIntro'))}</p>
    <div class="r-card r-card--flush"><table class="r-table">
      <thead><tr>
        <th scope="col">${esc(t('finance.date'))}</th><th scope="col">${esc(t('finance.booking'))}</th>
        <th scope="col">${esc(t('finance.commissionHotel'))}</th><th scope="col">${esc(t('finance.commissionCheckin'))}</th>
        <th scope="col" class="r-right">${esc(t('finance.commissionAmount'))}</th><th scope="col" class="r-right">${esc(t('finance.commissionPayable'))}</th>
      </tr></thead>
      <tbody>${rows.map((r) => `<tr>
        <td data-label="${esc(t('finance.date'))}" class="r-num">${esc(fmtDateTime(r.created_at))}</td>
        <td data-label="${esc(t('finance.booking'))}"><a class="r-link" href="/bookings/${esc(r.booking_id)}" data-link>#${esc(r.booking_id)}</a></td>
        <td data-label="${esc(t('finance.commissionHotel'))}" class="r-break">${esc(r.hotel_name)}</td>
        <td data-label="${esc(t('finance.commissionCheckin'))}" class="r-num">${esc(fmtDay(r.checkin))}</td>
        <td data-label="${esc(t('finance.commissionAmount'))}" class="r-num r-right">${esc(fmtMoney(r.amount, r.currency))}</td>
        <td data-label="${esc(t('finance.commissionPayable'))}" class="r-num r-right"><strong>${esc(fmtMoney(r.payable, r.currency))}</strong></td>
      </tr>`).join('')}</tbody></table></div>
  </section>`;
}

function creditHTML(c, agency, own) {
  if (c.unlimited) return unlimitedCreditHTML(c, agency, own);
  const limit = Number(c.credit_limit) || 0;
  const used = Math.max(0, Number(c.outstanding) || 0);
  const pct = limit > 0 ? Math.min(100, Math.round((used / limit) * 100)) : (used > 0 ? 100 : 0);
  const low = Number(c.available) <= 0 || pct >= 90;
  return `<section class="r-card r-credit" aria-labelledby="credit-title">
    <div class="r-card-head">
      <h2 class="r-card-title" id="credit-title">${icon('wallet')}<span>${esc(own ? t('finance.ownCredit') : t('finance.creditOf', { name: agency.name }))}</span></h2>
      <span class="r-badge-soft r-num">${esc(c.credit_currency)}</span>
    </div>
    <dl class="r-kpis">
      <div><dt>${esc(t('finance.available'))}</dt><dd class="r-num r-kpi-main${low ? ' is-low' : ''}">${esc(fmtMoney(c.available, c.credit_currency))}</dd></div>
      <div><dt>${esc(t('finance.outstanding'))}</dt><dd class="r-num">${esc(fmtMoney(c.outstanding, c.credit_currency))}</dd></div>
      <div><dt>${esc(t('finance.limit'))}</dt><dd class="r-num">${esc(fmtMoney(c.credit_limit, c.credit_currency))}</dd></div>
    </dl>
    <div class="r-meter${low ? ' is-low' : ''}" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}"
      aria-label="${esc(t('finance.usedPct', { pct }))}"><span style="width:${pct}%"></span></div>
    <p class="r-hint r-num">${esc(t('finance.usedPct', { pct }))}</p>
  </section>`;
}

/** A root whose credit is an unlimited linked client's (unlimited: true, figures
    0): no limit, no meter; the open balance is still what it owes. */
function unlimitedCreditHTML(c, agency, own) {
  return `<section class="r-card r-credit" aria-labelledby="credit-title">
    <div class="r-card-head">
      <h2 class="r-card-title" id="credit-title">${icon('wallet')}<span>${esc(own ? t('finance.ownCredit') : t('finance.creditOf', { name: agency.name }))}</span></h2>
      <span class="r-badge-soft r-num">${esc(c.credit_currency)}</span>
    </div>
    <dl class="r-kpis">
      <div><dt>${esc(t('finance.available'))}</dt><dd class="r-kpi-main">${esc(t('credit.unlimited'))}</dd></div>
      <div><dt>${esc(t('finance.outstanding'))}</dt><dd class="r-num">${esc(fmtMoney(c.outstanding, c.credit_currency))}</dd></div>
      <div><dt>${esc(t('finance.limit'))}</dt><dd>${esc(t('credit.unlimited'))}</dd></div>
    </dl>
  </section>`;
}

function rowHTML(e) {
  const n = Number(e.amount);
  return `<tr>
    <td data-label="${esc(t('finance.date'))}" class="r-num">${esc(fmtDateTime(e.created_at))}</td>
    <td data-label="${esc(t('finance.kind'))}"><span class="r-badge-soft">${esc(ledgerKindLabel(e.kind))}</span></td>
    <td data-label="${esc(t('finance.amount'))}" class="r-num r-right"><strong class="${n > 0 ? 'r-amt-owe' : n < 0 ? 'r-amt-credit' : ''}">${
      esc(fmtSignedMoney(e.amount, e.currency))}</strong></td>
    <td data-label="${esc(t('finance.note'))}" class="r-break">${esc(e.note || '—')}</td>
    <td data-label="${esc(t('finance.booking'))}">${e.booking_id
      ? `<a class="r-link" href="/bookings/${esc(e.booking_id)}" data-link>#${esc(e.booking_id)}</a>` : '—'}</td>
    <td data-label="${esc(t('finance.by'))}" class="r-break">${esc(e.created_by || '—')}</td>
  </tr>`;
}

function pagerHTML(page, total, shown) {
  const first = (page - 1) * PAGE + 1;
  const pages = Math.max(1, Math.ceil(total / PAGE));
  return `<nav class="r-pager" data-pager aria-label="${esc(t('pager.label'))}">
    <span class="r-muted r-num">${esc(t('pager.range', { first: fmtNumber(first), last: fmtNumber(first + shown - 1), total: fmtNumber(total) }))}</span>
    <span class="r-pager-btns">
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-page="${page - 1}"${page <= 1 ? ' disabled' : ''}>${icon('chevron-left')}<span>${esc(t('pager.prev'))}</span></button>
      <button type="button" class="r-btn r-btn--outline r-btn--sm" data-page="${page + 1}"${page >= pages ? ' disabled' : ''}><span>${esc(t('pager.next'))}</span>${icon('chevron-right')}</button>
    </span></nav>`;
}

function openPayment(ctx, agency, credit) {
  const dlg = openDialog(t('finance.paymentTitle', { name: agency.name }), `<form class="r-form" novalidate>
    <div data-error></div>
    <p class="r-hint">${esc(t('finance.paymentIntro'))}</p>
    <div class="r-field"><label for="p-amount">${esc(t('finance.paymentAmount', { currency: credit.credit_currency }))}</label>
      <input class="r-input r-input--short" id="p-amount" name="amount" type="number" min="0.01" step="0.01" inputmode="decimal" required></div>
    <div class="r-field"><label for="p-note">${esc(t('finance.note'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
      <input class="r-input" id="p-note" name="note" maxlength="500" placeholder="${esc(t('finance.notePlaceholder'))}"></div>
    <div class="r-form-actions">
      <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
      <button type="submit" class="r-btn r-btn--accent">${icon('check')}<span>${esc(t('finance.recordPayment'))}</span></button>
    </div></form>`);
  const form = dlg.querySelector('form');
  form.amount.focus();
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const amount = Number(form.amount.value);
    if (!(amount > 0)) return showFormError(form, localError('finance.amountInvalid', 'amount'));
    try {
      await busy(form.querySelector('[type=submit]'), () => api.recordPayment(agency.id, amount, form.note.value.trim()));
      dlg.close();
      toast(t('finance.paymentRecorded', { amount: fmtMoney(amount, credit.credit_currency) }));
      if (ctx.alive()) await render(ctx);
    } catch (err) { showFormError(form, err); }
  });
}
