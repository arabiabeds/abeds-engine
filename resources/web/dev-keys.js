/* ============================================================================
   ArabiaBeds partner portal — /dev/keys, the signed-in account's API keys
   ----------------------------------------------------------------------------
   Plain script, no modules, no dependencies (like dev.js). Reads
   GET /dev/api/keys and renders each key with copy buttons, then fills the
   first-call snippet with the test key. Every value is set through
   textContent or an attribute, never through markup, so nothing the server
   returns is ever parsed as HTML. The drawer, copy and toast behaviour is
   dev.js's, which this page loads beside it.
   ========================================================================== */

(function () {
  'use strict';

  function $(sel, root) { return (root || document).querySelector(sel); }

  function el(tag, cls, text) {
    var node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function icon(name, size) {
    var ns = 'http://www.w3.org/2000/svg';
    var svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('class', 'ab-i' + (size ? ' ab-i--' + size : ''));
    svg.setAttribute('aria-hidden', 'true');
    var use = document.createElementNS(ns, 'use');
    use.setAttribute('href', '#i-' + name);
    svg.appendChild(use);
    return svg;
  }

  function copyButton(value, label) {
    var b = el('button', 'ab-btn ab-btn--outline ab-btn--sm');
    b.type = 'button';
    b.setAttribute('data-copy-value', value);
    b.setAttribute('aria-label', 'Copy ' + label);
    b.appendChild(icon('copy', 'sm'));
    var span = el('span', '', 'Copy');
    span.setAttribute('data-copy-label', '');
    b.appendChild(span);
    return b;
  }

  function row(label, value, copyLabel) {
    var r = el('div', 'ab-kv-row');
    r.appendChild(el('span', 'ab-kv-k', label));
    var v = el('span', 'dev-creds-val');
    v.appendChild(el('code', 'dev-code-inline ab-num', value));
    if (copyLabel) v.appendChild(copyButton(value, copyLabel));
    r.appendChild(v);
    return r;
  }

  function renderKey(k) {
    var panel = el('div', 'ab-panel dev-creds');
    var head = el('div', 'ab-spread dev-creds-head');
    head.appendChild(el('span', 'ab-eyebrow', k.mode === 'live' ? 'Live credential' : 'Test credential'));
    var badge = el('span', 'ab-badge ' + (k.mode === 'live' ? 'ab-badge--brand' : 'ab-badge--info'));
    badge.appendChild(icon('shield'));
    badge.appendChild(document.createTextNode('Mode: ' + k.mode));
    head.appendChild(badge);
    panel.appendChild(head);
    var kv = el('div', 'ab-kv dev-creds-kv');
    kv.appendChild(row('API key', k.api_key, 'API key'));
    kv.appendChild(row('API secret', k.api_secret, 'API secret'));
    kv.appendChild(row('Issued', (k.created_at || '').slice(0, 10)));
    panel.appendChild(kv);
    panel.appendChild(el('p', 'ab-caption dev-creds-foot', k.mode === 'live'
      ? 'Live: bookings are real and are charged.'
      : 'Test: real availability, simulated bookings. Nothing is booked or charged.'));
    return panel;
  }

  function firstCall(base, k) {
    return 'API_KEY=' + k.api_key + '\n' +
      'API_SECRET=' + k.api_secret + '\n' +
      'TS=$(date -u +%s)\n' +
      'SIG=$(printf \'%s\' "$API_KEY$API_SECRET$TS" | sha512sum | cut -d\' \' -f1)\n\n' +
      'curl -s ' + base + '/client/v1/stats \\\n' +
      '  -H "Authorization: ABEDS apikey=$API_KEY,signature=$SIG,timestamp=$TS"\n\n' +
      '# or request an access token and send that\n' +
      'ACCESS_TOKEN=$(curl -s ' + base + '/client/v1/oauth/token \\\n' +
      '  -u "$API_KEY:$API_SECRET" -d grant_type=client_credentials \\\n' +
      '  | sed \'s/.*"access_token":"\\([^"]*\\)".*/\\1/\')\n\n' +
      'curl -s ' + base + '/client/v1/stats \\\n' +
      '  -H "Authorization: Bearer $ACCESS_TOKEN"';
  }

  function setStatus(kind, text) {
    var box = $('#keys-status');
    if (!box) return;
    if (!text) { box.hidden = true; return; }
    box.hidden = false;
    box.className = 'ab-alert' + (kind ? ' ab-alert--' + kind : '');
    box.textContent = '';
    box.appendChild(icon(kind === 'danger' ? 'alert-triangle' : 'info', 'md'));
    box.appendChild(el('span', '', text));
  }

  function load() {
    fetch('/dev/api/keys', { headers: { Accept: 'application/json' }, credentials: 'same-origin' })
      .then(function (res) {
        if (res.status === 401) { window.location.href = '/login?next=%2Fdev%2Fkeys'; return null; }
        return res.json().then(function (body) { return { ok: res.ok, body: body }; });
      })
      .then(function (out) {
        if (!out) return;
        if (!out.ok) {
          setStatus('danger', (out.body && out.body.error && out.body.error.message) || 'Your keys could not be loaded.');
          return;
        }
        var keys = (out.body && out.body.keys) || [];
        var base = (out.body && out.body.base_url) || window.location.origin;
        var list = $('#keys-list');
        list.textContent = '';
        if (!keys.length) {
          setStatus('', 'No API key has been issued to this account. API keys are issued to developer accounts; ' +
            'ask your ArabiaBeds contact for one.');
        } else {
          setStatus('', '');
          keys.forEach(function (k) { list.appendChild(renderKey(k)); });
        }
        var test = keys.filter(function (k) { return k.mode === 'test'; })[0] || keys[0];
        var pre = $('#code-first-call');
        if (pre) pre.textContent = test ? firstCall(base, test) : 'Issue a key first.';
      })
      .catch(function () { setStatus('danger', 'Your keys could not be loaded. Check your connection and reload.'); });
  }

  function loadAccount() {
    fetch('/portal/me', { headers: { Accept: 'application/json' }, credentials: 'same-origin' })
      .then(function (res) { return res.ok ? res.json() : null; })
      .then(function (me) {
        if (!me || !me.username) return;
        var name = $('#account-name');
        var initial = $('#account-initial');
        if (name) name.textContent = me.username;
        if (initial) initial.textContent = me.username.charAt(0).toUpperCase();
      })
      .catch(function () {});
  }

  function boot() {
    load();
    loadAccount();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
}());
