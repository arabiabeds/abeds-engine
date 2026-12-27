/* Card payments (Phase F3): the payment configuration, the gateway's card
   form and the one card session a page may have open.

   Card data never touches this page or our server. Two gateways render the
   card fields in their own frames (the retail CSP allows their origins):
   - "stripe": Stripe.js confirms each authorisation itself, 3-D Secure
     included.
   - "checkout" (Checkout.com Frames): Frames only TOKENISES the card; the
     token goes to our server, which makes the hold and, when the issuer asks
     for 3-D Secure, answers a redirect URL. The browser leaves for the
     challenge and comes back to /checkout?ps=…, where the checkout screen
     resumes the session (saveResume / takeResume keep what the page needs
     across the round trip) and asks the server for the card's state.
   The provider script is loaded lazily -- only when an agent picks a card
   method -- by injecting a <script src>; nothing here is inline. A gateway
   with neither form (the fake one, in tests and development) has no card
   form at all: confirming is a no-op and the server decides. */

import { t, currentLang } from './i18n.js';
import { api, esc, ApiError } from './core.js';

const STRIPE_JS = 'https://js.stripe.com/v3/';
/** Checkout.com Frames v2 (Checkout.com serves it from one versioned channel,
    framesv2). */
const FRAMES_JS = 'https://cdn.checkout.com/js/framesv2.min.js';
const LOAD_TIMEOUT_MS = 20000;

let configLoad = null;

/** GET /payments/config, once per page load. A failure reads as "cards off"
    (the checkout then offers credit only) and is retried next time. */
export function paymentConfig() {
  if (!configLoad) {
    configLoad = api.paymentConfig().catch(() => {
      configLoad = null;
      return { card_enabled: false, max_parts: 1 };
    });
  }
  return configLoad;
}

let stripeLoad = null;

/** Loads Stripe.js once; resolves to the Stripe constructor. A failed load
    is forgotten so that a retry injects the script again. */
export function loadStripe() {
  if (window.Stripe) return Promise.resolve(window.Stripe);
  if (!stripeLoad) {
    stripeLoad = new Promise((resolve, reject) => {
      const s = document.createElement('script');
      s.src = STRIPE_JS;
      s.async = true;
      const timer = setTimeout(() => { s.remove(); reject(new Error('Stripe.js timed out')); }, LOAD_TIMEOUT_MS);
      s.addEventListener('load', () => {
        clearTimeout(timer);
        if (window.Stripe) resolve(window.Stripe);
        else reject(new Error('Stripe.js did not initialise'));
      });
      s.addEventListener('error', () => { clearTimeout(timer); s.remove(); reject(new Error('Stripe.js could not be loaded')); });
      document.head.append(s);
    }).catch((e) => { stripeLoad = null; throw e; });
  }
  return stripeLoad;
}

let framesLoad = null;

/** Loads Checkout.com Frames once; resolves to the Frames global. */
export function loadFrames() {
  if (window.Frames) return Promise.resolve(window.Frames);
  if (!framesLoad) {
    framesLoad = new Promise((resolve, reject) => {
      const s = document.createElement('script');
      s.src = FRAMES_JS;
      s.async = true;
      const timer = setTimeout(() => { s.remove(); reject(new Error('Frames timed out')); }, LOAD_TIMEOUT_MS);
      s.addEventListener('load', () => {
        clearTimeout(timer);
        if (window.Frames) resolve(window.Frames);
        else reject(new Error('Frames did not initialise'));
      });
      s.addEventListener('error', () => { clearTimeout(timer); s.remove(); reject(new Error('Frames could not be loaded')); });
      document.head.append(s);
    }).catch((e) => { framesLoad = null; throw e; });
  }
  return framesLoad;
}

/** Whether the gateway of this configuration has a card form of its own. */
export function hasCardForm(cfg) { return cfg.gateway === 'stripe' || cfg.gateway === 'checkout'; }

const RESUME_KEY = 'ab-retail-3ds';

/** What the checkout needs to pick a payment up again after a 3-D Secure
    redirect: the open session, the quote it books and the guest draft. It is
    tab-scoped session storage and holds no card data. */
export function saveResume(state) {
  try { sessionStorage.setItem(RESUME_KEY, JSON.stringify(state)); } catch { /* storage blocked: the return finds nothing */ }
}

/** The saved state, once, if it belongs to this payment session. */
export function takeResume(sessionId) {
  try {
    const raw = sessionStorage.getItem(RESUME_KEY);
    sessionStorage.removeItem(RESUME_KEY);
    const st = raw ? JSON.parse(raw) : null;
    return st && st.session && st.session.session_id === sessionId ? st : null;
  } catch { return null; }
}

/** The card field's look, read from the brand tokens: the field lives in a
    Stripe frame, which cannot see our CSS custom properties. */
function elementStyle() {
  const css = getComputedStyle(document.documentElement);
  const v = (name, fallback) => css.getPropertyValue(name).trim() || fallback;
  return {
    base: {
      color: v('--text-body', '#1F1F1F'),
      fontFamily: v('--font-body', 'system-ui, sans-serif'),
      fontSize: '16px',
      iconColor: v('--text-muted', '#6B6B80'),
      '::placeholder': { color: v('--text-subtle', '#9A9AAE') },
    },
    invalid: { color: v('--danger-700', '#B42318'), iconColor: v('--danger-500', '#D92D20') },
  };
}

/** A card form for a payment configuration, mounted into host.
    onChange(message) receives Stripe's own (translated) validation message,
    or '' once the field is valid again.
    The returned form: ready (a promise), fake, complete(), authorise(secret,
    name) -> {ok, message}, clear(), destroy(). */
export function mountCardForm(host, cfg, onChange) {
  if (cfg.gateway === 'checkout') return mountFrames(host, cfg, onChange);
  if (cfg.gateway !== 'stripe') {
    return {
      fake: true,
      ready: Promise.resolve(),
      complete: () => true,
      authorise: async () => ({ ok: true }),
      clear() {},
      destroy() {},
    };
  }
  let stripe = null;
  let card = null;
  let complete = false;
  host.innerHTML = `<span class="r-card-loading"><span class="r-spinner" aria-hidden="true"></span>${esc(t('checkout.cardLoading'))}</span>`;
  const ready = loadStripe().then((Stripe) => {
    const lang = currentLang();
    stripe = Stripe(cfg.publishable_key, { locale: lang });
    const elements = stripe.elements({ locale: lang });
    host.innerHTML = '';
    card = elements.create('card', { hidePostalCode: true, style: elementStyle() });
    card.on('change', (e) => {
      complete = !!e.complete;
      onChange?.(e.error ? e.error.message : '');
    });
    card.mount(host);
  });
  return {
    fake: false,
    ready,
    complete: () => complete,
    async authorise(part, name) {
      const res = await stripe.confirmCardPayment(part.client_secret, {
        payment_method: { card, billing_details: name ? { name } : {} },
      });
      if (res.error) {
        // An earlier attempt may already have succeeded (a lost answer, a
        // second click): the hold is what counts, not this call.
        const st = res.error.payment_intent && res.error.payment_intent.status;
        if (st === 'requires_capture') return { ok: true };
        return { ok: false, message: res.error.message || '' };
      }
      // Manual capture: a held card is requires_capture -- success for us.
      const st = res.paymentIntent && res.paymentIntent.status;
      return st === 'requires_capture' || st === 'succeeded' ? { ok: true } : { ok: false, message: '' };
    },
    clear() { card?.clear(); complete = false; },
    destroy() { try { card?.destroy(); } catch { /* already gone */ } card = null; },
  };
}

/** Checkout.com Frames: the card is tokenised in the provider's frames and
    the token is sent to our server (POST …/parts/{seq}/authorise), which makes
    the hold. authorise(part, name, {sessionId, beforeRedirect}) resolves to
    {ok}, {ok: false, message}, or {ok: false, redirecting: true} once the
    browser is on its way to the 3-D Secure challenge. */
function mountFrames(host, cfg, onChange) {
  let Frames = null;
  let complete = false;
  const setup = () => {
    host.innerHTML = '<div class="card-frame"></div>';
    Frames.init({ publicKey: cfg.publishable_key, localization: currentLang(), style: framesStyle() });
    Frames.addEventHandler(Frames.Events.CARD_VALIDATION_CHANGED, (e) => {
      complete = typeof Frames.isCardValid === 'function' ? !!Frames.isCardValid() : !!(e && e.isValid);
      onChange?.('');
    });
  };
  host.innerHTML = `<span class="r-card-loading"><span class="r-spinner" aria-hidden="true"></span>${esc(t('checkout.cardLoading'))}</span>`;
  const ready = loadFrames().then((F) => { Frames = F; setup(); });
  return {
    fake: false,
    ready,
    complete: () => complete,
    async authorise(part, name, hooks = {}) {
      let token;
      try {
        const data = await Frames.submitCard();
        token = data && data.token;
      } catch {
        return { ok: false, message: t('checkout.cardNotReadable') };
      }
      if (!token) return { ok: false, message: t('checkout.cardNotReadable') };
      let res;
      try {
        res = await api.authoriseCardPart(hooks.sessionId, part.seq, { token, name });
      } catch (err) {
        if (err instanceof ApiError && err.details && err.details.risk_flagged) return { ok: false, message: t('checkout.cardFlagged') };
        if (err instanceof ApiError && err.details && err.details.decline_reason) return { ok: false, message: err.details.decline_reason };
        return { ok: false, message: err instanceof ApiError ? err.message : '' };
      }
      if (res.status === 'requires_capture') return { ok: true };
      if (res.status === 'requires_action' && res.redirect_url) {
        hooks.beforeRedirect?.();
        window.location.assign(res.redirect_url);
        return { ok: false, redirecting: true };
      }
      return { ok: false, message: res.reason || '' };
    },
    clear() {
      if (!Frames) return;
      try { Frames.removeAllEventHandlers(Frames.Events.CARD_VALIDATION_CHANGED); } catch { /* none yet */ }
      complete = false;
      setup();
    },
    destroy() {
      try { Frames?.removeAllEventHandlers(Frames.Events.CARD_VALIDATION_CHANGED); } catch { /* already gone */ }
      host.innerHTML = '';
      complete = false;
    },
  };
}

/** Frames' field style, from the brand tokens (the field lives in a frame). */
function framesStyle() {
  const css = getComputedStyle(document.documentElement);
  const v = (name, fallback) => css.getPropertyValue(name).trim() || fallback;
  return {
    base: { color: v('--text-body', '#1F1F1F'), fontFamily: v('--font-body', 'system-ui, sans-serif'), fontSize: '16px' },
    invalid: { color: v('--danger-700', '#B42318') },
    placeholder: { base: { color: v('--text-subtle', '#9A9AAE') } },
  };
}

// The card session this page has open (one at a time): released when the
// agent cancels, switches method, leaves the screen or closes the tab. Best
// effort -- the server releases a forgotten session's holds after 30 minutes.
let openSession = '';

export function trackSession(id) { openSession = id || ''; }

/** The session completed or was closed by the server: nothing to release. */
export function forgetSession(id) { if (!id || openSession === id) openSession = ''; }

/** Releases the open session's holds, if any. */
export function releaseSession({ keepalive = false } = {}) {
  const id = openSession;
  openSession = '';
  if (!id) return Promise.resolve();
  return api.abortCardPayment(id, { keepalive }).catch(() => { /* janitor */ });
}

window.addEventListener('pagehide', () => { releaseSession({ keepalive: true }); });
