/* ============================================================================
   log/app.js: the session log host's entry point
   ----------------------------------------------------------------------------
   SESSION_LOG_HOST serves the portal's sessions screen on its own host
   (internal/server/session_log_host.go). This file is the whole shell: it
   inlines the icon sprite, names the signed-in account and routes the two
   session log paths to pages-sessions.js, unchanged. The paths are the
   portal's own (/admin/sessions, /admin/sessions/:id), so every link the
   screen renders works here as it does in the portal.

   The server only serves this shell to an operator portal session, so there
   is no screen entitlement check here (the portal's guarded() wrapper).
   ========================================================================== */

import { api, loadSprite, initCopyDelegation } from '../core.js';
import { addRoute, startRouter } from '../router.js';
import { pageAdminSessions, pageAdminSessionDetail } from '../pages-sessions.js';

addRoute('admin-sessions', /^\/admin\/sessions$/, pageAdminSessions, { title: 'Session log' });
addRoute('admin-session-detail', /^\/admin\/sessions\/([^/]+)$/, pageAdminSessionDetail, { title: 'Session' });

/** Name the signed-in account in the top bar; textContent, never markup. */
async function showAccount() {
  try {
    const me = await api.me();
    const el = document.getElementById('ab-account-name');
    if (el && me && me.username) el.textContent = me.username;
  } catch (err) {
    // A 401 already redirected to /login (core.js); anything else only
    // leaves the name blank.
    console.warn('session lookup failed', err);
  }
}

async function boot() {
  await loadSprite();
  initCopyDelegation();
  showAccount();
  await startRouter({
    after: (hit) => {
      const title = hit && hit.route.meta.title ? hit.route.meta.title : 'Session log';
      document.title = `${title} - arabiabeds`;
    },
  });
}

boot();
