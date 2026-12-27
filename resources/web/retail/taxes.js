/* The supplier's taxes and fees on a rate, a quote and a booking (the
   `taxes` object of contract §4.13). Pure fragments: each takes the object
   the server sent and returns an HTML string with every value escaped.
   Absent `taxes` renders nothing, so a supplier that states no lines (and
   every booking made before them) reads exactly as before.

   Amounts are to the cent: fmtMoney2, never fmtMoney -- the retail price
   formatter rounds up to whole units, which would turn USD 5.45 into USD 6.
   Taxes are the supplier's figures, never marked up; the room price is the
   residual (total - included taxes) the server computed. */

import { t, currentLang } from './i18n.js';
import { esc, fmtMoney2 } from './core.js';

const present = (v) => v !== null && v !== undefined && v !== '' && !isNaN(Number(v));

/** A line's name in the viewer's language: the mapped label, else the
    supplier's own wording, else its raw name. */
export function taxLabel(line) {
  const label = line && line.label;
  return (label && (label[currentLang()] || label.en)) || line?.description || line?.name || '';
}

/** "AED 20.00 (≈ USD 5.45)" when the supplier stated a local figure in
    another currency, else "USD 5.45". */
function dueAmountText(line) {
  const own = fmtMoney2(line.amount, line.currency);
  if (!present(line.local_amount) || !line.local_currency || line.local_currency === line.currency) return own;
  return `${fmtMoney2(line.local_amount, line.local_currency)} (${t('tax.approx', { amount: own })})`;
}

/** The same figure as markup for a narrow summary card: each amount kept
    whole (nowrap), the approximate request-currency figure on its own line
    under the local one. */
function dueAmountHTML(line) {
  const own = fmtMoney2(line.amount, line.currency);
  if (!present(line.local_amount) || !line.local_currency || line.local_currency === line.currency) {
    return `<span class="r-tax-amt">${esc(own)}</span>`;
  }
  return `<span class="r-tax-amt">${esc(fmtMoney2(line.local_amount, line.local_currency))}</span>
    <span class="r-tax-amt r-tax-approx">(${esc(t('tax.approx', { amount: own }))})</span>`;
}

/** Whether a taxes object has anything to show. */
function hasLines(taxes) {
  return !!taxes && ((taxes.included || []).length > 0 || (taxes.at_property || []).length > 0);
}

/** Room price and "Taxes and fees", with the included lines listed beneath
    "Included in the price" -- unless the answer says they are one combined
    figure (included_combined: Expedia's tax recovery charges), then only the
    single line. Goes above the total. '' without included lines. */
export function taxIncludedHTML(taxes) {
  if (!hasLines(taxes)) return '';
  const lines = taxes.included || [];
  if (!lines.length) return '';
  const cur = taxes.currency;
  return `<div class="r-tax">
    <dl class="r-dl">
      ${present(taxes.room_price) ? `<div><dt>${esc(t('tax.roomPrice'))}</dt><dd class="r-num r-tax-val"><span class="r-tax-amt">${esc(fmtMoney2(taxes.room_price, cur))}</span></dd></div>` : ''}
      <div><dt>${esc(t('tax.taxesAndFees'))}</dt><dd class="r-num r-tax-val"><span class="r-tax-amt">${esc(fmtMoney2(taxes.included_total, cur))}</span></dd></div>
    </dl>
    ${taxes.included_combined ? '' : `<div class="r-tax-sub">
      <p class="r-tax-head">${esc(t('tax.includedHeading'))}</p>
      ${taxLinesHTML(lines)}
    </div>`}
  </div>`;
}

/** The included lines, each "label  USD 26.03". */
function taxLinesHTML(lines) {
  return `<ul class="r-tax-list">${lines.map((l) => `<li><span class="r-break">${esc(taxLabel(l))}</span>
    <span class="r-num r-tax-amt">${esc(fmtMoney2(l.amount, l.currency))}</span></li>`).join('')}</ul>`;
}

/** The charges payable at the hotel, each "label (pay at the hotel)
    AED 20.00 (≈ USD 5.45)", and the total including them. Goes below the total.
    '' when there are none. */
export function taxAtPropertyHTML(taxes) {
  if (!hasLines(taxes)) return '';
  const lines = taxes.at_property || [];
  if (!lines.length) return '';
  const grand = Number(taxes.at_property_total) > 0 && present(taxes.grand_total);
  return `<dl class="r-dl r-tax-due-list">
    ${lines.map((l) => `<div><dt class="r-break">${esc(taxLabel(l))} <span class="r-tax-due">${esc(t('tax.payAtHotelTag'))}</span></dt>
      <dd class="r-num r-tax-val">${dueAmountHTML(l)}</dd></div>`).join('')}
    ${grand ? `<div><dt>${esc(t('tax.grandTotal'))}</dt><dd class="r-num r-tax-val"><span class="r-tax-amt">${esc(fmtMoney2(taxes.grand_total, taxes.currency))}</span></dd></div>` : ''}
  </dl>`;
}

/** The legal text a supplier requires beside its taxes ('' for none, or for
    a notice code this build has no text for). */
export function taxNoticeHTML(taxes) {
  if (!hasLines(taxes) || !taxes.notice) return '';
  const key = `tax.notice.${taxes.notice}`;
  const text = t(key);
  if (!text || text === key) return '';
  return `<p class="r-hint r-tax-notice">${esc(text)}</p>`;
}

/** The whole breakdown in one block: room price, taxes and fees with the
    included lines, then the charges at the hotel and the notice. */
export function taxBreakdownHTML(taxes) {
  if (!hasLines(taxes)) return '';
  return `${taxIncludedHTML(taxes)}${taxAtPropertyHTML(taxes)}${taxNoticeHTML(taxes)}`;
}

/** The compact per-rate form of the hotel page: "Taxes and fees included"
    (no amount -- the included figures are itemised at checkout) and one line
    per charge payable at the hotel, with its amount. */
export function rateTaxesHTML(taxes) {
  if (!hasLines(taxes)) return '';
  const included = taxes.included || [];
  const due = taxes.at_property || [];
  const inc = included.length ? `<span class="r-tax-rate">${esc(t('tax.rateIncluded'))}</span>` : '';
  const dueLines = due.map((l) => `<span class="r-tax-due">${esc(t('tax.rateDue', { label: taxLabel(l), amount: dueAmountText(l) }))}</span>`).join('');
  return `${inc}${dueLines}`;
}
