/* ============================================================================
   act-as.js — the operator's "search as" an API client or a retail agency
   ----------------------------------------------------------------------------
   (contract §4.4 "Searching as a client or agency", §4.10 "Search-as subjects")

   One optional picker on the search form, carried in the URL as ?as=agency:34 or
   ?as=client:12 and sent as the portal-only X-Abeds-Act-As header by the two
   search helpers in core.js (api.search / api.searchFromRun). The server runs the
   search under the subject's settings and answers an `act_as` block: per
   offer_id, what the subject would pay. This module renders the picker, the
   banner naming the subject and the per-rate subject price, and decides
   whether Book is on:
     - a client subject: Book stays disabled (the offers are bound to the
       client's tenant, not the operator's);
     - an agency subject: Book is on exactly when the answer carried
       act_as.retail_search_id (the server offers booking on behalf only where
       the deployment can). The property page then opens its on-behalf dialog
       (pages-property.js) instead of the portal's own booking dialog; without
       the id Book is disabled with its own reason.

   The picker exists only when GET /portal/me answers `can_search_as`; no
   role is read here. Everything rendered passes through esc().
   ========================================================================== */

import { $, $$, api, esc, icon, node, debounce, fmtMoney, fmtDate, canSearchAs, closeOnFocusLeave, fieldErrorSlot } from './core.js';

const AS_RE = /^(client|agency):[1-9][0-9]*$/;

/** The `as` a URL may carry: well formed, and only for a session the server reports `can_search_as` for. */
export function asFromQuery(value) {
  const v = String(value || '');
  return AS_RE.test(v) && canSearchAs() ? v : '';
}

/* --- the page's current subject ------------------------------------------- */

let activeAs = '';
let activeInfo = null;

/** A page records its subject (the URL's) and, once the answer arrives, the
    response's `act_as` block; call with ('', null) for a search with none. */
export function setActAs(as, info) {
  activeAs = as || '';
  activeInfo = as && info ? info : null;
}

export const actAsActive = () => Boolean(activeAs);

/** True while an agency subject is selected whose search answer carried the
    retail search id: Book then goes through the on-behalf dialog. The server's
    answer decides; nothing here reads a role. */
export function canBookOnBehalf() {
  return activeAs.startsWith('agency:') && Boolean(activeInfo && activeInfo.kind === 'agency' && activeInfo.retail_search_id);
}

/** What the on-behalf dialog needs: the agency (id, name, path) and the search id; null when it cannot book. */
export function onBehalfInfo() {
  if (!canBookOnBehalf()) return null;
  return { agencyId: Number(activeInfo.id), name: activeInfo.name, path: activeInfo.path || [], searchId: String(activeInfo.retail_search_id), currency: activeInfo.currency || '' };
}

/** True while Book is off because of the subject (any subject that cannot book on behalf). */
export const bookBlocked = () => actAsActive() && !canBookOnBehalf();

/** The line every disabled Book button carries. */
export function bookingBlockedText() {
  if (activeAs.startsWith('agency:')) return 'Booking for an agency is not available on this deployment.';
  return 'Booking is not available yet when searching as a client. Clear the client to book.';
}

/** Attributes for a Book button: disabled with the reason while the subject cannot book. */
export function bookAttrs() {
  return bookBlocked() ? ` disabled title="${esc(bookingBlockedText())}"` : '';
}

/** A caption under a Book button explaining why it is disabled ('' when it is not). */
export function bookNotice() {
  return bookBlocked() ? `<p class="ab-caption ab-muted" data-testid="act-as-book-notice">${esc(bookingBlockedText())}</p>` : '';
}

/* --- per-rate subject price ------------------------------------------------ */

/** "As <name>: USD 1,234.00" beside the supplier price; '' without a subject. */
export function subjectPriceNote(rate) {
  if (!activeInfo || !rate) return '';
  const hit = activeInfo.rates && rate.offer_id ? activeInfo.rates[rate.offer_id] : null;
  if (!hit) {
    return `<span class="ab-caption ab-muted" data-testid="act-as-price">Not priced for ${esc(activeInfo.name)}</span>`;
  }
  return `<span class="ab-caption ab-num ab-asprice" data-testid="act-as-price">${icon('user', 'ab-i--xs')}As ${esc(activeInfo.name)}: <strong>${esc(
    fmtMoney(hit.net_total, activeInfo.currency)
  )}</strong>${hit.cancel_deadline ? ` · free cancellation until ${esc(fmtDate(hit.cancel_deadline))}` : ''}</span>`;
}

/* --- the banner ------------------------------------------------------------- */

function kindLabel(kind) {
  return kind === 'client' ? 'API client' : 'Retail agency';
}

/** The banner naming the subject while one is active: who, its price chain and
    cancel buffer (an agency), why Book is off, and a Clear button. */
export function actAsBannerHTML(info, as) {
  const kind = info ? info.kind : String(as).split(':')[0];
  const name = info ? info.name : String(as);
  const path = info && info.path && info.path.length > 1 ? info.path.map(esc).join(' › ') : '';
  const chain =
    info && info.chain && info.chain.length
      ? `<p class="ab-caption ab-muted" data-testid="act-as-chain">Price chain (root first): ${info.chain
          .map((l) => `${esc(l.name)} ${esc(String(l.percent))} %`)
          .join(' › ')}${info.buffer_hours ? ` · cancel buffer ${esc(String(info.buffer_hours))} h` : ''}</p>`
      : info && info.best_rate_only
      ? '<p class="ab-caption ab-muted">One best rate per room, at the rate\'s own total, as the client\'s key would be answered.</p>'
      : '';
  return `<div class="ab-asbar" data-testid="act-as-banner">
    <div class="ab-asbar-main">
      <span class="ab-chip"><b>${esc(kindLabel(kind))}</b> ${esc(name)}<button type="button" class="ab-chip-x" data-as-clear aria-label="Clear ${esc(kindLabel(kind).toLowerCase())} ${esc(name)}">${icon('x', 'ab-i--sm')}</button></span>
      ${path ? `<span class="ab-caption ab-muted">${path}</span>` : ''}
    </div>
    ${chain}
    <p class="ab-caption ab-muted">${icon('info', 'ab-i--sm')} ${
      info && info.retail_search_id
        ? `Book opens a booking on behalf of ${esc(name)}, paid on the agency's credit.`
        : esc(String(as).startsWith('agency:') ? "Booking on behalf of an agency is done from a hotel's page, where the deployment offers it." : 'Booking is not available yet when searching as a client. Clear the client to book.')
    }</p>
  </div>`;
}

/* --- the picker -------------------------------------------------------------- */

const labels = new Map(); // token -> label, so a reloaded ?as= shows a name once seen
const replaced = new Map(); // token -> { own, agency }: the currency its pick replaced, for the next form

function rowToken(row) {
  return `${row.kind}:${row.id}`;
}

function rowLabel(row) {
  const who = row.path && row.path.length > 1 ? row.path.join(' › ') : row.name;
  return `${kindLabel(row.kind)}: ${who}`;
}

/** Remember the subject the server answered for, so the form can name it. */
export function rememberSubject(info) {
  if (info && info.kind && info.id) labels.set(`${info.kind}:${info.id}`, rowLabel(info));
}

/** The name last seen for an `as` token; the token itself when none was. */
export const subjectLabel = (token) => labels.get(token) || token;

const AS_HINT = "Uses that client's or agency's suppliers, country, account and price. Empty: your own.";

function hintHTML(token) {
  if (!token) return esc(AS_HINT);
  const who = token.startsWith('client:') ? "client's" : "agency's";
  return `${icon('check', 'ab-i--sm')} Selected: suppliers, country, account and price are this ${who}.
    <button type="button" class="ab-textbtn" data-as-remove>Clear</button>`;
}

/** The picker field, or '' when the server did not report `can_search_as` for this session. */
export function actAsFieldHTML(state) {
  if (!canSearchAs()) return '';
  const label = state.as ? subjectLabel(state.as) : '';
  return `<div class="ab-field ab-field--as" data-as-field>
    <label for="f-as">Search as (optional)</label>
    <div class="ab-ac" data-as-ac>
      <div class="ab-inputwrap">
        ${icon('user')}
        <input class="ab-input" id="f-as" type="text" autocomplete="off" spellcheck="false" role="combobox"
          aria-expanded="false" aria-autocomplete="list" aria-controls="as-list"
          placeholder="An API client or retail agency" value="${esc(label)}">
      </div>
      <input type="hidden" name="as" value="${esc(state.as || '')}">
    </div>
    ${fieldErrorSlot('f-as')}
    <p class="ab-hint" data-as-hint>${hintHTML(state.as)}</p>
  </div>`;
}

function itemsHTML(list) {
  return list
    .map(
      (it, i) => `<button type="button" class="ab-ac-item" role="option" tabindex="-1" id="as-opt-${i}" data-index="${i}" aria-selected="false">
        ${icon(it.kind === 'client' ? 'key' : 'building', 'ab-i--md')}
        <span class="ab-ac-item-main">
          <span class="ab-ac-item-label">${esc(it.path && it.path.length > 1 ? it.path.join(' › ') : it.name)}</span>
          <span class="ab-ac-item-sub">${esc(kindLabel(it.kind))}${it.default_currency ? ` · ${esc(it.default_currency)}` : ''}</span>
        </span>
      </button>`
    )
    .join('');
}

/** Wire the picker inside a rendered search form. Returns { value } (the chosen
    token, '' for none) or null when the form has no picker. */
export function mountActAsField(form) {
  const field = $('[data-as-field]', form);
  if (!field) return null;
  const input = $('#f-as', field);
  const hidden = $('input[name="as"]', field);
  const wrap = $('[data-as-ac]', field);
  let pop = null;
  let items = [];
  let active = -1;
  let abort = null;
  const hint = $('[data-as-hint]', field);
  const cur = $('#f-cur', form);

  /** Drop the subject, and give back the currency its pick replaced unless the operator changed it since. */
  function clearSubject() {
    const was = replaced.get(hidden.value);
    if (cur && was && cur.value === was.agency) cur.value = was.own;
    replaced.delete(hidden.value);
    hidden.value = '';
    hint.innerHTML = hintHTML('');
  }

  function close() {
    if (abort) abort.abort();
    if (pop) pop.remove();
    pop = null;
    items = [];
    active = -1;
    input.setAttribute('aria-expanded', 'false');
    input.removeAttribute('aria-activedescendant');
  }

  function render(list, { loading = false, error = '' } = {}) {
    if (!pop) {
      pop = node('<div class="ab-ac-pop" id="as-list" role="listbox" aria-label="Clients and agencies"></div>');
      wrap.appendChild(pop);
      input.setAttribute('aria-expanded', 'true');
    }
    if (loading) pop.innerHTML = '<p class="ab-ac-empty"><span class="ab-inline-loading"><span class="ab-spinner"></span>Loading…</span></p>';
    else if (error) pop.innerHTML = `<p class="ab-ac-empty">${esc(error)}</p>`;
    else if (!list.length) pop.innerHTML = '<p class="ab-ac-empty">No active client or agency matches that.</p>';
    else {
      pop.innerHTML = itemsHTML(list);
      items = list.slice();
    }
  }

  function setActive(i) {
    const buttons = $$('.ab-ac-item', pop);
    if (!buttons.length) return;
    active = (i + buttons.length) % buttons.length;
    buttons.forEach((b, n) => {
      b.classList.toggle('is-active', n === active);
      b.setAttribute('aria-selected', n === active ? 'true' : 'false');
      if (n === active) {
        input.setAttribute('aria-activedescendant', b.id);
        b.scrollIntoView({ block: 'nearest' });
      }
    });
  }

  function choose(row) {
    if (!row) return;
    const token = rowToken(row);
    labels.set(token, rowLabel(row));
    hidden.value = token;
    input.value = rowLabel(row);
    // An agency searches in its own currency unless the operator changes it.
    if (cur && row.default_currency) {
      replaced.set(token, { own: cur.value, agency: row.default_currency });
      if (![...cur.options].some((o) => o.value === row.default_currency)) {
        cur.appendChild(node(`<option value="${esc(row.default_currency)}">${esc(row.default_currency)}</option>`));
      }
      cur.value = row.default_currency;
    }
    hint.innerHTML = hintHTML(token);
    input.dispatchEvent(new CustomEvent('ab:resolved', { bubbles: true }));
    close();
  }

  const lookup = debounce(async (term) => {
    // Focus moved on while the debounce ran: do not open over the next field.
    if (document.activeElement !== input) return;
    if (abort) abort.abort();
    abort = new AbortController();
    render([], { loading: true });
    try {
      const res = await api.actAsSubjects(term.trim(), 20, abort.signal);
      render(Array.isArray(res && res.subjects) ? res.subjects : []);
    } catch (err) {
      if (err && err.name === 'AbortError') return;
      render([], { error: 'The client and agency list is unavailable right now.' });
    }
  }, 200);

  input.addEventListener('input', () => {
    // Typing invalidates a previous pick; emptying the field clears the subject.
    clearSubject();
    lookup(input.value);
  });
  input.addEventListener('click', () => {
    if (!pop) lookup(input.value);
  });
  input.addEventListener('keydown', (e) => {
    if (!pop) {
      if (e.key === 'ArrowDown') lookup(input.value);
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive(active + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive(active - 1);
    } else if (e.key === 'Enter') {
      if (active >= 0 && items[active]) {
        e.preventDefault();
        choose(items[active]);
      }
    } else if (e.key === 'Escape') {
      close();
    }
  });
  wrap.addEventListener('click', (e) => {
    const btn = e.target.closest('.ab-ac-item');
    if (!btn) return;
    choose(items[Number(btn.dataset.index)]);
    input.focus();
  });
  document.addEventListener('click', (e) => {
    if (pop && !wrap.contains(e.target)) close();
  });
  closeOnFocusLeave(wrap, close);
  hint.addEventListener('click', (e) => {
    if (!e.target.closest('[data-as-remove]')) return;
    clearSubject();
    input.value = '';
    input.focus();
  });

  // A reloaded ?as= whose name was not seen yet: name it from the picker list
  // (best effort; the token stays shown when the list cannot be read).
  if (AS_RE.test(hidden.value) && !labels.has(hidden.value)) {
    const token = hidden.value;
    api.actAsSubjects('', 100).then((res) => {
      const row = ((res && res.subjects) || []).find((s) => rowToken(s) === token);
      if (!row) return;
      labels.set(token, rowLabel(row));
      if (hidden.value === token && input.value === token) input.value = rowLabel(row);
    }).catch(() => {});
  }

  return {
    value: () => (AS_RE.test(hidden.value) ? hidden.value : ''),
    /** What was typed but never picked from the list; '' when the field is empty or resolved. */
    unresolved: () => (AS_RE.test(hidden.value) ? '' : input.value.trim()),
  };
}
