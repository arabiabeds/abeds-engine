/* ============================================================================
   pages-webhooks.js — inbound push notifications + the simulator
   ----------------------------------------------------------------------------
   The simulate control is a real, focus-trapped dialog (never prompt/confirm),
   with an itinerary picker built from live bookings, the seven contract event
   types, and only the extra fields the chosen event actually uses. The success
   state reports the `effects` the ingestion path applied, not a generic "sent".
   ========================================================================== */

import {
  $, $$, api, esc, icon, fill, fmtNumber, fmtDateTime, fmtRelative, humanize,
  sectionHead, pageHead, skeletonLines, emptyState, errorState, alertStrip, statusPill, jsonView,
  openOverlay, toast, announce, EVENT_TYPES,
} from './core.js';
import { navigate } from './router.js';

const ENDPOINTS = [
  ['test', 'Test (simulated deliveries)'],
  ['prod', 'Production (simulated deliveries and historical inbound records)'],
];

const NOTIF_STATUSES = ['PROCESSED', 'RECEIVED', 'REJECTED', 'FAILED'];

/** What the ingestion path actually did, per the contract's `effects` values. */
const EFFECT_LABELS = {
  hcn_written: ['key', 'Hotel confirmation number written to the booking'],
  booking_cancelled: ['x', 'Booking cancelled'],
  message_appended: ['message-square', 'Message appended to the itinerary thread'],
  logged_only: ['file-text', 'Logged only — the booking was not changed'],
};

export async function pageWebhooks(ctx) {
  const q = ctx.query;
  const filters = {
    event_type: q.event_type || '',
    itinerary_id: q.itinerary_id || '',
    endpoint: q.endpoint || '',
    status: q.status || '',
  };

  ctx.view.innerHTML = `
    <div class="ab-stack-6">
      ${pageHead('Push notifications', {
        lead: 'Everything Expedia has pushed to this platform, plus anything you replay with the simulator. '
          + 'Simulated payloads run through the same ingestion path as real ones.',
        actions: `<button type="button" class="ab-btn ab-btn--accent" data-simulate>${icon('play')}<span>Simulate push</span></button>`,
      })}

      <form class="ab-card ab-card--pad" id="wh-filters" novalidate>
        <div class="ab-searchgrid">
          <div class="ab-field">
            <label for="wf-event">Event type</label>
            <select class="ab-select" id="wf-event" name="event_type">
              <option value="">Any event</option>
              ${EVENT_TYPES.map(
                (e) => `<option value="${e.value}"${filters.event_type === e.value ? ' selected' : ''}>${esc(e.label)}</option>`
              ).join('')}
            </select>
          </div>
          <div class="ab-field">
            <label for="wf-itin">Itinerary id</label>
            <div class="ab-inputwrap">${icon('hash')}
              <input class="ab-input ab-mono" id="wf-itin" name="itinerary_id" type="search" placeholder="10123456789" value="${esc(filters.itinerary_id)}">
            </div>
          </div>
          <div class="ab-field">
            <label for="wf-endpoint">Endpoint</label>
            <select class="ab-select" id="wf-endpoint" name="endpoint">
              <option value="">Any endpoint</option>
              <option value="prod"${filters.endpoint === 'prod' ? ' selected' : ''}>Production</option>
              <option value="test"${filters.endpoint === 'test' ? ' selected' : ''}>Test</option>
            </select>
          </div>
          <div class="ab-field">
            <label for="wf-status">Status</label>
            <select class="ab-select" id="wf-status" name="status">
              <option value="">Any status</option>
              ${NOTIF_STATUSES.map((s) => `<option value="${s}"${filters.status === s ? ' selected' : ''}>${esc(humanize(s))}</option>`).join('')}
            </select>
          </div>
          <div class="ab-field ab-searchsubmit">
            <span class="ab-field-label" aria-hidden="true">&nbsp;</span>
            <div class="ab-btnrow">
              <button type="submit" class="ab-btn ab-btn--brand ab-grow">${icon('filter')}<span>Apply</span></button>
              <button type="button" class="ab-btn ab-btn--ghost" data-clear>${icon('rotate-ccw')}<span class="ab-hide-sm">Clear</span></button>
            </div>
          </div>
        </div>
      </form>

      <section>
        ${sectionHead('Received', '<span id="wh-count"></span>')}
        <div id="wh-list"></div>
      </section>
    </div>`;

  const form = $('#wh-filters', ctx.view);
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const next = new URLSearchParams();
    new FormData(form).forEach((v, k) => {
      if (String(v).trim()) next.set(k, String(v).trim());
    });
    navigate(`/webhooks${next.toString() ? `?${next}` : ''}`);
  });
  $('[data-clear]', form).addEventListener('click', () => navigate('/webhooks'));
  $('[data-simulate]', ctx.view).addEventListener('click', () => openSimulateDialog(ctx, filters));

  await loadNotifications(ctx, filters);
}

async function loadNotifications(ctx, filters) {
  const host = $('#wh-list', ctx.view);
  if (!host) return;
  host.innerHTML = `<div class="ab-stack">${Array.from({ length: 4 })
    .map(() => `<div class="ab-card ab-card--pad">${skeletonLines(2, ['46%', '74%'])}</div>`)
    .join('')}</div>`;
  try {
    const query = { limit: 100 };
    Object.keys(filters).forEach((k) => {
      if (filters[k]) query[k] = filters[k];
    });
    const res = await api.notifications(query);
    if (ctx.isStale() || !$('#wh-list', ctx.view)) return;
    const list = (res && res.notifications) || [];
    const count = $('#wh-count', ctx.view);
    if (count) count.textContent = `${fmtNumber(list.length)} of ${fmtNumber(res.total || list.length)}`;
    announce(`${list.length} notifications listed.`);

    if (!list.length) {
      fill(
        $('#wh-list', ctx.view),
        emptyState({
          icon: 'webhook',
          title: 'No notifications yet',
          body: 'Nothing has been pushed with these filters. Use “Simulate push” to send a realistic payload through the ingestion path.',
          action: `<button type="button" class="ab-btn ab-btn--outline" data-simulate-empty>${icon('play')}<span>Simulate push</span></button>`,
        })
      );
      const b = $('[data-simulate-empty]', ctx.view);
      if (b) b.addEventListener('click', () => openSimulateDialog(ctx, filters));
      return;
    }

    fill($('#wh-list', ctx.view), `<div class="ab-stack">${list.map(notificationItem).join('')}</div>`);

    $$('.ab-notif-head', $('#wh-list', ctx.view)).forEach((btn) => {
      btn.addEventListener('click', () => {
        const body = btn.nextElementSibling;
        const open = btn.getAttribute('aria-expanded') === 'true';
        btn.setAttribute('aria-expanded', String(!open));
        body.hidden = open;
        const chev = $('[data-chev]', btn);
        if (chev) chev.style.transform = open ? '' : 'rotate(180deg)';
      });
    });
  } catch (err) {
    if (ctx.isStale() || !$('#wh-list', ctx.view)) return;
    fill($('#wh-list', ctx.view), errorState(err, { retryLabel: 'Reload notifications' }));
    $('[data-retry]', ctx.view).addEventListener('click', () => loadNotifications(ctx, filters));
  }
}

function notificationItem(n) {
  const id = `notif-${esc(n.notification_id)}`;
  return `<article class="ab-notif">
    <button type="button" class="ab-notif-head" aria-expanded="false" aria-controls="${id}">
      <span class="ab-grow" style="min-width:0">
        <span class="ab-notif-event">${esc(n.event_type || 'unknown.event')}</span>
        <span class="ab-notif-meta">
          ${n.itinerary_id ? `<span>${icon('hash', 'ab-i--sm')} ${esc(n.itinerary_id)}</span>` : ''}
          <span>${icon('server', 'ab-i--sm')} ${esc(humanize(n.endpoint || 'test'))}</span>
          ${n.property_hcn ? `<span>${icon('key', 'ab-i--sm')} ${esc(n.property_hcn)}</span>` : ''}
          <span>${icon('clock', 'ab-i--sm')} ${esc(fmtDateTime(n.created_at))} · ${esc(fmtRelative(n.created_at))}</span>
        </span>
      </span>
      ${statusPill(n.status)}
      ${icon('chevron-down', 'ab-i--md')}
    </button>
    <div class="ab-notif-body" id="${id}" hidden>
      ${
        n.raw_payload
          ? `<div class="ab-codebar"><span>Raw payload</span>
              <button type="button" class="ab-copybtn" data-copy-target="${id}-json">${icon('copy', 'ab-i--sm')}<span>Copy</span></button></div>
             <div id="${id}-json">${jsonView(n.raw_payload)}</div>`
          : `<p class="ab-caption">No payload stored for this notification.</p>`
      }
      ${
        n.headers
          ? `<details style="margin-top:var(--space-3)"><summary class="ab-label" style="cursor:pointer">Request headers</summary>${jsonView(
              n.headers
            )}</details>`
          : ''
      }
    </div>
  </article>`;
}

/* ==========================================================================
   Simulate dialog
   ========================================================================== */

/** The simulate dialog's form: itinerary picker, notification type and its fields, endpoint. */
function simulateFormHTML() {
  return `<form id="sim-form" class="ab-stack-4" novalidate>
      <p class="ab-body-sm ab-muted">The payload is built to look like a real Expedia push and is ingested through
        the same path, so whatever it changes on the booking really changes.</p>

      ${sectionHead('Itinerary')}
      <div class="ab-field">
        <label for="sim-itin-filter">Find a booking</label>
        <div class="ab-inputwrap">${icon('search')}
          <input class="ab-input" id="sim-itin-filter" type="search" placeholder="Filter by itinerary, property or guest" autocomplete="off">
        </div>
      </div>
      <div class="ab-field">
        <label for="sim-itin">Itinerary</label>
        <select class="ab-select" id="sim-itin" name="itinerary_id" data-autofocus>
          <option value="">Loading bookings…</option>
        </select>
        <p class="ab-hint" id="sim-itin-hint">Bookings come from GET /api/v1/bookings.</p>
      </div>
      <div class="ab-field" id="sim-itin-other-wrap" hidden>
        <label for="sim-itin-other">Itinerary id</label>
        <input class="ab-input ab-mono" id="sim-itin-other" type="text" placeholder="10123456789">
      </div>

      ${sectionHead('Notification')}
      <div class="ab-field">
        <label for="sim-event">Notification type</label>
        <select class="ab-select" id="sim-event" name="event_type">
          ${EVENT_TYPES.map((e) => `<option value="${e.value}">${esc(e.label)} — ${esc(e.value)}</option>`).join('')}
        </select>
        <p class="ab-hint" id="sim-event-note"></p>
      </div>

      <div class="ab-field" data-field="status" hidden>
        <label for="sim-status">New booking status</label>
        <select class="ab-select" id="sim-status" name="status">
          <option value="CONFIRMED">Confirmed</option>
          <option value="PENDING">Pending</option>
          <option value="CANCELLED">Cancelled</option>
        </select>
      </div>

      <div class="ab-field" data-field="property_hcn" hidden>
        <label for="sim-hcn">Hotel confirmation number</label>
        <div class="ab-inputwrap">${icon('key')}
          <input class="ab-input ab-mono" id="sim-hcn" name="property_hcn" type="text" placeholder="HCN-7781">
        </div>
        <p class="ab-hint">Leave empty and the platform generates one.</p>
      </div>

      <div class="ab-field" data-field="sender_name" hidden>
        <label for="sim-sender">Sender name</label>
        <input class="ab-input" id="sim-sender" name="sender_name" type="text" placeholder="Front Desk">
      </div>

      <div class="ab-field" data-field="message_text" hidden>
        <label for="sim-text">Message text</label>
        <textarea class="ab-textarea" id="sim-text" name="message_text" rows="3"
          placeholder="Your room will be ready from 14:00. Reception is staffed 24 hours."></textarea>
      </div>

      ${sectionHead('Delivery')}
      <div class="ab-field">
        <label for="sim-endpoint">Endpoint</label>
        <select class="ab-select" id="sim-endpoint" name="endpoint">
          ${ENDPOINTS.map(([v, l], i) => `<option value="${v}"${i === 0 ? ' selected' : ''}>${esc(l)}</option>`).join('')}
        </select>
      </div>

      <div id="sim-result"></div>
    </form>`;
}

/** What a successful simulate call changed, and the simulator's raw response. */
function simulateResultHTML(def, itineraryId, payload, effects, res) {
  return `<div class="ab-stack-4">
            <div class="ab-alert ab-alert--success" role="status">
              ${icon('check-circle', 'ab-i--md')}
              <span><strong class="ab-alert-title">Notification ingested</strong>
                ${esc(def.label)} on itinerary <span class="ab-mono">${esc(itineraryId)}</span> via the
                ${esc(payload.endpoint)} endpoint.</span>
            </div>
            <div>
              <p class="ab-eyebrow">What it changed</p>
              ${
                effects.length
                  ? `<ul style="list-style:none;padding:0;margin:var(--space-2) 0 0;display:flex;flex-direction:column;gap:var(--space-2)">
                      ${effects
                        .map((ef) => {
                          // Effects arrive either as `hcn_written` or as
                          // `hcn_written:HCN-7781` — keep the value verbatim.
                          const raw = String(ef);
                          const sep = raw.indexOf(':');
                          const key = sep === -1 ? raw : raw.slice(0, sep);
                          const value = sep === -1 ? '' : raw.slice(sep + 1);
                          const [ico, label] = EFFECT_LABELS[key] || ['dot', humanize(key)];
                          return `<li class="ab-inline">${icon(ico, 'ab-i--md')}<span class="ab-body-sm">${esc(label)}${
                            value ? ` — <span class="ab-mono">${esc(value)}</span>` : ''
                          }</span></li>`;
                        })
                        .join('')}
                    </ul>`
                  : `<p class="ab-body-sm ab-muted" style="margin-top:var(--space-2)">The platform reported no changes for this event.</p>`
              }
            </div>
            <div>
              <div class="ab-codebar"><span>Simulator response</span>
                <button type="button" class="ab-copybtn" data-copy-target="sim-json">${icon('copy', 'ab-i--sm')}<span>Copy</span></button>
              </div>
              <div id="sim-json">${jsonView(res)}</div>
            </div>
          </div>`;
}

function openSimulateDialog(ctx, filters) {
  openOverlay({
    title: 'Simulate a push notification',
    wide: true,
    body: simulateFormHTML(),
    footer: `<span class="ab-dialog-foot-note">Portal sessions count as live mode, so simulate is allowed.</span>
      <button type="button" class="ab-btn ab-btn--outline" data-close>Close</button>
      <button type="submit" form="sim-form" class="ab-btn ab-btn--accent" id="sim-go">${icon('send')}<span>Send notification</span></button>`,
    onMount: async (h) => {
      const eventSel = $('#sim-event', h.body);
      const note = $('#sim-event-note', h.body);
      const itinSel = $('#sim-itin', h.body);
      const itinFilter = $('#sim-itin-filter', h.body);
      const otherWrap = $('#sim-itin-other-wrap', h.body);
      let bookings = [];

      /* --- reveal only the fields this event type uses --- */
      function syncFields() {
        const def = EVENT_TYPES.find((e) => e.value === eventSel.value) || EVENT_TYPES[0];
        note.textContent = def.note;
        $$('[data-field]', h.body).forEach((wrap) => {
          wrap.hidden = !def.fields.includes(wrap.dataset.field);
        });
      }
      eventSel.addEventListener('change', syncFields);
      syncFields();

      /* --- itinerary picker, from real bookings --- */
      function paintOptions(list) {
        const opts = list
          .map((b) => {
            const guest = b.guest || {};
            const label = `${b.itinerary_id} — ${b.property_name || b.property_id} — ${
              [guest.first_name, guest.last_name].filter(Boolean).join(' ') || 'no guest'
            } (${humanize(b.status || '')})`;
            return `<option value="${esc(b.itinerary_id)}">${esc(label)}</option>`;
          })
          .join('');
        itinSel.innerHTML = `${opts}<option value="__other">Other — type an itinerary id</option>`;
        otherWrap.hidden = itinSel.value !== '__other';
      }

      try {
        const res = await api.bookings({ limit: 100, sort: 'created_desc' });
        bookings = res.bookings || [];
        if (!bookings.length) {
          itinSel.innerHTML = `<option value="__other">Other — type an itinerary id</option>`;
          otherWrap.hidden = false;
          $('#sim-itin-hint', h.body).textContent = 'No bookings exist yet, so type an itinerary id by hand.';
        } else {
          paintOptions(bookings);
          $('#sim-itin-hint', h.body).textContent = `${bookings.length} bookings loaded from GET /api/v1/bookings.`;
        }
      } catch (err) {
        itinSel.innerHTML = `<option value="__other">Other — type an itinerary id</option>`;
        otherWrap.hidden = false;
        $('#sim-itin-hint', h.body).innerHTML = `Booking list unavailable (${esc(err.message)}). Type an itinerary id instead.`;
      }

      itinFilter.addEventListener('input', () => {
        const term = itinFilter.value.trim().toLowerCase();
        if (!term) {
          paintOptions(bookings);
          return;
        }
        const matched = bookings.filter((b) => {
          const guest = b.guest || {};
          return [b.itinerary_id, b.property_name, b.property_id, guest.first_name, guest.last_name, b.status]
            .filter(Boolean)
            .join(' ')
            .toLowerCase()
            .includes(term);
        });
        paintOptions(matched);
        $('#sim-itin-hint', h.body).textContent = `${matched.length} of ${bookings.length} bookings match “${itinFilter.value.trim()}”.`;
      });

      itinSel.addEventListener('change', () => {
        otherWrap.hidden = itinSel.value !== '__other';
        if (!otherWrap.hidden) $('#sim-itin-other', h.body).focus();
      });

      /* --- submit --- */
      $('#sim-form', h.body).addEventListener('submit', async (e) => {
        e.preventDefault();
        const btn = $('#sim-go', h.host);
        const result = $('#sim-result', h.body);
        const def = EVENT_TYPES.find((ev) => ev.value === eventSel.value) || EVENT_TYPES[0];
        const itineraryId =
          itinSel.value === '__other' ? $('#sim-itin-other', h.body).value.trim() : itinSel.value;

        if (!itineraryId) {
          result.innerHTML = alertStrip('Pick a booking or type an itinerary id.', 'warning');
          return;
        }
        if (def.fields.includes('message_text') && !$('#sim-text', h.body).value.trim()) {
          result.innerHTML = alertStrip('This notification type carries a message, so the text is required.', 'warning');
          $('#sim-text', h.body).focus();
          return;
        }

        const payload = { event_type: def.value, itinerary_id: itineraryId, endpoint: $('#sim-endpoint', h.body).value };
        if (def.fields.includes('status')) payload.status = $('#sim-status', h.body).value;
        if (def.fields.includes('property_hcn')) {
          const hcn = $('#sim-hcn', h.body).value.trim();
          if (hcn) payload.property_hcn = hcn;
        }
        if (def.fields.includes('message_text')) payload.message_text = $('#sim-text', h.body).value.trim();
        if (def.fields.includes('sender_name')) {
          const sender = $('#sim-sender', h.body).value.trim();
          if (sender) payload.sender_name = sender;
        }

        btn.disabled = true;
        $('span', btn).textContent = 'Sending…';
        result.innerHTML = `<span class="ab-inline-loading"><span class="ab-spinner"></span>Running the payload through ingestion…</span>`;

        try {
          const res = await api.simulate(payload);
          const effects = (res && res.effects) || [];
          result.innerHTML = simulateResultHTML(def, itineraryId, payload, effects, res);
          announce(
            `Notification ingested. ${
              effects.length ? effects.map((x) => humanize(String(x).split(':')[0])).join(', ') : 'No changes.'
            }`
          );
          toast('Notification ingested.', 'success');
          loadNotifications(ctx, filters);
        } catch (err) {
          result.innerHTML = alertStrip(
            err.code === 'forbidden'
              ? `${err.message} The simulator needs a live credential or a portal session.`
              : err.message,
            'danger',
            'Simulation rejected'
          );
        } finally {
          btn.disabled = false;
          $('span', btn).textContent = 'Send notification';
        }
      });
    },
  });
}
