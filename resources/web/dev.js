/* ============================================================================
   arabiabeds partner portal — /dev developer documentation behaviour
   ----------------------------------------------------------------------------
   Plain script, no modules, no dependencies. Five jobs:
     01  navigation drawer
     02  JSON syntax highlighting
     03  copy to clipboard (with a textarea fallback) + live announcements
     04  language tabs (ARIA tabs pattern, arrow keys, roving tabindex)
     05  table of contents: breakpoint behaviour, sub-item collapse, scroll-spy
   No alert/confirm/prompt anywhere; feedback goes through an aria-live region
   and a toast.
   ========================================================================== */

(function () {
  'use strict';

  var DESKTOP = '(min-width: 1000px)';

  function $(sel, root) { return (root || document).querySelector(sel); }
  function $$(sel, root) { return Array.prototype.slice.call((root || document).querySelectorAll(sel)); }

  // Runs fn at most once per frame, however often the returned handler fires.
  function oncePerFrame(fn) {
    var queued = false;
    return function () {
      if (queued) return;
      queued = true;
      window.requestAnimationFrame(function () { queued = false; fn(); });
    };
  }

  /* ========================================================================
     01  Navigation drawer
     ====================================================================== */

  function initRail() {
    var rail = $('#rail');
    var scrim = $('#scrim');
    var openBtn = $('#rail-open');
    var closeBtn = $('#rail-close');
    if (!rail || !openBtn) return;

    var main = $('.ab-main');

    function open() {
      rail.classList.add('is-open');
      if (scrim) scrim.classList.add('is-open');
      openBtn.setAttribute('aria-expanded', 'true');
      // The drawer overlays the documentation at every width, so the page
      // behind it stops scrolling and stops taking focus while it is open.
      document.body.style.overflow = 'hidden';
      if (main) main.inert = true;
      var first = rail.querySelector('.ab-nav-link');
      if (first) first.focus();
    }

    function close(returnFocus) {
      rail.classList.remove('is-open');
      if (scrim) scrim.classList.remove('is-open');
      openBtn.setAttribute('aria-expanded', 'false');
      document.body.style.overflow = '';
      if (main) main.inert = false;
      if (returnFocus) openBtn.focus();
    }

    openBtn.addEventListener('click', function () {
      if (rail.classList.contains('is-open')) close(true); else open();
    });
    if (closeBtn) closeBtn.addEventListener('click', function () { close(true); });
    if (scrim) scrim.addEventListener('click', function () { close(true); });
    document.addEventListener('keydown', function (ev) {
      if (ev.key === 'Escape' && rail.classList.contains('is-open')) {
        ev.stopPropagation();
        close(true);
      }
    });
    // Following a link inside the sheet should not leave it open behind the page.
    $$('.ab-nav-link', rail).forEach(function (link) {
      link.addEventListener('click', function () { close(false); });
    });
  }

  /* ------------------------------------------------------------------------
     The drawer here duplicates the portal's nav, so it has to answer to the
     same entitlements: GET /portal/me lists the screens this session may open
     (auth.PortalScreens), and a link the server did not list is dropped. Kept
     in step with web/app.js's applyNavEntitlements deliberately — a Suppliers
     link that survives on /dev while the portal hides it is the same defect
     one page later.

     Quiet, and it leaves the drawer alone when /portal/me cannot be read: this
     page is documentation, so emptying its whole nav on a hiccup would look
     broken for nothing. Unlike app.js there is no screen to fail closed here —
     every link points somewhere that applies the entitlement itself (the portal
     renders a refusal card, the server answers 403 or 404). Nothing is logged
     either: the e2e suite fails a page that puts an error in the console.
     ---------------------------------------------------------------------- */

  function applyNavEntitlements(screens) {
    $$('.ab-nav-link[data-screen]').forEach(function (a) {
      if (screens.indexOf(a.getAttribute('data-screen')) === -1) a.remove();
    });
    $$('details.ab-nav-sub').forEach(function (d) {
      if (!$('.ab-nav-link', d)) d.remove();
    });
    $$('.ab-nav-group').forEach(function (group) {
      if (!$('.ab-nav-link', group)) group.remove();
    });
  }

  function initEntitlements() {
    if (!window.fetch) return;
    fetch('/portal/me', { headers: { Accept: 'application/json' }, credentials: 'same-origin' })
      .then(function (res) { return res.ok ? res.json() : null; })
      .then(function (me) {
        if (me && Array.isArray(me.screens)) {
          applyNavEntitlements(me.screens);
          if (me.screens.indexOf('dev-keys') !== -1) personaliseCredentials();
        }
      })
      .catch(function () { /* drawer left as authored; see above */ });
  }

  /* ------------------------------------------------------------------------
     A developer account has its own test key (GET /dev/api/keys). Every
     example on this page is written with the public sandbox credential, so
     the two literals are swapped for the account's own, in text nodes and in
     copy-button values, everywhere except inside [data-fixed-example]: the
     worked signature example's precomputed digest is only right for the
     sandbox key. Text nodes only, so the JSON highlighting survives and no
     server value is ever parsed as markup.
     ---------------------------------------------------------------------- */

  var SANDBOX_KEY = 'abeds_test_pk_7f3c1d29';
  var SANDBOX_SECRET = 'abeds_test_sk_2b9e5a41c6d8';

  function fixedExample(node) {
    var e = node.nodeType === 1 ? node : node.parentNode;
    return !!(e && e.closest && e.closest('[data-fixed-example]'));
  }

  function swapCredentials(key, secret) {
    var walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, null);
    var nodes = [];
    while (walker.nextNode()) nodes.push(walker.currentNode);
    nodes.forEach(function (n) {
      var t = n.nodeValue;
      if (t.indexOf(SANDBOX_KEY) === -1 && t.indexOf(SANDBOX_SECRET) === -1) return;
      if (fixedExample(n)) return;
      n.nodeValue = t.split(SANDBOX_KEY).join(key).split(SANDBOX_SECRET).join(secret);
    });
    $$('[data-copy-value]').forEach(function (b) {
      if (fixedExample(b)) return;
      var v = b.getAttribute('data-copy-value');
      b.setAttribute('data-copy-value', v.split(SANDBOX_KEY).join(key).split(SANDBOX_SECRET).join(secret));
    });
  }

  function personaliseCredentials() {
    fetch('/dev/api/keys', { headers: { Accept: 'application/json' }, credentials: 'same-origin' })
      .then(function (res) { return res.ok ? res.json() : null; })
      .then(function (body) {
        var keys = (body && body.keys) || [];
        var test = keys.filter(function (k) { return k.mode === 'test'; })[0];
        if (!test) return;
        swapCredentials(test.api_key, test.api_secret);
        var label = $('#creds-label');
        if (label) label.textContent = 'Your test credential';
        var foot = $('#creds-foot');
        if (foot) {
          foot.textContent = 'This is your own test key, filled into every example on this page. ' +
            'Manage it under API keys. Keep the secret on your server.';
        }
      })
      .catch(function () { /* the page keeps the public sandbox credential */ });
  }

  /* ========================================================================
     02  JSON syntax highlighting
     ====================================================================== */

  var JSON_TOKENS = /("(?:\\.|[^"\\])*")(\s*:)?|\b(true|false)\b|\b(null)\b|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)|([{}\[\],:])/g;

  function escapeHtml(text) {
    return text
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;');
  }

  function highlightJson(block) {
    var source = block.textContent;
    var html = escapeHtml(source).replace(JSON_TOKENS, function (match, str, colon, bool, nul, num, punc) {
      if (str) {
        if (colon) {
          return '<span class="j-key">' + str + '</span><span class="j-punc">' + colon + '</span>';
        }
        return '<span class="j-str">' + str + '</span>';
      }
      if (bool) return '<span class="j-bool">' + bool + '</span>';
      if (nul) return '<span class="j-null">' + nul + '</span>';
      if (num) return '<span class="j-num">' + num + '</span>';
      if (punc) return '<span class="j-punc">' + punc + '</span>';
      return match;
    });
    block.innerHTML = html;
  }

  function initJson() {
    $$('pre.ab-json[data-lang="json"]').forEach(highlightJson);
  }

  /* ========================================================================
     03  Copy to clipboard
     ====================================================================== */

  var live = null;
  var toastHost = null;

  function announce(message) {
    if (!live) live = $('#dev-live');
    if (live) {
      live.textContent = '';
      // Re-setting after a tick makes repeat announcements audible.
      window.setTimeout(function () { live.textContent = message; }, 30);
    }
  }

  function toast(message) {
    if (!toastHost) toastHost = $('#toasts');
    if (!toastHost) return;
    var el = document.createElement('div');
    el.className = 'ab-toast ab-toast--success';
    el.innerHTML = '<svg class="ab-i ab-i--md" aria-hidden="true"><use href="#i-check-circle"/></svg>';
    var text = document.createElement('span');
    text.textContent = message;
    el.appendChild(text);
    toastHost.appendChild(el);
    window.setTimeout(function () {
      if (el.parentNode) el.parentNode.removeChild(el);
    }, 2400);
  }

  function legacyCopy(text) {
    var area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', 'readonly');
    area.style.position = 'fixed';
    area.style.top = '0';
    area.style.left = '-9999px';
    document.body.appendChild(area);
    area.select();
    var ok = false;
    try { ok = document.execCommand('copy'); } catch (err) { ok = false; }
    document.body.removeChild(area);
    return ok;
  }

  function copyText(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      return navigator.clipboard.writeText(text).then(function () { return true; },
        function () { return legacyCopy(text); });
    }
    return Promise.resolve(legacyCopy(text));
  }

  function flashButton(button, ok) {
    var label = button.querySelector('[data-copy-label]');
    var original = button.getAttribute('data-copy-original');
    if (label && original === null) {
      button.setAttribute('data-copy-original', label.textContent);
      original = label.textContent;
    }
    if (label) label.textContent = ok ? 'Copied' : 'Press Ctrl+C';
    if (ok) button.setAttribute('data-copied', 'true');
    window.setTimeout(function () {
      if (label) label.textContent = original;
      button.removeAttribute('data-copied');
    }, 1600);
  }

  function initCopy() {
    document.addEventListener('click', function (ev) {
      var button = ev.target.closest ? ev.target.closest('[data-copy-from],[data-copy-value]') : null;
      if (!button) return;
      ev.preventDefault();

      var text = button.getAttribute('data-copy-value');
      if (text === null) {
        var source = $(button.getAttribute('data-copy-from'));
        text = source ? source.textContent : '';
      }
      if (!text) return;

      var what = button.getAttribute('aria-label') || 'Content';
      copyText(text).then(function (ok) {
        flashButton(button, ok);
        if (ok) {
          announce(what.replace(/^Copy the /, '').replace(/^Copy /, '') + ' copied to clipboard');
          toast('Copied to clipboard');
        } else {
          announce('Copying failed. Select the text and copy it manually.');
        }
      });
    });
  }

  /* ------------------------------------------------------------------------
     A listing that scrolls has to be reachable without a pointer. Only those
     that overflow become a tab stop, named after their own title bar.
     ---------------------------------------------------------------------- */

  function markScrollers() {
    $$('.dev-codeblock > pre').forEach(function (pre) {
      var scrolls = pre.scrollWidth > pre.clientWidth || pre.scrollHeight > pre.clientHeight;
      if (!scrolls) {
        pre.removeAttribute('tabindex');
        pre.removeAttribute('role');
        pre.removeAttribute('aria-label');
        return;
      }
      var title = $('.ab-codebar > span', pre.parentNode);
      pre.setAttribute('tabindex', '0');
      pre.setAttribute('role', 'group');
      pre.setAttribute('aria-label', title ? title.textContent : 'Code example');
    });
  }

  function initScrollers() {
    markScrollers();
    window.addEventListener('resize', oncePerFrame(markScrollers));
  }

  /* ========================================================================
     04  Language tabs
     ====================================================================== */

  function initTabs() {
    $$('[data-tabs]').forEach(function (group) {
      var tabs = $$('[role="tab"]', group);
      if (!tabs.length) return;

      function select(index, focus) {
        tabs.forEach(function (tab, i) {
          var on = i === index;
          tab.setAttribute('aria-selected', on ? 'true' : 'false');
          tab.setAttribute('tabindex', on ? '0' : '-1');
          tab.classList.toggle('is-active', on);
          var panel = document.getElementById(tab.getAttribute('aria-controls'));
          if (panel) panel.hidden = !on;
        });
        if (focus) tabs[index].focus();
        markScrollers();
      }

      tabs.forEach(function (tab, i) {
        tab.addEventListener('click', function () { select(i, false); });
        tab.addEventListener('keydown', function (ev) {
          var next = null;
          if (ev.key === 'ArrowRight' || ev.key === 'ArrowDown') next = (i + 1) % tabs.length;
          else if (ev.key === 'ArrowLeft' || ev.key === 'ArrowUp') next = (i - 1 + tabs.length) % tabs.length;
          else if (ev.key === 'Home') next = 0;
          else if (ev.key === 'End') next = tabs.length - 1;
          if (next === null) return;
          ev.preventDefault();
          select(next, true);
        });
      });
    });
  }

  /* ========================================================================
     05  Table of contents
     ====================================================================== */

  function initToc() {
    var toc = $('#toc');
    if (!toc) return;

    var rail = toc.closest('.dev-rail');
    var summary = $('.dev-toc-summary', toc);
    var now = $('#toc-now');
    var links = $$('.dev-toc-nav a[href^="#"]', toc);
    var toggles = $$('.dev-toc-toggle', toc);

    /* --- collapsed sub-lists ------------------------------------------- */
    function setExpanded(toggle, expanded) {
      var list = document.getElementById(toggle.getAttribute('aria-controls'));
      toggle.setAttribute('aria-expanded', expanded ? 'true' : 'false');
      if (list) list.hidden = !expanded;
      var hint = toggle.querySelector('.ab-visually-hidden');
      if (hint) hint.textContent = expanded ? 'Hide endpoint groups' : 'Show endpoint groups';
    }

    toggles.forEach(function (toggle) {
      toggle.addEventListener('click', function () {
        setExpanded(toggle, toggle.getAttribute('aria-expanded') !== 'true');
      });
    });

    function revealSubOf(link) {
      var list = link.closest('.dev-toc-sub');
      if (!list) return;
      var toggle = toc.querySelector('[aria-controls="' + list.id + '"]');
      if (toggle && toggle.getAttribute('aria-expanded') !== 'true') setExpanded(toggle, true);
    }

    /* --- desktop keeps the TOC open, mobile collapses it --------------- */
    var mq = window.matchMedia(DESKTOP);
    function applyBreakpoint() {
      if (mq.matches) {
        toc.open = true;
      } else if (!toc.dataset.userOpened) {
        toc.open = false;
      }
    }
    toc.addEventListener('toggle', function () {
      if (!mq.matches && toc.open) toc.dataset.userOpened = '1';
    });
    if (mq.addEventListener) mq.addEventListener('change', applyBreakpoint);
    else if (mq.addListener) mq.addListener(applyBreakpoint);
    applyBreakpoint();

    /* --- scroll-spy ---------------------------------------------------- */
    var targets = links.map(function (link) {
      return document.getElementById(decodeURIComponent(link.getAttribute('href').slice(1)));
    });

    var currentId = null;

    function markCurrent(id) {
      if (id === currentId) return;
      currentId = id;
      links.forEach(function (link) {
        var on = link.getAttribute('href') === '#' + id;
        if (on) {
          link.setAttribute('aria-current', 'true');
          revealSubOf(link);
          if (now) now.textContent = link.textContent;
          if (mq.matches) keepInRail(link);
        } else {
          link.removeAttribute('aria-current');
        }
      });
    }

    // On a short window the rail scrolls by itself; the marked entry stays in
    // view. Only the rail moves, never the page.
    function keepInRail(link) {
      if (!rail) return;
      var box = rail.getBoundingClientRect();
      var row = link.getBoundingClientRect();
      if (row.top < box.top) rail.scrollTop -= box.top - row.top;
      else if (row.bottom > box.bottom) rail.scrollTop += row.bottom - box.bottom;
    }

    // The section being read is the last one whose heading has reached the
    // place an anchor jump puts it. At the very end of the page it is the last
    // section, which is too short to ever get there.
    function sectionInView() {
      var root = document.documentElement;
      if (window.scrollY > 0 && window.scrollY + window.innerHeight >= root.scrollHeight - 2) {
        return targets[targets.length - 1];
      }
      var found = targets[0];
      targets.forEach(function (node) {
        if (!node) return;
        var line = parseFloat(window.getComputedStyle(node).scrollMarginTop) + 8;
        if (node.getBoundingClientRect().top <= line) found = node;
      });
      return found;
    }

    var spy = oncePerFrame(function () {
      var node = sectionInView();
      if (node) markCurrent(node.id);
    });
    window.addEventListener('scroll', spy, { passive: true });
    window.addEventListener('resize', spy);

    /* --- below the desktop breakpoint the list is a dropdown ----------- */
    document.addEventListener('click', function (ev) {
      if (!mq.matches && toc.open && !toc.contains(ev.target)) toc.open = false;
    });
    toc.addEventListener('keydown', function (ev) {
      if (ev.key !== 'Escape' || mq.matches || !toc.open) return;
      toc.open = false;
      if (summary) summary.focus();
    });

    links.forEach(function (link) {
      link.addEventListener('click', function () {
        markCurrent(link.getAttribute('href').slice(1));
        if (!mq.matches) toc.open = false;
      });
    });

    /* --- deep links land correctly on a cold load ---------------------- */
    if (window.location.hash.length > 1) {
      var id = decodeURIComponent(window.location.hash.slice(1));
      var target = document.getElementById(id);
      if (target) {
        // Highlighting and the TOC breakpoint both change layout height, so
        // re-align after the first paint instead of trusting the initial jump.
        window.requestAnimationFrame(function () {
          target.scrollIntoView();
          spy();
        });
      }
    } else if (targets[0]) {
      markCurrent(targets[0].id);
    }
  }

  /* ======================================================================== */

  function boot() {
    initRail();
    initEntitlements();
    initJson();
    initCopy();
    initTabs();
    initScrollers();
    initToc();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
}());
