/* Retail i18n: two flat JSON dictionaries (i18n/en.json, i18n/tr.json) with
   identical key sets -- TestRetailWebDictionariesMatch pins that. Every string
   a user reads comes through t(); a key missing from the active dictionary
   falls back to English, then to the key itself, so a gap is visible rather
   than blank. */

export const LANGS = ['en', 'tr'];
const LOCALES = { en: 'en-GB', tr: 'tr-TR' };
const STORE_KEY = 'retail.lang';

const dicts = {};
let lang = 'en';

async function fetchDict(code) {
  if (dicts[code]) return dicts[code];
  const res = await fetch(`/retail/i18n/${code}.json`, { credentials: 'same-origin' });
  if (!res.ok) throw new Error(`dictionary ${code}: HTTP ${res.status}`);
  dicts[code] = await res.json();
  return dicts[code];
}

/** Loads (once) and activates a language; sets <html lang>. */
export async function setLang(code) {
  const next = LANGS.includes(code) ? code : 'en';
  try {
    // English is the fallback and must always be present; both dictionaries
    // are fetched at once rather than one after the other.
    await Promise.all(next === 'en' ? [fetchDict('en')] : [fetchDict('en'), fetchDict(next)]);
    lang = next;
  } catch (e) {
    // An unreachable dictionary must not leave the page blank: keep whatever
    // was active (or English, if that loaded).
    if (!dicts[lang]) lang = dicts.en ? 'en' : lang;
  }
  document.documentElement.lang = lang;
  return lang;
}

export function currentLang() { return lang; }

/** The Intl locale for numbers. Dates never use it -- see core.js fmtDate. */
export function locale() { return LOCALES[lang] || LOCALES.en; }

/** t('home.welcome', {name: 'Ada'}) -- "{name}" placeholders are replaced verbatim;
    the caller still esc()s the result before it reaches innerHTML. */
export function t(key, params) {
  let s = (dicts[lang] && dicts[lang][key]) ?? (dicts.en && dicts.en[key]) ?? key;
  if (params) s = s.replace(/\{(\w+)\}/g, (m, k) => (k in params ? String(params[k]) : m));
  return s;
}

/** Fills every [data-i18n] element's text (and [data-i18n-placeholder] /
    [data-i18n-aria] attributes) under root: the static login page uses it. */
export function applyI18n(root = document) {
  root.querySelectorAll('[data-i18n]').forEach((el) => { el.textContent = t(el.dataset.i18n); });
  root.querySelectorAll('[data-i18n-placeholder]').forEach((el) => {
    el.setAttribute('placeholder', t(el.dataset.i18nPlaceholder));
  });
  root.querySelectorAll('[data-i18n-aria]').forEach((el) => {
    el.setAttribute('aria-label', t(el.dataset.i18nAria));
  });
}

/** The language a signed-out visitor sees: the last one chosen on this
    browser, else Turkish for a Turkish browser, else English. */
export function preferredLang() {
  const stored = storedLang();
  if (stored) return stored;
  const nav = (navigator.language || '').toLowerCase();
  return nav.startsWith('tr') ? 'tr' : 'en';
}

export function storedLang() {
  try {
    const v = localStorage.getItem(STORE_KEY);
    return LANGS.includes(v) ? v : '';
  } catch { return ''; }
}

export function storeLang(code) {
  try { localStorage.setItem(STORE_KEY, code); } catch { /* storage blocked: harmless */ }
}
