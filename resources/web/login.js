/* Login page script — no framework, no build step.
   The form works without JavaScript as a plain POST; with JavaScript it posts JSON so
   the server error can be shown inline instead of losing the typed username. */
(function () {
  var sprite = document.createElement('div');
  sprite.hidden = true;
  document.body.prepend(sprite);
  // Versioned sprite URL from the server-filled manifest meta tag (see
  // internal/server/assets.go); a missing tag falls back to the bare path.
  var man = document.querySelector('meta[name="ab-asset-manifest"]');
  var hit = /(?:^|\s)\/icons\.svg=(\w+)/.exec((man && man.getAttribute('content')) || '');
  fetch(hit ? '/icons.svg?v=' + hit[1] : '/icons.svg')
    .then(function (r) { return r.text(); })
    .then(function (t) { sprite.innerHTML = t; })
    .catch(function () {});

  var form = document.getElementById('login-form');
  var errBox = document.getElementById('login-error');
  var submit = document.getElementById('login-submit');
  var params = new URLSearchParams(location.search);

  // Honour ?next= — but only same-origin paths, never an absolute URL.
  var next = params.get('next') || '/';
  if (!/^\/(?!\/)/.test(next)) next = '/';
  document.getElementById('login-next').value = next;

  function showError(message) {
    errBox.hidden = false;
    errBox.className = 'ab-alert ab-alert--danger';
    errBox.setAttribute('role', 'alert');
    errBox.innerHTML =
      '<svg class="ab-i ab-i--md" aria-hidden="true"><use href="#i-alert-triangle"></use></svg>' +
      '<span><strong class="ab-alert-title">Sign-in failed</strong>' +
      String(message).replace(/[&<>"]/g, function (c) {
        return ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c];
      }) + '</span>';
  }

  if (params.get('error')) showError(params.get('error'));
  if (params.get('next') && !params.get('error')) {
    errBox.hidden = false;
    errBox.className = 'ab-alert';
    errBox.innerHTML =
      '<svg class="ab-i ab-i--md" aria-hidden="true"><use href="#i-info"></use></svg>' +
      '<span>Sign in to continue to <span class="ab-mono">' +
      next.replace(/[&<>"]/g, '') + '</span>.</span>';
  }

  form.addEventListener('submit', function (e) {
    e.preventDefault();
    var username = form.username.value.trim();
    var password = form.password.value;
    if (!username || !password) {
      showError('Enter both a username and a password.');
      return;
    }
    errBox.hidden = true;
    submit.disabled = true;
    submit.querySelector('span').textContent = 'Signing in…';

    fetch('/portal/login', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json', 'Accept': 'application/json' },
      body: JSON.stringify({ username: username, password: password })
    }).then(function (res) {
      return res.json().catch(function () { return {}; }).then(function (body) {
        return { ok: res.ok, status: res.status, body: body };
      });
    }).then(function (r) {
      if (r.ok && (r.body.ok === true || r.body.ok === undefined)) {
        if (r.body.can_switch_organization) {
          location.replace('/admin/organizations');
        } else {
          location.replace(next === '/' ? '/admin' : next);
        }
        return;
      }
      var msg = (r.body && r.body.error && r.body.error.message) ||
        (r.status === 503
          ? 'The portal has no accounts configured. Ask an administrator to set PORTAL_USERS.'
          : 'That username and password combination was not accepted.');
      showError(msg);
      submit.disabled = false;
      submit.querySelector('span').textContent = 'Sign in';
      form.password.value = '';
      form.password.focus();
    }).catch(function () {
      showError('The portal did not respond. Check your connection and try again.');
      submit.disabled = false;
      submit.querySelector('span').textContent = 'Sign in';
    });
  });

  document.getElementById('username').focus();
})();
