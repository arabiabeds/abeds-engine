/* Profile: the signed-in user's own name, language and password. Role and
   agency are shown but not editable -- another admin changes a role. */

import { t } from './i18n.js';
import {
  api, esc, icon, fmtDateTime, roleName, showFormError, clearFormError, checkPassword, localError, busy, toast,
} from './core.js';

export async function render(ctx) {
  const { me } = ctx;
  const override = me.user.language_override || '';
  const langOpts = [['', t('lang.agencyDefaultNamed', { lang: t('lang.' + me.agency.default_language) })],
    ['en', t('lang.en')], ['tr', t('lang.tr')]]
    .map(([v, l]) => `<option value="${v}"${v === override ? ' selected' : ''}>${esc(l)}</option>`).join('');

  ctx.main.innerHTML = `<section class="r-page r-page--narrow">
    <header class="r-page-head"><div>
      <h1>${esc(t('profile.title'))}</h1>
      <p class="r-muted">${esc(t('profile.intro'))}</p>
    </div></header>

    <form class="r-card r-form" id="profile-form" novalidate>
      <h2 class="r-card-title">${icon('user')}<span>${esc(t('profile.details'))}</span></h2>
      <div data-error></div>
      <div class="r-field"><label for="p-name">${esc(t('users.fullName'))}</label>
        <input class="r-input" id="p-name" name="full_name" required maxlength="200" value="${esc(me.user.full_name)}" autocomplete="name"></div>
      <div class="r-field"><label for="p-email">${esc(t('users.email'))}</label>
        <input class="r-input" id="p-email" value="${esc(me.user.email)}" readonly>
        <p class="r-hint">${esc(t('profile.emailFixed'))}</p></div>
      <dl class="r-meta r-meta--block">
        <div><dt>${esc(t('users.role'))}</dt><dd>${esc(roleName(me.user.role))}</dd></div>
        <div><dt>${esc(t('users.agency'))}</dt><dd>${esc(me.agency.name)}</dd></div>
        <div><dt>${esc(t('users.lastLogin'))}</dt><dd class="r-num">${me.user.last_login_at ? esc(fmtDateTime(me.user.last_login_at)) : esc(t('users.never'))}</dd></div>
      </dl>
      <div class="r-field"><label for="p-lang">${esc(t('users.language'))}</label>
        <select class="r-input" id="p-lang" name="language">${langOpts}</select>
        <p class="r-hint">${esc(t('profile.languageHint'))}</p></div>
      <div class="r-form-actions">
        <button type="submit" class="r-btn r-btn--accent">${icon('save')}<span>${esc(t('common.save'))}</span></button>
      </div>
    </form>

    <form class="r-card r-form" id="password-form" novalidate>
      <h2 class="r-card-title">${icon('lock')}<span>${esc(t('profile.passwordTitle'))}</span></h2>
      <div data-error></div>
      <div class="r-field"><label for="p-current">${esc(t('password.current'))}</label>
        <input class="r-input" id="p-current" name="current_password" type="password" required autocomplete="current-password"></div>
      <div class="r-field"><label for="p-new">${esc(t('password.new'))}</label>
        <input class="r-input" id="p-new" name="new_password" type="password" required autocomplete="new-password">
        <p class="r-hint">${esc(t('password.rule'))}</p></div>
      <div class="r-field"><label for="p-confirm">${esc(t('password.confirm'))}</label>
        <input class="r-input" id="p-confirm" name="confirm" type="password" required autocomplete="new-password"></div>
      <div class="r-form-actions">
        <button type="submit" class="r-btn r-btn--outline">${icon('key')}<span>${esc(t('profile.changePassword'))}</span></button>
      </div>
    </form>
  </section>`;

  const pf = ctx.main.querySelector('#profile-form');
  pf.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(pf);
    const full_name = pf.elements.full_name.value.trim();
    if (!full_name) return showFormError(pf, localError('users.nameRequired', 'full_name'));
    try {
      const next = await busy(pf.querySelector('[type=submit]'), () =>
        api.updateMe({ full_name, language: pf.elements.language.value }));
      await ctx.setMe(next); // re-renders in the (possibly) new language
      toast(t('common.saved'));
    } catch (err) { showFormError(pf, err); }
  });

  const pw = ctx.main.querySelector('#password-form');
  pw.addEventListener('submit', async (e) => {
    e.preventDefault();
    clearFormError(pw);
    const cur = pw.elements.current_password.value;
    const nxt = pw.elements.new_password.value;
    if (!cur) return showFormError(pw, localError('password.currentRequired', 'current_password'));
    const perr = checkPassword(nxt, pw.elements.confirm.value, 'new_password');
    if (perr) return showFormError(pw, perr);
    try {
      await busy(pw.querySelector('[type=submit]'), () => api.changePassword(cur, nxt));
      pw.reset();
      toast(t('profile.passwordChanged'));
    } catch (err) { showFormError(pw, err); }
  });
}
