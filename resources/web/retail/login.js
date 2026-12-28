/* Retail sign-in. There is no session yet, so the language is the one this
   browser last chose (localStorage), else the browser's own. */

import { t, setLang, preferredLang, storeLang, applyI18n, currentLang } from './i18n.js';
import { api, esc, errorHTML, langSwitchHTML, busy } from './core.js';

const form = document.getElementById('login-form');
const errBox = document.getElementById('login-error');
const langSlot = document.getElementById('lang-slot');

// Only a same-origin path is honoured as ?next=, never an absolute URL.
let next = new URLSearchParams(location.search).get('next') || '/';
if (!/^\/(?!\/)/.test(next)) next = '/';

function paint() {
  applyI18n();
  document.title = `${t('login.title')} · ${t('app.title')}`;
  langSlot.innerHTML = langSwitchHTML(currentLang());
}

langSlot.addEventListener('click', async (e) => {
  const btn = e.target.closest('.r-lang-btn');
  if (!btn) return;
  storeLang(btn.dataset.lang);
  await setLang(btn.dataset.lang);
  paint();
});

form.addEventListener('submit', async (e) => {
  e.preventDefault();
  errBox.innerHTML = '';
  const email = form.elements.email.value.trim();
  const password = form.elements.password.value;
  if (!email || !password) {
    errBox.innerHTML = alertHTML(t('login.missing'));
    (email ? form.elements.password : form.elements.email).focus();
    return;
  }
  try {
    await busy(document.getElementById('login-submit'), () => api.login(email, password));
    location.replace(next);
  } catch (err) {
    // A wrong password is a 401 whose friendly reading is "not accepted".
    errBox.innerHTML = err.status === 401
      ? alertHTML(t('login.failed'))
      : errorHTML(err);
    form.elements.password.value = '';
    form.elements.password.focus();
  }
});

function alertHTML(text) {
  return `<div class="r-alert r-alert--danger" role="alert"><strong>${esc(text)}</strong></div>`;
}

await setLang(preferredLang());
paint();
form.elements.email.focus();
