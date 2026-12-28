/* Markup fragments more than one retail screen renders. Pure: each takes
   plain values and returns an HTML string with every value escaped. */

import { t } from './i18n.js';
import { esc, icon, fmtDateTime, fmtMoney, notificationKindLabel, notificationStatusPill } from './core.js';
import { boardLabel, roomGuestsText, partySummaryText, refundPillHTML, cancelLineText, scheduleSteps, cancelScheduleHTML } from './search-ui.js';

/** The cancellation terms of a quote or booking: a pill and a line, then the
    cancellation schedule when the answer carries one (`schedule`: its
    cancel_schedule, every step listed; `currency`, `net`, `netOn`, `nowKey`
    as cancelScheduleHTML). */
export function cancelTermsHTML(refundability, deadline, deadlineKnown, schedule = null, opts = {}) {
  const steps = scheduleSteps(schedule, refundability);
  const line = cancelLineText(refundability, deadline, deadlineKnown, 'checkout.termsByHotel', undefined, steps.length > 0);
  return `${refundPillHTML(refundability)}${line ? `<span class="r-terms-line r-num">${esc(line)}</span>` : ''}${
    steps.length ? `<div class="r-terms-line">${cancelScheduleHTML(steps, { ...opts, deadline })}</div>` : ''}`;
}

/** The supplier's terms documents of a quote (terms_links: {type, label, url})
    as links opening in a new tab, '' when there are none. The label is the
    supplier's own wording, shown as given in every UI language; only an
    https URL becomes a link. */
function termsLinksListHTML(links) {
  const ls = (links || []).filter((l) => l && String(l.label || '').trim() && /^https:\/\//i.test(String(l.url || '')));
  if (!ls.length) return '';
  return `<ul class="r-terms-links" data-terms-links>${ls.map((l) => `<li><a class="r-link" href="${esc(l.url)}" target="_blank" rel="noopener noreferrer">${
    esc(l.label)}${icon('external-link', 'r-i--sm')}</a></li>`).join('')}</ul>`;
}

/** The hotel's messages (remarks) of a quote or booking as a card, "" when
    there are none. The supplier requires them to be shown to the agency
    before and after booking; each keeps its line breaks. termsLinks (the
    checkout's quote) are listed in the same card under their own heading,
    or, with no remarks, in a small card of their own at the same place. */
export function remarksHTML(remarks, termsLinks) {
  const rs = (remarks || []).map((r) => String(r).trim()).filter(Boolean);
  const links = termsLinksListHTML(termsLinks);
  if (!rs.length && !links) return '';
  if (!rs.length) {
    return `<section class="r-card r-stack" aria-labelledby="terms-links-title" data-terms-card>
    <h2 class="r-card-title" id="terms-links-title">${icon('file-text')}<span>${esc(t('termsLinks.title'))}</span></h2>
    ${links}
  </section>`;
  }
  return `<section class="r-card r-stack" aria-labelledby="remarks-title" data-remarks>
    <h2 class="r-card-title" id="remarks-title">${icon('info')}<span>${esc(t('remarks.title'))}</span></h2>
    <p class="r-hint">${esc(t('remarks.hint'))}</p>
    <ul class="r-remarks">${rs.map((r) => `<li>${esc(r)}</li>`).join('')}</ul>${links ? `
    <h3 class="r-label" id="terms-links-title">${esc(t('termsLinks.title'))}</h3>
    ${links}` : ''}
  </section>`;
}

/** The rooms of a multi-room quote or booking (rooms[]: room_index,
    room_name, board_type, adults, children_ages, sale_total) as <dl> rows,
    stacked: "Room 2 · 1 adult, 1 child (8)" over "Family · Half board · USD 106". */
export function roomsRowsHTML(rooms, currency) {
  return (rooms || []).map((r) => {
    const facts = [r.room_name || t('search.roomUnnamed'), boardLabel(r.board_type || 'RO')];
    if (Number(r.sale_total) > 0) facts.push(fmtMoney(r.sale_total, currency));
    return `<div class="r-dl-room"><dt>${esc(t('party.roomN', { n: Number(r.room_index) + 1 }))} · ${esc(roomGuestsText(r))}</dt>
      <dd class="r-break">${esc(facts.join(' · '))}</dd></div>`;
  }).join('');
}

/** True when any of a quote or booking's rooms[] carries a child. */
export function hasChildren(rooms) {
  return (rooms || []).some((r) => (r.children_ages || []).length > 0);
}

/** "1 room · 1 adult · 1 child (8)" of a quote or booking's rooms[]: every
    child's age is restated, for a single room as for several (the checkout
    and the booking must repeat the ages the search was made with). */
export function roomsPartyText(rooms) {
  return partySummaryText((rooms || []).map((r) => ({ adults: r.adults, ages: r.children_ages || [] })));
}

/* ---------------------------------------------------------------------------
   Check-in and policies (Expedia certification AP3): the supplier property's
   own stay terms -- hotel_policies {checkin, checkout, fees, policies} -- as
   labelled blocks. Every string is the supplier's plain text, escaped; a
   block with nothing in it is not drawn, and a hotel with nothing at all
   draws no section ('' back). A long list shows its first `limit` items and
   the rest behind a native <details> ("Show N more"), so the full text is
   reachable on the page without any wiring.
   --------------------------------------------------------------------------- */

const FEE_ORDER = ['mandatory', 'optional'];
const POLICY_ORDER = ['know_before_you_go'];

const cleanList = (l) => (Array.isArray(l) ? l : []).map((x) => String(x == null ? '' : x).trim()).filter(Boolean);
const humanKey = (k) => { const s = String(k).replace(/[_-]+/g, ' ').trim(); return s.charAt(0).toUpperCase() + s.slice(1); };

/** The label of a fees/policies key: the known ones translated, others humanised. */
function keyLabel(group, key) {
  const k = `policies.${group}.${key}`;
  const v = t(k);
  return v && v !== k ? v : humanKey(key);
}

/** A supplier key map's entries in order: the known keys first, then the rest as sent. */
function orderedEntries(obj, order) {
  const o = obj && typeof obj === 'object' && !Array.isArray(obj) ? obj : {};
  const keys = [...order.filter((k) => k in o), ...Object.keys(o).filter((k) => !order.includes(k))];
  return keys.map((k) => [k, cleanList(o[k])]).filter(([, l]) => l.length);
}

function policyListHTML(items, limit) {
  const li = (x) => `<li>${esc(x)}</li>`;
  const head = items.slice(0, limit);
  const rest = items.slice(limit);
  return `<ul class="r-pol-list">${head.map(li).join('')}</ul>${rest.length ? `<details class="r-pol-more">
      <summary class="r-link">${esc(t('policies.more', { n: rest.length }))}</summary>
      <ul class="r-pol-list">${rest.map(li).join('')}</ul></details>` : ''}`;
}

/** The blocks of hotel_policies as [key, html] in display order ([] when nothing). */
function policyBlocks(hp, limit) {
  const ci = (hp && hp.checkin) || {};
  const co = (hp && hp.checkout) || {};
  const facts = [
    ['checkin-from', t('policies.checkinFrom'), String(ci.begin_time || '').trim()],
    ['checkin-until', t('policies.checkinUntil'), String(ci.end_time || '').trim()],
    ['checkout-until', t('policies.checkoutUntil'), String(co.time || '').trim()],
    ['min-age', t('policies.minAge'), Number(ci.min_age) > 0 ? t('policies.minAgeValue', { n: Number(ci.min_age) }) : ''],
  ].filter(([, , v]) => v);
  const out = [];
  if (facts.length) {
    out.push(['times', `<dl class="r-pol-facts">${facts.map(([k, l, v]) => `<div data-pol-fact="${k}"><dt>${esc(l)}</dt><dd class="r-num">${esc(v)}</dd></div>`).join('')}</dl>`]);
  }
  const list = (key, label, items) => {
    if (items.length) out.push([key, `<section class="r-pol-block" data-pol="${esc(key)}"><h3 class="r-label">${esc(label)}</h3>${policyListHTML(items, limit)}</section>`]);
  };
  list('checkin-instructions', t('policies.checkinInstructions'), cleanList(ci.instructions));
  list('special-instructions', t('policies.specialInstructions'), cleanList(ci.special_instructions));
  list('checkout-instructions', t('policies.checkoutInstructions'), cleanList(co.instructions));
  orderedEntries(hp && hp.fees, FEE_ORDER).forEach(([k, l]) => list(`fees-${k}`, keyLabel('fees', k), l));
  orderedEntries(hp && hp.policies, POLICY_ORDER).forEach(([k, l]) => list(`policies-${k}`, keyLabel('policies', k), l));
  return out;
}

/** Whether hotel_policies carries anything to show. */
export function hasHotelPolicies(hp) {
  return policyBlocks(hp, 1).length > 0;
}

/**
 * The "Check-in and policies" card of hotel_policies, '' when it carries
 * nothing. `limit`: items shown per list before "Show N more" (the hotel page
 * shows more, the checkout is compact). `id` names the heading.
 */
export function hotelPoliciesHTML(hp, { limit = 4, id = 'policies-title' } = {}) {
  const blocks = policyBlocks(hp, limit);
  if (!blocks.length) return '';
  return `<section class="r-card r-stack r-policies" aria-labelledby="${esc(id)}" data-hotel-policies>
    <h2 class="r-card-title" id="${esc(id)}">${icon('file-text')}<span>${esc(t('policies.title'))}</span></h2>
    <p class="r-hint">${esc(t('policies.hint'))}</p>
    ${blocks.map(([, h]) => h).join('\n    ')}
  </section>`;
}

/** One recorded e-mail (a booking's or a quotation's): what it was, when, to
    whom, and why it did not go out when it did not. */
export function notificationHTML(n) {
  const to = String(n.recipients || '').split(',').map((x) => x.trim()).filter(Boolean);
  let why = '';
  if (n.status === 'failed') {
    why = `<p class="r-notif-why r-notif-why--danger">${icon('alert-triangle', 'r-i--sm')}<span>${esc(t('notifs.failed'))}${
      n.error ? ` <span class="r-break">${esc(n.error)}</span>` : ''}</span></p>`;
  } else if (n.status === 'skipped') {
    why = `<p class="r-notif-why">${icon('info', 'r-i--sm')}<span>${esc(t('notifs.skipped'))}</span></p>`;
  }
  return `<li class="r-notif">
    <div class="r-notif-head">
      <strong class="r-break">${esc(notificationKindLabel(n.kind))}</strong>
      ${notificationStatusPill(n.status)}
    </div>
    <p class="r-notif-meta r-num">${esc(fmtDateTime(n.created_at))}${n.language ? ` · ${esc(String(n.language).toUpperCase())}` : ''}</p>
    ${to.length ? `<p class="r-notif-to">${icon('mail', 'r-i--sm')}<span class="r-break">${esc(to.join(', '))}</span></p>` : ''}
    ${why}
  </li>`;
}
