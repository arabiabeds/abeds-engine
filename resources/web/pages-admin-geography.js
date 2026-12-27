/* ============================================================================
   pages-admin-geography.js — /admin/geography, Geography Mapping (contract §4.10)
   ----------------------------------------------------------------------------
   Override a region's name, coordinates or polygon, and add the aliases
   POST /api/v1/search resolves before every other destination branch. The
   override lives beside the Expedia mirror and is applied at read time, so a
   resync never loses it. Lazily imported by app.js for /admin/geography.
   ========================================================================== */

import {
  $, api, esc, icon, fmtNumber, debounce, sectionHead, skeletonLines, pageHead, emptyState,
  errorState, alertStrip, openOverlay, toast, announce, ensureLeaflet, preloadLeaflet,
} from './core.js';
import { navigate } from './router.js';
import { run } from './pages-admin.js';

const coord = (v) => (v === null || v === undefined || v === '' ? '—' : Number(v).toFixed(4));

/* ==========================================================================
   /admin/geography — Geography Mapping
   ========================================================================== */

export async function pageAdminGeography(ctx) {
  let query = String(ctx.query.q || '');
  let inFlight = null;

  ctx.view.innerHTML = `
    <div class="ab-stack-4">
      ${pageHead('Geography mapping', {
        lead: 'Region records come from the Expedia Rapid feed and are overwritten by every geography sync, so corrections are stored beside them and applied when the API reads a region. An alias is a second spelling that resolves to the same region: add "Mecca" to the region Expedia calls "Makkah" and a search for Mecca runs on Makkah\u2019s coordinates.',
      })}
      <div class="ab-card ab-card--pad">
        <form class="ab-admin-search" id="geo-search" role="search">
          <div class="ab-field ab-grow">
            <label for="geo-q">Find a region</label>
            <div style="display:flex; gap:var(--space-3); align-items:center;">
              <div class="ab-inputwrap" style="flex:1;">
                ${icon('search')}
                <input class="ab-input" id="geo-q" name="q" type="search" autocomplete="off"
                       placeholder="Region name, alias or region id" value="${esc(query)}">
              </div>
              <button type="submit" class="ab-btn ab-btn--brand">${icon('search')}<span>Search</span></button>
            </div>
            <p class="ab-hint">With the box empty the list shows only the regions that already carry an override or an alias.</p>
          </div>
        </form>
      </div>
      <div id="geo-list">${skeletonLines(4)}</div>
    </div>`;
  preloadLeaflet();

  const listEl = $('#geo-list', ctx.view);
  const input = $('#geo-q', ctx.view);

  async function load() {
    if (inFlight) inFlight.abort();
    inFlight = new AbortController();
    const mine = inFlight;
    listEl.innerHTML = skeletonLines(4);
    try {
      const res = await api.admin.regions({ q: query, limit: 50 }, mine.signal);
      if (ctx.isStale() || mine !== inFlight) return;
      render(res);
    } catch (err) {
      if (err && err.name === 'AbortError') return;
      listEl.innerHTML = errorState(err, { retryLabel: 'Load regions again' });
      const retry = $('[data-retry]', listEl);
      if (retry) retry.addEventListener('click', load);
    }
  }

  function render(res) {
    const regions = res.regions || [];
    if (!regions.length) {
      listEl.innerHTML = emptyState({
        icon: 'globe',
        title: query ? 'No region matches that' : 'Nothing customised yet',
        body: query
          ? 'Try the region id, or a shorter part of the name. Only regions present in the Expedia geography feed can be customised.'
          : 'Search for a region above to override its name or coordinates, or to give it an alias.',
      });
      return;
    }
    listEl.innerHTML = `
      ${sectionHead('Regions', `${fmtNumber(regions.length)} of ${fmtNumber(res.total || 0)}`)}
      <div class="ab-stack">
        ${regions.map(regionCard).join('')}
      </div>`;
    announce(`${regions.length} regions listed.`);
  }

  function regionCard(r) {
    const changed = [];
    if (r.override) {
      if (r.name !== r.source_name) changed.push(`name from “${r.source_name}”`);
      if (r.country_code !== r.source_country_code) changed.push(`country from ${r.source_country_code || '—'}`);
      if (String(r.center_latitude) !== String(r.source_center_latitude)) changed.push('centre');
    }
    return `<article class="ab-card ab-admin-row" data-region="${esc(r.region_id)}">
      <div class="ab-admin-row-main">
        <div class="ab-row-meta">
          <span class="ab-badge ab-badge--outline">${icon('map-pin', 'ab-i--sm')}${esc(r.type || 'region')}</span>
          <span class="ab-mono">${esc(r.region_id)}</span>
          <span>${esc(r.country_code || '—')}</span>
          <span>${icon('building', 'ab-i--sm')} ${fmtNumber(r.property_count)} properties</span>
        </div>
        <h3 class="ab-admin-row-title">${esc(r.name_full || r.name)}</h3>
        <div class="ab-row-meta">
          <span>${icon('navigation', 'ab-i--sm')} ${esc(coord(r.center_latitude))}, ${esc(coord(r.center_longitude))}</span>
          ${changed.length ? `<span class="ab-badge ab-badge--brand">${icon('pencil', 'ab-i--sm')}Overridden: ${esc(changed.join(', '))}</span>` : ''}
        </div>
        <div class="ab-wrap">
          ${
            (r.aliases || []).length
              ? r.aliases
                  .map(
                    (a) => `<span class="ab-chip">${icon('tag', 'ab-i--sm')}${esc(a.alias)}
                      <button type="button" class="ab-chip-x" data-del-alias="${esc(a.id)}"
                              aria-label="Remove alias ${esc(a.alias)}">${icon('x', 'ab-i--sm')}</button></span>`
                  )
                  .join('')
              : '<span class="ab-caption">No aliases</span>'
          }
        </div>
      </div>
      <div class="ab-admin-row-side">
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-add-alias>${icon('plus')}<span>Add alias</span></button>
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-edit>${icon('pencil')}<span>Edit region</span></button>
        ${
          r.override
            ? `<button type="button" class="ab-btn ab-btn--sm ab-btn--danger" data-clear>${icon('rotate-ccw')}<span>Reset</span></button>`
            : ''
        }
      </div>
    </article>`;
  }

  listEl.addEventListener('click', async (e) => {
    const card = e.target.closest('[data-region]');
    if (!card) return;
    const regionID = card.dataset.region;

    if (e.target.closest('[data-add-alias]')) {
      openAliasDialog(regionID, load);
      return;
    }
    if (e.target.closest('[data-edit]')) {
      openRegionDialog(regionID, load);
      return;
    }
    const delAlias = e.target.closest('[data-del-alias]');
    if (delAlias) {
      const ok = await run(() => api.admin.deleteAlias(delAlias.dataset.delAlias), 'Alias removed.');
      if (ok) load();
      return;
    }
    if (e.target.closest('[data-clear]')) {
      const ok = await run(() => api.admin.clearRegionOverride(regionID), 'Region restored to the Expedia values.');
      if (ok) load();
    }
  });

  $('#geo-search', ctx.view).addEventListener('submit', (e) => {
    e.preventDefault();
    query = input.value.trim();
    navigate(`/admin/geography${query ? `?q=${encodeURIComponent(query)}` : ''}`, { replace: true });
    load();
  });
  input.addEventListener(
    'input',
    debounce(() => {
      query = input.value.trim();
      load();
    }, 350)
  );

  await load();
  return () => {
    if (inFlight) inFlight.abort();
  };
}

function openAliasDialog(regionID, onDone) {
  const overlay = openOverlay({
    title: 'Add an alias',
    body: `<form id="alias-form" class="ab-stack-4">
      <p class="ab-body-sm ab-muted">A search for this spelling will resolve to region
        <span class="ab-mono">${esc(regionID)}</span> and run on its coordinates. A spelling can point at only one
        region, so an alias already in use is rejected.</p>
      <div class="ab-field">
        <label for="alias-value">Alias</label>
        <input class="ab-input" id="alias-value" name="alias" required minlength="2" maxlength="256"
               autocomplete="off" placeholder="Mecca">
      </div>
      <div id="alias-error"></div>
    </form>`,
    footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="submit" form="alias-form" class="ab-btn ab-btn--brand">${icon('plus')}<span>Add alias</span></button>`,
    onMount: (h) => {
      const form = $('#alias-form', h.body);
      const errBox = $('#alias-error', h.body);
      $('#alias-value', h.body).focus();
      form.addEventListener('submit', async (e) => {
        e.preventDefault();
        errBox.innerHTML = '';
        const alias = $('#alias-value', h.body).value.trim();
        try {
          await api.admin.addAlias(regionID, alias);
          toast(`“${alias}” now resolves to this region.`);
          h.close('saved');
          onDone();
        } catch (err) {
          errBox.innerHTML = alertStrip((err && err.message) || 'The alias could not be added.', 'danger');
        }
      });
    },
  });
  return overlay;
}

function openRegionDialog(regionID, onDone) {
  openOverlay({
    title: 'Edit region',
    wide: true,
    body: `<div id="region-body">${skeletonLines(4)}</div>`,
    footer: `<span class="ab-caption" id="region-note"></span>
             <button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
             <button type="submit" form="region-form" class="ab-btn ab-btn--brand" id="region-save" disabled>
               ${icon('check')}<span>Save override</span>
             </button>`,
    onMount: async (h) => {
      const body = $('#region-body', h.body);
      const save = $('#region-save', h.host);
      const note = $('#region-note', h.host);
      let region;
      try {
        region = await api.admin.region(regionID);
      } catch (err) {
        body.innerHTML = errorState(err, { retryLabel: 'Close' });
        return;
      }

      const ov = region.override || {};
      body.innerHTML = `<form id="region-form" class="ab-stack-4">
        <p class="ab-body-sm ab-muted">Leave a field empty to keep what Expedia sends. Saving replaces the whole
          override, so clearing a field here stops overriding it.</p>
        <div class="ab-admin-grid">
          <div class="ab-field">
            <label for="rg-name">Name</label>
            <input class="ab-input" id="rg-name" value="${esc(ov.name || '')}" placeholder="${esc(region.source_name || '')}">
            <p class="ab-hint">Expedia: ${esc(region.source_name || '—')}</p>
          </div>
          <div class="ab-field">
            <label for="rg-namefull">Full name</label>
            <input class="ab-input" id="rg-namefull" value="${esc(ov.name_full || '')}" placeholder="${esc(region.source_name_full || '')}">
            <p class="ab-hint">Expedia: ${esc(region.source_name_full || '—')}</p>
          </div>
          <div class="ab-field">
            <label for="rg-country">Country code</label>
            <input class="ab-input" id="rg-country" maxlength="8" value="${esc(ov.country_code || '')}" placeholder="${esc(region.source_country_code || '')}">
            <p class="ab-hint">Expedia: ${esc(region.source_country_code || '—')}</p>
          </div>
          <div class="ab-field">
            <label for="rg-lat">Centre latitude</label>
            <input class="ab-input ab-num" id="rg-lat" inputmode="decimal" value="${esc(ov.center_latitude ?? '')}"
                   placeholder="${esc(coord(region.source_center_latitude))}">
            <p class="ab-hint">Expedia: ${esc(coord(region.source_center_latitude))}</p>
          </div>
          <div class="ab-field">
            <label for="rg-lng">Centre longitude</label>
            <input class="ab-input ab-num" id="rg-lng" inputmode="decimal" value="${esc(ov.center_longitude ?? '')}"
                   placeholder="${esc(coord(region.source_center_longitude))}">
            <p class="ab-hint">Expedia: ${esc(coord(region.source_center_longitude))}</p>
          </div>
          <div class="ab-field">
            <label for="rg-notes">Notes</label>
            <input class="ab-input" id="rg-notes" value="${esc(ov.notes || '')}" placeholder="Why this was changed">
          </div>
        </div>
        <div id="region-error"></div>
      </form>
      <div id="region-geometry-slot"></div>`;
      save.disabled = false;
      note.textContent = ov.updated_by ? `Last changed by ${ov.updated_by}` : `Region ${region.region_id}`;

      $('#region-form', h.body).addEventListener('submit', async (e) => {
        e.preventDefault();
        const errBox = $('#region-error', h.body);
        errBox.innerHTML = '';
        const num = (sel) => {
          const raw = $(sel, h.body).value.trim();
          if (raw === '') return null;
          const n = Number(raw);
          return Number.isFinite(n) ? n : NaN;
        };
        const lat = num('#rg-lat');
        const lng = num('#rg-lng');
        if (Number.isNaN(lat) || Number.isNaN(lng)) {
          errBox.innerHTML = alertStrip('Latitude and longitude must be numbers.', 'danger');
          return;
        }
        if ((lat === null) !== (lng === null)) {
          errBox.innerHTML = alertStrip('A centre needs both a latitude and a longitude.', 'danger');
          return;
        }
        save.disabled = true;
        try {
          await api.admin.saveRegionOverride(regionID, {
            name: $('#rg-name', h.body).value.trim() || null,
            name_full: $('#rg-namefull', h.body).value.trim() || null,
            country_code: $('#rg-country', h.body).value.trim() || null,
            center_latitude: lat,
            center_longitude: lng,
            notes: $('#rg-notes', h.body).value.trim() || null,
          });
          toast('Region override saved.');
          h.close('saved');
          onDone();
        } catch (err) {
          save.disabled = false;
          errBox.innerHTML = alertStrip((err && err.message) || 'The override could not be saved.', 'danger');
        }
      });

      renderGeometryPanel($('#region-geometry-slot', h.body), region);
    },
  });
}

/** A region's GeoJSON pretty-printed for the textarea; an unparsable string as-is. */
function prettyGeometry(geometry) {
  let pretty = '';
  if (geometry) {
    try {
      pretty =
        typeof geometry === 'string'
          ? JSON.stringify(JSON.parse(geometry), null, 2)
          : JSON.stringify(geometry, null, 2);
    } catch (e) {
      pretty = typeof geometry === 'string' ? geometry : '';
    }
  }
  return pretty;
}

/** The polygon editor: the GeoJSON textarea, the map preview and the save/reset buttons. */
function geometryPanelHTML(region, pretty) {
  return `${sectionHead('Destination polygon', region.geometry_override ? 'Overridden' : 'From Expedia')}
    <div class="ab-stack-4">
      <div class="ab-geo-split">
        <div class="ab-field">
          <label for="rg-geometry">GeoJSON (Polygon or MultiPolygon)</label>
          <textarea class="ab-textarea ab-mono" id="rg-geometry" rows="11"
                    placeholder="No polygon set yet. Paste a GeoJSON Polygon or MultiPolygon to add one.">${esc(pretty)}</textarea>
          <p class="ab-hint">
            ${
              region.geometry_override
                ? `Overridden${region.geometry_updated_by ? ` by ${esc(region.geometry_updated_by)}` : ''}. Resetting restores the Expedia-mirrored polygon.`
                : 'This is the Expedia-mirrored polygon. Saving stores an override beside it, so the next sync will not touch it.'
            }
          </p>
        </div>
        <div class="ab-field">
          <div class="ab-pagehead-row">
            <label>Map Preview</label>
            <span class="ab-caption" id="rg-map-status"></span>
          </div>
          <div id="rg-map" class="ab-map-preview"></div>
        </div>
      </div>
      <div id="rg-geometry-error"></div>
      <div class="ab-btnrow">
        <button type="button" class="ab-btn ab-btn--sm ab-btn--outline" id="rg-geometry-reset"
                ${region.geometry_override ? '' : 'disabled'}>
          ${icon('rotate-ccw')}<span>Reset to supplier</span>
        </button>
        <button type="button" class="ab-btn ab-btn--sm ab-btn--brand" id="rg-geometry-save">
          ${icon('check')}<span>Save polygon override</span>
        </button>
      </div>
    </div>`;
}

/**
 * The destination polygon panel of the region dialog. Kept separate from the
 * name/centre override form above: it targets a different id
 * (region.destination_id, not the region_id the rest of the dialog edits) and
 * a different pair of routes, and it re-renders itself in place after a save
 * or reset so an operator can paste, correct and re-save a polygon without
 * closing and reopening the dialog.
 */
function renderGeometryPanel(slot, region) {
  if (slot._leafletMap) {
    try {
      slot._leafletMap.remove();
    } catch (e) {}
    slot._leafletMap = null;
  }

  if (!region.destination_id) {
    slot.innerHTML = `${sectionHead('Destination polygon')}
      <p class="ab-caption">This region is not linked to a destination yet, so it has no polygon to override.</p>`;
    return;
  }

  const destinationID = region.destination_id;
  const pretty = prettyGeometry(region.geometry);

  slot.innerHTML = geometryPanelHTML(region, pretty);

  const errBox = $('#rg-geometry-error', slot);
  const saveBtn = $('#rg-geometry-save', slot);
  const resetBtn = $('#rg-geometry-reset', slot);
  const mapEl = $('#rg-map', slot);
  const statusEl = $('#rg-map-status', slot);
  let map = null;
  let geoLayer = null;

  function renderGeoOnMap(L, geoObj) {
    if (!map) return;
    if (geoLayer) {
      map.removeLayer(geoLayer);
      geoLayer = null;
    }
    if (!geoObj) {
      if (statusEl) statusEl.textContent = 'No polygon';
      const lat = region.center_latitude || region.source_center_latitude;
      const lng = region.center_longitude || region.source_center_longitude;
      if (lat && lng) {
        map.setView([lat, lng], 11);
      }
      return;
    }
    try {
      geoLayer = L.geoJSON(geoObj, {
        style: {
          color: '#4f46e5',
          weight: 2.5,
          opacity: 0.9,
          fillColor: '#6366f1',
          fillOpacity: 0.25,
        },
      }).addTo(map);
      const bounds = geoLayer.getBounds();
      if (bounds.isValid()) {
        map.fitBounds(bounds, { padding: [24, 24], maxZoom: 16 });
        if (statusEl) statusEl.textContent = 'Polygon rendered';
      } else {
        if (statusEl) statusEl.textContent = 'Empty bounds';
      }
    } catch (err) {
      if (statusEl) statusEl.textContent = 'Invalid polygon geometry';
    }
  }

  ensureLeaflet()
    .then((L) => {
      if (!mapEl || !slot.contains(mapEl)) return;
      const defaultLat = region.center_latitude || region.source_center_latitude || 21.4225;
      const defaultLng = region.center_longitude || region.source_center_longitude || 39.8262;
      map = L.map(mapEl, { scrollWheelZoom: false }).setView([defaultLat, defaultLng], 10);
      slot._leafletMap = map;

      L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
        maxZoom: 19,
        attribution: '&copy; <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">OpenStreetMap</a>',
      }).addTo(map);

      setTimeout(() => {
        if (map) map.invalidateSize();
      }, 150);

      let initialGeo = null;
      if (region.geometry) {
        try {
          initialGeo = typeof region.geometry === 'string' ? JSON.parse(region.geometry) : region.geometry;
        } catch (e) {
          initialGeo = null;
        }
      }
      renderGeoOnMap(L, initialGeo);

      const textarea = $('#rg-geometry', slot);
      if (textarea) {
        textarea.addEventListener(
          'input',
          debounce(() => {
            const val = textarea.value.trim();
            if (!val) {
              renderGeoOnMap(L, null);
              return;
            }
            try {
              const parsed = JSON.parse(val);
              renderGeoOnMap(L, parsed);
            } catch (e) {
              if (statusEl) statusEl.textContent = 'Invalid JSON';
            }
          }, 300)
        );
      }
    })
    .catch((err) => {
      if (mapEl) {
        mapEl.innerHTML = `<div style="display:grid;place-items:center;height:100%;"><p class="ab-caption">${esc(err.message || 'Map preview unavailable')}</p></div>`;
      }
    });

  async function refresh() {
    const fresh = await api.admin.region(region.region_id);
    renderGeometryPanel(slot, fresh);
  }

  saveBtn.addEventListener('click', async () => {
    errBox.innerHTML = '';
    const raw = $('#rg-geometry', slot).value.trim();
    if (!raw) {
      errBox.innerHTML = alertStrip('Paste a GeoJSON Polygon or MultiPolygon first.', 'danger');
      return;
    }
    let geometry;
    try {
      geometry = JSON.parse(raw);
    } catch (err) {
      errBox.innerHTML = alertStrip(`That is not valid JSON: ${err.message}`, 'danger');
      return;
    }
    saveBtn.disabled = true;
    try {
      await api.admin.saveDestinationGeometry(destinationID, geometry);
      toast('Polygon override saved.');
      await refresh();
    } catch (err) {
      saveBtn.disabled = false;
      errBox.innerHTML = alertStrip((err && err.message) || 'The polygon could not be saved.', 'danger');
    }
  });

  resetBtn.addEventListener('click', async () => {
    errBox.innerHTML = '';
    resetBtn.disabled = true;
    try {
      await api.admin.clearDestinationGeometry(destinationID);
      toast('Destination restored to the Expedia-mirrored polygon.');
      await refresh();
    } catch (err) {
      resetBtn.disabled = false;
      errBox.innerHTML = alertStrip((err && err.message) || 'The override could not be cleared.', 'danger');
    }
  });
}
