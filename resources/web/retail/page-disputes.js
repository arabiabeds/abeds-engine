/* Disputes: /disputes lists the agency subtree's disputes, /disputes/<id> is
   one dispute -- its facts, what is expected from the agency next, the
   conversation with operations and the evidence -- and openDisputeDialog is
   the structured form the booking screen opens. Every dispute becomes a
   Salesforce Case server-side; this screen only shows what the API says
   (internal/retail/dispute.go). Comments and evidence are accepted while the
   dispute is open (can_add). */

import { t } from './i18n.js';
import {
  api, esc, icon, fmtDay, fmtDateTime, fmtMoneyExact, fmtNumber, errorHTML, loadingHTML, disputeFileURL, readFileBase64,
  openDialog, showFormError, clearFormError, localError, busy, toast,
} from './core.js';

const CATEGORIES = ['not_as_booked', 'overbooking_walk', 'wrong_price', 'cancellation_noshow_charge', 'other'];
const SOURCES = ['hotel', 'agency_customer'];
const MAX_FILES = 5;
const MAX_FILE_BYTES = 5 * 1024 * 1024;
const FILE_TYPES = ['image/jpeg', 'image/png', 'application/pdf'];
const TONES = { open: 'info', in_review: 'info', awaiting_agency: 'warning', resolved: 'success', rejected: 'neutral' };

export function disputeStatusPill(status) {
  return `<span class="r-pill r-pill--${TONES[status] || 'neutral'}">${esc(t('dispute.status.' + status))}</span>`;
}

const catLabel = (c) => t('dispute.cat.' + c);

/** Checks the picked files before they are read: a convenience only, the
    server validates the bytes. Returns a message key or ''. */
function fileProblem(files, already = 0) {
  if (already + files.length > MAX_FILES) return 'dispute.tooMany';
  for (const f of files) {
    if (f.size > MAX_FILE_BYTES) return 'dispute.fileTooBig';
    if (!FILE_TYPES.includes(f.type)) return 'dispute.fileType';
  }
  return '';
}

/** Uploads files one request each; returns how many failed. */
async function uploadFiles(id, files) {
  let failed = 0;
  for (const f of files) {
    try {
      await api.addDisputeFile(id, f.name, await readFileBase64(f));
    } catch { failed += 1; }
  }
  return failed;
}

/** The structured "report a problem" form for booking b. On success the agent
    lands on the new dispute. */
export function openDisputeDialog(ctx, b) {
  const dlg = openDialog(t('dispute.reportTitle'), `<form class="r-form" novalidate>
    <div data-error></div>
    <p class="r-note">${icon('info', 'r-i--sm')}<span>${esc(t('dispute.intro'))}</span></p>
    <div class="r-field"><label for="d-cat">${esc(t('dispute.category'))}</label>
      <select class="r-input" id="d-cat" name="category">${CATEGORIES.map((c) => `<option value="${c}">${esc(catLabel(c))}</option>`).join('')}</select></div>
    <div class="r-field"><label for="d-src">${esc(t('dispute.source'))}</label>
      <select class="r-input" id="d-src" name="complaint_source">${SOURCES.map((s) => `<option value="${s}">${esc(t('dispute.src.' + s))}</option>`).join('')}</select></div>
    <div class="r-field"><label for="d-desc">${esc(t('dispute.description'))}</label>
      <textarea class="r-input r-textarea" id="d-desc" name="description" rows="5" maxlength="5000" required></textarea>
      <p class="r-hint">${esc(t('dispute.descriptionHint'))}</p></div>
    <div class="r-field"><label for="d-res">${esc(t('dispute.resolution'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
      <textarea class="r-input r-textarea" id="d-res" name="requested_resolution" rows="2" maxlength="1000"></textarea></div>
    <div class="r-field"><label for="d-amt">${esc(t('dispute.amount'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
      <input class="r-input r-input--short" id="d-amt" name="requested_amount" type="number" min="0" step="0.01" inputmode="decimal">
      <p class="r-hint">${esc(b.currency || '')}</p></div>
    <div class="r-field"><label for="d-files">${esc(t('dispute.evidence'))} <span class="r-optional">${esc(t('common.optional'))}</span></label>
      <input class="r-input" id="d-files" name="files" type="file" multiple accept="image/jpeg,image/png,application/pdf">
      <p class="r-hint">${esc(t('dispute.evidenceHint'))}</p></div>
    <div class="r-form-actions">
      <button type="button" class="r-btn r-btn--ghost" data-close>${esc(t('common.cancel'))}</button>
      <button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('dispute.submit'))}</span></button>
    </div></form>`);
  const form = dlg.querySelector('form');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(form);
    const files = [...form.files.files];
    const problem = fileProblem(files);
    if (problem) { showFormError(form, localError(problem, 'files')); return; }
    const amount = form.requested_amount.value.trim();
    try {
      const d = await busy(form.querySelector('[type=submit]'), async () => {
        const made = await api.createDispute({
          booking_id: b.id, category: form.category.value, complaint_source: form.complaint_source.value,
          description: form.description.value.trim(), requested_resolution: form.requested_resolution.value.trim(),
          requested_amount: amount === '' ? null : Number(amount),
        });
        made.uploadFailures = await uploadFiles(made.id, files);
        return made;
      });
      dlg.close();
      toast(t('dispute.created'));
      if (d.uploadFailures) toast(t('dispute.uploadFailed'), { warn: true });
      if (ctx.alive()) ctx.navigate(`/disputes/${d.id}`);
    } catch (err) {
      showFormError(form, err);
    }
  });
}

export async function render(ctx) {
  const rest = location.pathname.slice('/disputes'.length).replace(/^\//, '');
  if (rest) {
    if (!/^\d+$/.test(rest)) { ctx.navigate('/disputes', { replace: true }); return t('nav.disputes'); }
    return renderOne(ctx, rest);
  }
  return renderList(ctx);
}

async function renderList(ctx) {
  const q = new URLSearchParams(location.search);
  const bookingID = /^\d+$/.test(q.get('booking_id') || '') ? q.get('booking_id') : '';
  const page = Math.max(1, Number(q.get('page')) || 1);
  const limit = 25;
  ctx.main.innerHTML = `<section class="r-page">${loadingHTML()}</section>`;
  const res = await api.disputes({ booking_id: bookingID, limit, offset: (page - 1) * limit });
  if (!ctx.alive()) return t('nav.disputes');
  const rows = res.disputes || [];
  const pages = Math.max(1, Math.ceil((res.total || 0) / limit));
  const link = (p) => `/disputes?${new URLSearchParams({ ...(bookingID ? { booking_id: bookingID } : {}), page: p })}`;
  ctx.main.innerHTML = `<section class="r-page">
    <header class="r-page-head"><div><h1>${esc(t('disputes.title'))}</h1><p class="r-muted">${esc(t('disputes.lead'))}</p></div></header>
    ${bookingID ? `<p class="r-note">${icon('filter', 'r-i--sm')}<span>${esc(t('disputes.forBooking'))}</span>
      <a class="r-link" href="/disputes" data-link>${esc(t('filter.clear'))}</a></p>` : ''}
    ${rows.length ? `<div class="r-card r-card--flush"><table class="r-table r-table--click">
      <thead><tr><th scope="col">${esc(t('disputes.reference'))}</th><th scope="col">${esc(t('disputes.booking'))}</th>
        <th scope="col">${esc(t('disputes.category'))}</th><th scope="col">${esc(t('disputes.status'))}</th>
        <th scope="col">${esc(t('disputes.next'))}</th><th scope="col">${esc(t('disputes.created'))}</th></tr></thead>
      <tbody>${rows.map((d) => `<tr data-id="${esc(d.id)}">
        <td data-label="${esc(t('disputes.reference'))}"><a class="r-link r-mono" href="/disputes/${esc(d.id)}" data-link>${esc(d.reference)}</a></td>
        <td data-label="${esc(t('disputes.booking'))}"><span class="r-break">${esc(d.hotel_name)}<br><span class="r-mono r-muted">${esc(d.itinerary_id || '')}</span></span></td>
        <td data-label="${esc(t('disputes.category'))}">${esc(catLabel(d.category))}</td><td data-label="${esc(t('disputes.status'))}">${disputeStatusPill(d.status)}</td>
        <td data-label="${esc(t('disputes.next'))}">${esc(t('dispute.next.' + d.next_step))}</td><td data-label="${esc(t('disputes.created'))}" class="r-num">${esc(fmtDateTime(d.created_at))}</td></tr>`).join('')}</tbody></table></div>
      ${pages > 1 ? `<nav class="r-pager" aria-label="${esc(t('pager.label'))}">
        <span class="r-muted r-num">${esc(t('pager.range', { first: fmtNumber((page - 1) * limit + 1), last: fmtNumber((page - 1) * limit + rows.length), total: fmtNumber(res.total) }))}</span>
        <span class="r-pager-btns">
          ${page > 1 ? `<a class="r-btn r-btn--outline r-btn--sm" href="${esc(link(page - 1))}" data-link>${icon('chevron-left')}<span>${esc(t('pager.prev'))}</span></a>` : ''}
          ${page < pages ? `<a class="r-btn r-btn--outline r-btn--sm" href="${esc(link(page + 1))}" data-link><span>${esc(t('pager.next'))}</span>${icon('chevron-right')}</a>` : ''}
        </span></nav>` : ''}`
    : `<div class="r-card r-empty">${icon('flag', 'r-i--xl')}<h2>${esc(t('disputes.none'))}</h2><p>${esc(t('disputes.noneHint'))}</p></div>`}
  </section>`;
  ctx.main.querySelector('tbody')?.addEventListener('click', (e) => {
    if (e.target.closest('a')) return;
    const tr = e.target.closest('tr[data-id]');
    if (tr) ctx.navigate(`/disputes/${encodeURIComponent(tr.dataset.id)}`);
  });
  return t('nav.disputes');
}

async function renderOne(ctx, id) {
  const d = await api.dispute(id);
  if (!ctx.alive()) return t('nav.disputes');
  paintOne(ctx, d);
  return `${d.reference} · ${d.hotel_name}`;
}

function paintOne(ctx, d) {
  const amount = d.requested_amount != null ? fmtMoneyExact(d.requested_amount, d.currency) : '—';
  const msgs = d.messages || [];
  const files = d.attachments || [];
  const nextTone = d.next_step === 'reply' ? 'warning' : 'info';
  ctx.main.innerHTML = `<section class="r-page r-page--wide">
    <div><a class="r-link" href="/disputes" data-link>${icon('arrow-left', 'r-i--sm')}${esc(t('disputes.back'))}</a></div>
    <header class="r-page-head"><div>
      <p class="r-eyebrow">${esc(t('disputes.reference'))} <span class="r-mono">${esc(d.reference)}</span>${d.sf_case_number ? ` · ${esc(t('dispute.case'))} <span class="r-mono">${esc(d.sf_case_number)}</span>` : ''}</p>
      <h1 class="r-break">${esc(catLabel(d.category))}</h1>
      <div class="r-badges">${disputeStatusPill(d.status)}</div></div></header>
    ${d.next_step !== 'none' ? `<div class="r-alert r-alert--${nextTone}" role="status">${icon('info')}<div><strong>${esc(t('dispute.nextTitle'))}</strong>
      <p class="r-alert-detail">${esc(t('dispute.next.' + d.next_step))}</p></div></div>` : ''}
    <div class="r-grid-2">
      <section class="r-card r-stack">
        <h2 class="r-card-title">${icon('flag')}<span>${esc(t('dispute.details'))}</span></h2>
        <dl class="r-dl">
          <div><dt>${esc(t('disputes.booking'))}</dt><dd><a class="r-link" href="/bookings/${esc(d.booking_id)}" data-link>${esc(d.hotel_name)} <span class="r-mono">${esc(d.itinerary_id || '')}</span></a></dd></div>
          <div><dt>${esc(t('dispute.stay'))}</dt><dd>${esc(fmtDay(d.checkin))} – ${esc(fmtDay(d.checkout))}</dd></div>
          <div><dt>${esc(t('dispute.source'))}</dt><dd>${esc(t('dispute.src.' + d.complaint_source))}</dd></div>
          <div><dt>${esc(t('dispute.raisedBy'))}</dt><dd>${esc(d.user_name)} · ${esc(d.agency_name)}</dd></div>
          <div><dt>${esc(t('disputes.created'))}</dt><dd>${esc(fmtDateTime(d.created_at))}</dd></div>
          <div><dt>${esc(t('dispute.amount'))}</dt><dd>${esc(amount)}</dd></div>
          <div><dt>${esc(t('dispute.resolution'))}</dt><dd class="r-break">${esc(d.requested_resolution || '—')}</dd></div>
        </dl>
        <h3 class="r-subtitle">${esc(t('dispute.description'))}</h3>
        <p class="r-pre">${esc(d.description)}</p>
      </section>
      <div class="r-stack">
        <section class="r-card r-stack">
          <h2 class="r-card-title">${icon('message-square')}<span>${esc(t('dispute.messages'))}</span></h2>
          ${msgs.length ? `<ul class="r-thread">${msgs.map((m) => `<li class="r-thread-item${m.from_operations ? ' r-thread-item--ops' : ''}">
            <p class="r-thread-meta"><strong>${esc(m.from_operations ? t('dispute.fromOps') : m.author)}</strong> · ${esc(fmtDateTime(m.created_at))}</p>
            <p class="r-pre">${esc(m.body)}</p></li>`).join('')}</ul>` : `<p class="r-muted">${esc(t('dispute.noMessages'))}</p>`}
          ${d.can_add ? `<form class="r-form" data-comment novalidate><div data-error></div>
            <div class="r-field"><label for="c-body">${esc(t('dispute.addComment'))}</label>
              <textarea class="r-input r-textarea" id="c-body" name="body" rows="3" maxlength="5000"></textarea></div>
            <div class="r-form-actions"><button type="submit" class="r-btn r-btn--primary">${icon('send')}<span>${esc(t('dispute.send'))}</span></button></div></form>`
    : `<p class="r-note">${icon('info', 'r-i--sm')}<span>${esc(t('dispute.closed'))}</span></p>`}
        </section>
        <section class="r-card r-stack">
          <h2 class="r-card-title">${icon('file-text')}<span>${esc(t('dispute.files'))}</span></h2>
          ${files.length ? `<ul class="r-filelist">${files.map((f) => `<li><a class="r-link" href="${esc(disputeFileURL(d.id, f.id))}" download>${icon('download', 'r-i--sm')}${esc(f.filename)}</a>
            <span class="r-muted">${esc(Math.max(1, Math.round(f.size / 1024)))} KB</span></li>`).join('')}</ul>` : `<p class="r-muted">${esc(t('dispute.noFiles'))}</p>`}
          ${d.can_add && files.length < MAX_FILES ? `<form class="r-form" data-upload novalidate><div data-error></div>
            <div class="r-field"><label for="f-file">${esc(t('dispute.addFile'))}</label>
              <input class="r-input" id="f-file" name="files" type="file" multiple accept="image/jpeg,image/png,application/pdf">
              <p class="r-hint">${esc(t('dispute.evidenceHint'))}</p></div>
            <div class="r-form-actions"><button type="submit" class="r-btn r-btn--outline">${icon('upload')}<span>${esc(t('dispute.upload'))}</span></button></div></form>` : ''}
        </section>
      </div>
    </div>
  </section>`;

  const reload = async () => { if (ctx.alive()) paintOne(ctx, await api.dispute(d.id)); };
  const comment = ctx.main.querySelector('[data-comment]');
  comment?.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(comment);
    const body = comment.body.value.trim();
    if (!body) { showFormError(comment, localError('dispute.commentEmpty', 'body')); return; }
    try {
      await busy(comment.querySelector('[type=submit]'), () => api.commentDispute(d.id, body));
      toast(t('dispute.commentSent'));
      await reload();
    } catch (err) { showFormError(comment, err); }
  });
  const upload = ctx.main.querySelector('[data-upload]');
  upload?.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(upload);
    const picked = [...upload.files.files];
    if (!picked.length) { showFormError(upload, localError('dispute.pickFile', 'files')); return; }
    const problem = fileProblem(picked, files.length);
    if (problem) { showFormError(upload, localError(problem, 'files')); return; }
    try {
      const failed = await busy(upload.querySelector('[type=submit]'), () => uploadFiles(d.id, picked));
      toast(t(failed ? 'dispute.uploadFailed' : 'dispute.uploaded'), { warn: !!failed });
      await reload();
    } catch (err) { showFormError(upload, err); }
  });
}
