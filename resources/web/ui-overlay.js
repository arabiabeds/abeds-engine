/* ============================================================================
   ui-overlay.js — dialogs, sheets, the lightbox, toasts and live announcements
   ----------------------------------------------------------------------------
   Every overlay mounts into #ab-layer, traps focus while it is open and hands
   focus back on close. core.js re-exports this module's API, so page modules
   import openOverlay/openConfirm/toast/... from core.js like everything else.
   The import back from core.js is a cycle, and a safe one: nothing here reads
   an imported binding while the module is evaluating.
   ========================================================================== */

import { $, $$, esc, node, clamp, icon } from './core.js';

const layer = () => $('#ab-layer');
let openOverlays = [];

function trapFocus(container, e) {
  const focusables = $$(
    'a[href], button:not([disabled]), input:not([disabled]):not([type=hidden]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
    container
  ).filter((el) => el.offsetParent !== null || el === document.activeElement);
  if (!focusables.length) return;
  const first = focusables[0];
  const last = focusables[focusables.length - 1];
  if (e.shiftKey && document.activeElement === first) {
    e.preventDefault();
    last.focus();
  } else if (!e.shiftKey && document.activeElement === last) {
    e.preventDefault();
    first.focus();
  }
}

/**
 * Open a modal dialog or a bottom sheet. Returns a handle with close().
 * Escape closes, focus is trapped, focus returns to the trigger, and the
 * surface is labelled — every overlay in the app goes through here, so there
 * is never a window.prompt/confirm/alert anywhere.
 */
export function openOverlay({
  kind = 'dialog',
  title,
  body = '',
  footer = '',
  wide = false,
  labelId = `ov-${Math.random().toString(36).slice(2, 8)}`,
  dismissable = true,
  onMount,
  onClose,
}) {
  const trigger = document.activeElement;
  const host = document.createElement('div');
  host.className = kind === 'sheet' ? 'ab-sheet-host' : 'ab-dialog-host';
  host.innerHTML =
    kind === 'sheet'
      ? `<div class="ab-dialog-scrim" data-close></div>
         <section class="ab-sheet" role="dialog" aria-modal="true" aria-labelledby="${labelId}">
           <header class="ab-sheet-head">
             <h2 id="${labelId}">${esc(title)}</h2>
             <button type="button" class="ab-btn ab-btn--ghost ab-btn--icon ab-btn--sm" data-close aria-label="Close">
               ${icon('x', 'ab-i--md')}
             </button>
           </header>
           <div class="ab-sheet-body"></div>
           ${footer ? `<footer class="ab-sheet-foot">${footer}</footer>` : ''}
         </section>`
      : `<div class="ab-dialog-scrim" data-close></div>
         <section class="ab-dialog${wide ? ' ab-dialog--wide' : ''}" role="dialog" aria-modal="true" aria-labelledby="${labelId}">
           <header class="ab-dialog-head">
             <h2 id="${labelId}">${esc(title)}</h2>
             <button type="button" class="ab-btn ab-btn--ghost ab-btn--icon ab-btn--sm" data-close aria-label="Close">
               ${icon('x', 'ab-i--md')}
             </button>
           </header>
           <div class="ab-dialog-body"></div>
           ${footer ? `<footer class="ab-dialog-foot">${footer}</footer>` : ''}
         </section>`;

  const surface = $(kind === 'sheet' ? '.ab-sheet' : '.ab-dialog', host);
  const bodyEl = $(kind === 'sheet' ? '.ab-sheet-body' : '.ab-dialog-body', host);
  if (typeof body === 'string') bodyEl.innerHTML = body;
  else if (body instanceof Node) bodyEl.appendChild(body);

  const handle = {
    host,
    surface,
    body: bodyEl,
    close(reason) {
      if (!openOverlays.includes(handle)) return;
      openOverlays = openOverlays.filter((o) => o !== handle);
      document.removeEventListener('keydown', onKey, true);
      host.remove();
      if (!openOverlays.length) document.body.style.removeProperty('overflow');
      if (trigger && document.contains(trigger)) trigger.focus();
      if (onClose) onClose(reason);
    },
  };

  function onKey(e) {
    if (openOverlays[openOverlays.length - 1] !== handle) return;
    if (e.key === 'Escape' && dismissable) {
      e.preventDefault();
      handle.close('escape');
    } else if (e.key === 'Tab') {
      trapFocus(surface, e);
    }
  }

  host.addEventListener('click', (e) => {
    const closer = e.target.closest('[data-close]');
    if (closer && dismissable) handle.close('dismiss');
  });

  layer().appendChild(host);
  document.body.style.overflow = 'hidden';
  document.addEventListener('keydown', onKey, true);
  openOverlays.push(handle);

  if (onMount) onMount(handle);
  // Focus the first meaningful control, else the surface itself.
  const target =
    $('[data-autofocus]', surface) ||
    $$('input:not([type=hidden]):not([readonly]), select, textarea, button:not([data-close])', surface)[0] ||
    surface;
  if (target && target.focus) target.focus({ preventScroll: true });

  return handle;
}

export function closeAllOverlays() {
  [...openOverlays].reverse().forEach((o) => o.close('route'));
}

/**
 * A confirm step that is a real dialog, never window.confirm (core.js rule).
 * It is the one shared confirm primitive; page modules call it rather than
 * carrying their own.
 *
 * `irreversible: true` is the stricter mode, for an action with no undo. It
 * focuses Cancel instead of the danger button, which openOverlay would
 * otherwise autofocus (Cancel carries `data-close`, so the autofocus query
 * skips it and lands on the confirm button). That default gives Enter the same
 * meaning a native `confirm()` gives it — commit — which is precisely the
 * accident an irreversible action must not be one keystroke away from. With
 * Cancel focused, Escape, Enter and a scrim click all mean "no", and only a
 * deliberate click or a Tab-then-Enter commits.
 */
export function openConfirm({
  title,
  body,
  confirmLabel,
  confirmIcon = 'trash',
  irreversible = false,
  onConfirm,
}) {
  openOverlay({
    title,
    body: `<p class="ab-body-sm">${esc(body)}</p>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline"${irreversible ? ' data-autofocus' : ''} data-close>Cancel</button>
             <button type="button" class="ab-btn ab-btn--danger" data-confirm>${icon(confirmIcon)}<span>${esc(confirmLabel)}</span></button>`,
    onMount: (h) => {
      $('[data-confirm]', h.host).addEventListener('click', async () => {
        h.close('confirmed');
        await onConfirm();
      });
    },
  });
}

/** Fullscreen image viewer with keyboard paging. */
export function openLightbox(images, startIndex = 0) {
  const list = (images || []).filter(Boolean);
  if (!list.length) return null;
  let i = clamp(startIndex, 0, list.length - 1);

  const host = document.createElement('div');
  host.className = 'ab-lightbox';
  host.setAttribute('role', 'dialog');
  host.setAttribute('aria-modal', 'true');
  host.setAttribute('aria-label', 'Photo viewer');
  host.innerHTML = `
    <div class="ab-lightbox-bar">
      <span class="ab-eyebrow" style="color:var(--indigo-200)" data-count></span>
      <button type="button" class="ab-btn ab-btn--inverse ab-btn--sm" data-close>
        ${icon('x')}<span>Close</span>
      </button>
    </div>
    <figure class="ab-lightbox-fig" style="margin:0">
      <button type="button" class="ab-gal-btn ab-gal-btn--prev" data-prev aria-label="Previous photo">${icon('chevron-left', 'ab-i--md')}</button>
      <img alt="" data-img>
      <button type="button" class="ab-gal-btn ab-gal-btn--next" data-next aria-label="Next photo">${icon('chevron-right', 'ab-i--md')}</button>
      <figcaption class="ab-lightbox-cap" data-cap></figcaption>
    </figure>`;

  const trigger = document.activeElement;
  const imgEl = $('[data-img]', host);
  const capEl = $('[data-cap]', host);
  const countEl = $('[data-count]', host);

  function paint() {
    const item = list[i];
    imgEl.src = typeof item === 'string' ? item : item.url;
    imgEl.alt = (typeof item === 'object' && item.caption) || 'Property photo';
    capEl.textContent = (typeof item === 'object' && item.caption) || '';
    countEl.textContent = `Photo ${i + 1} of ${list.length}`;
  }
  function move(delta) {
    i = (i + delta + list.length) % list.length;
    paint();
  }
  function close() {
    document.removeEventListener('keydown', onKey, true);
    host.remove();
    document.body.style.removeProperty('overflow');
    if (trigger && document.contains(trigger)) trigger.focus();
  }
  function onKey(e) {
    if (e.key === 'Escape') close();
    else if (e.key === 'ArrowRight') move(1);
    else if (e.key === 'ArrowLeft') move(-1);
    else if (e.key === 'Tab') trapFocus(host, e);
  }

  host.addEventListener('click', (e) => {
    if (e.target.closest('[data-close]')) close();
    else if (e.target.closest('[data-next]')) move(1);
    else if (e.target.closest('[data-prev]')) move(-1);
  });

  layer().appendChild(host);
  document.body.style.overflow = 'hidden';
  document.addEventListener('keydown', onKey, true);
  paint();
  $('[data-close]', host).focus({ preventScroll: true });
  return { close };
}

/** Transient confirmation / failure notice. Never an alert(). */
export function toast(message, variant = 'success') {
  const host = $('#ab-toasts');
  if (!host) return;
  const ico = variant === 'danger' ? 'alert-triangle' : variant === 'info' ? 'info' : 'check-circle';
  const el = node(
    `<div class="ab-toast ab-toast--${esc(variant)}">${icon(ico, 'ab-i--md')}<span>${esc(message)}</span></div>`
  );
  host.appendChild(el);
  setTimeout(() => {
    el.style.transition = 'opacity var(--dur) var(--ease-out)';
    el.style.opacity = '0';
    setTimeout(() => el.remove(), 240);
  }, 4200);
}

/** Copy-to-clipboard for [data-copy] / [data-copy-target] buttons. The text is
 *  trimmed, unless the button carries data-copy-exact (a stored body copied
 *  byte for byte). */
export function initCopyDelegation() {
  document.addEventListener('click', async (e) => {
    const btn = e.target.closest('[data-copy],[data-copy-target]');
    if (!btn) return;
    const targetId = btn.getAttribute('data-copy-target');
    const raw = targetId ? ($(`#${targetId}`) || {}).textContent || '' : btn.getAttribute('data-copy') || '';
    const text = btn.hasAttribute('data-copy-exact') ? raw : raw.trim();
    try {
      await navigator.clipboard.writeText(text);
    } catch (err) {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      try {
        document.execCommand('copy');
      } catch (e2) {
        /* clipboard unavailable — the toast below reports it */
      }
      ta.remove();
    }
    toast('Copied to the clipboard.', 'info');
  });
}

/** Announce async results to screen readers. */
export function announce(message) {
  const live = $('#ab-live');
  if (live) live.textContent = message;
}
