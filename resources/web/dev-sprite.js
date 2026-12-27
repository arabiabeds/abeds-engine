/* Inlines the icon sprite so <use href="#i-…"> resolves on the developer page.
   Lives in its own file rather than a <script> block in dev.html so the portal
   can ship a script-src 'self' Content-Security-Policy. */
// The sprite's versioned URL, read from the manifest the server fills into
// <meta name="ab-asset-manifest"> (internal/server/assets.go), so this 61 KB
// file can be served immutable instead of revalidating on every visit. This is
// a classic script, not a module, so it cannot import core.js's assetURL() and
// reads the tag itself; a missing tag means the bare path, which revalidates.
var m = document.querySelector('meta[name="ab-asset-manifest"]');
var hit = /(?:^|\s)\/icons\.svg=(\w+)/.exec((m && m.getAttribute('content')) || '');
fetch(hit ? '/icons.svg?v=' + hit[1] : '/icons.svg')
  .then((r) => r.text())
  .then((t) => {
    const d = document.createElement('div');
    d.hidden = true;
    d.innerHTML = t;
    document.body.prepend(d);
  })
  .catch(() => {});
