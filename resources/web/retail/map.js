/* The hotel page's map library: Leaflet, served by the retail host from the
   portal's copy (/leaflet.js, /leaflet.css). It lives in its own file because
   the Stripe guard (TestRetailWebLoadsStripeOnlyFromWhereTheCSPAllows) lets
   only card-pay.js and this loader inject a <script>. */


let leafletPromise = null;

/** Loads Leaflet (served by the retail host from the portal's copy) on first
    use; every caller shares one load. */
export function ensureLeaflet() {
  if (window.L) return Promise.resolve(window.L);
  if (leafletPromise) return leafletPromise;
  leafletPromise = new Promise((resolve, reject) => {
    if (!document.querySelector('link[data-leaflet]')) {
      const link = document.createElement('link');
      link.rel = 'stylesheet';
      link.href = '/leaflet.css';
      link.dataset.leaflet = 'true';
      document.head.appendChild(link);
    }
    const script = document.createElement('script');
    script.src = '/leaflet.js';
    script.onload = () => (window.L ? resolve(window.L) : reject(new Error('leaflet')));
    script.onerror = () => reject(new Error('leaflet'));
    document.head.appendChild(script);
  });
  leafletPromise.catch(() => { leafletPromise = null; });
  return leafletPromise;
}

