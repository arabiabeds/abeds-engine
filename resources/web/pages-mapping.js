/* ============================================================================
   web/pages-mapping.js — Mapping workbench and bulk spreadsheet import
   ============================================================================ */

import {
  $, api, esc, icon, fmtNumber, fmtDate, fmtDateTime, fmtRelative, skeletonLines, emptyState, errorState,
  alertStrip, toast, announce, ensureLeaflet, preloadLeaflet, openOverlay, openConfirm, repaintNav,
  pageHead, sectionHead,
} from './core.js';

/* Metres are ROUNDED, not printed raw. `distance_m` is a haversine result and
   arrives with a full float64 tail, so the sub-kilometre branch was rendering
   "81.87768752 m Apart" -- eight digits of precision nobody asked for, in a
   badge inside a non-wrapping row, which is what pushed the mapping workbench
   to 490px at the 390px mobile viewport. The kilometre branch already rounded.
   Nothing downstream reads this string; it is display only. */
function formatProposalDistance(distanceM) {
  return distanceM < 1000 ? `${Math.round(distanceM)} m` : `${(distanceM / 1000).toFixed(2)} km`;
}

function hasFiniteCoordinates(location) {
  return Number.isFinite(location?.latitude) && Number.isFinite(location?.longitude);
}

function locationSourceCopy(location) {
  if (location?.source === 'city_center') return 'Location derived from city centre';
  if (location?.source === 'unavailable') return 'Location unavailable';
  return 'Hotel location';
}

function roomProposalSide({ name, normalizedName, supplier, canonicalRoomID, sourceRoomID, propCode, variant }) {
  const hasDiffNorm = normalizedName && normalizedName.toLowerCase() !== (name || '').toLowerCase().trim();
  return `
    <div class="ab-stack-2" style="background:var(--surface-card); padding:var(--space-3); border-radius:var(--radius-sm); border:1px solid var(--border-subtle)">
      <div style="display:flex; justify-content:space-between; align-items:center">
        <span class="ab-badge ab-badge--${variant}">${esc(supplier)}</span>
        <span class="ab-caption ab-mono ab-muted">${esc(canonicalRoomID || '—')}</span>
      </div>
      <h3 style="font-size:var(--fs-md); margin:0; font-weight:var(--fw-bold)">${esc(name || '—')}</h3>
      ${hasDiffNorm ? `<p class="ab-caption ab-muted" style="margin:0">Normalized: <strong class="ab-mono">${esc(normalizedName)}</strong></p>` : ''}
      <div style="display:flex; justify-content:space-between; font-size:var(--fs-xs); color:var(--text-muted); border-top:1px solid var(--border-subtle); padding-top:var(--space-2); margin-top:var(--space-1); flex-wrap:wrap; gap:var(--space-2)">
        <span>Property Code: <strong class="ab-mono">${esc(propCode || '—')}</strong></span>
        <span>Source Room: <strong class="ab-mono">${esc(sourceRoomID || '—')}</strong></span>
      </div>
    </div>
  `;
}

function openProposalMap(proposal) {
  const locationA = proposal.effective_location_a;
  const locationB = proposal.effective_location_b;
  const supplierA = (proposal.supplier_a || 'Expedia').toUpperCase();
  const supplierB = (proposal.supplier_b || 'Juniper').toUpperCase();
  const distance = formatProposalDistance(proposal.distance_m);
  const cityCentreDerived = locationA?.source === 'city_center' || locationB?.source === 'city_center';
  let map = null;

  openOverlay({
    title: 'Compare proposal locations',
    wide: true,
    body: `
      <div class="ab-stack-4">
        <div class="ab-proposal-map-legend" aria-label="Map legend">
          <div>
            <span class="ab-badge ab-badge--brand">${esc(supplierA)}</span>
            <span>${esc(locationA.label)}</span>
            <small>${esc(locationSourceCopy(locationA))}</small>
          </div>
          <div>
            <span class="ab-badge ab-badge--outline">${esc(supplierB)}</span>
            <span>${esc(locationB.label)}</span>
            <small>${esc(locationSourceCopy(locationB))}</small>
          </div>
          <strong>${esc(distance)}</strong>
        </div>
        ${cityCentreDerived ? '<div class="ab-proposal-map-warning">This location comes from the geography city centre, not the hotel.</div>' : ''}
        <div class="ab-proposal-map" aria-label="Proposal location comparison map"></div>
      </div>
    `,
    onMount: (overlay) => {
      const mapSlot = $('.ab-proposal-map', overlay.body);
      ensureLeaflet()
        .then((L) => {
          if (!mapSlot || !overlay.body.contains(mapSlot)) return;
          const a = [locationA.latitude, locationA.longitude];
          const b = [locationB.latitude, locationB.longitude];
          map = L.map(mapSlot, { scrollWheelZoom: false });

          L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
            maxZoom: 19,
            attribution: '&copy; <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">OpenStreetMap</a>',
          }).addTo(map);

          L.circleMarker(a, {
            radius: 8,
            color: '#4f46e5',
            fillColor: '#4f46e5',
            fillOpacity: 0.85,
            className: 'ab-proposal-map-marker ab-proposal-map-marker--a',
          })
            .bindTooltip(`${esc(supplierA)}: ${esc(locationA.label)}`, { permanent: true, interactive: true, direction: 'top' })
            .addTo(map);
          L.circleMarker(b, {
            radius: 8,
            color: '#c2410c',
            fillColor: '#c2410c',
            fillOpacity: 0.85,
            className: 'ab-proposal-map-marker ab-proposal-map-marker--b',
          })
            .bindTooltip(`${esc(supplierB)}: ${esc(locationB.label)}`, { permanent: true, interactive: true, direction: 'top' })
            .addTo(map);
          L.polyline([a, b], { color: '#6b7280', weight: 2, dashArray: '5 6', className: 'ab-proposal-map-line' }).addTo(map);
          map.fitBounds(L.latLngBounds([a, b]), { padding: [32, 32], maxZoom: 19 });
          setTimeout(() => {
            if (map) map.invalidateSize();
          }, 150);
        })
        .catch((error) => {
          if (mapSlot && overlay.body.contains(mapSlot)) {
            mapSlot.innerHTML = alertStrip(esc(error.message), 'danger', 'Map unavailable');
          }
        });
    },
    onClose: () => {
      if (map) map.remove();
    },
  });
}

function statTile(iconKey, label, value, foot) {
  return `
    <div class="ab-kpi">
      <div class="ab-kpi-top">${icon(iconKey, 'ab-i--sm')}<span class="ab-caption">${esc(label)}</span></div>
      <div class="ab-kpi-value">${esc(value)}</div>
      <div class="ab-kpi-foot">${esc(foot)}</div>
    </div>
  `;
}

/* One KPI-shaped cell holding every supplier's coverage, so the stats grid is a
   full 4-up row on the desktop instead of three tiles, an empty column, and a
   stack of full-width rows underneath. Two lines per supplier (name + share,
   then mapped/total) because a single line does not fit a quarter-width cell at
   1440px. */
function supplierStatCell(suppliers) {
  return `
    <div class="ab-kpi ab-kpi--list">
      <div class="ab-kpi-top">${icon('package', 'ab-i--sm')}<span class="ab-caption">By supplier</span></div>
      <ul class="ab-kpi-rows">${suppliers.map(supplierStatRow).join('')}</ul>
    </div>
  `;
}

function supplierStatRow(supplier) {
  const total = Number(supplier?.total) || 0;
  const mapped = Number(supplier?.mapped) || 0;
  const share = Number(supplier?.share);
  return `
    <li class="ab-kpi-row">
      <span class="ab-kpi-row-top">
        <span>${esc(supplier?.name || supplier?.code || '—')}</span>
        <strong>${Number.isFinite(share) ? `${(share * 100).toFixed(1)} %` : '—'}</strong>
      </span>
      <span class="ab-kpi-row-sub ab-mono">${esc(fmtNumber(mapped))} / ${esc(fmtNumber(total))}</span>
    </li>
  `;
}

/* The statistics card: the last computed mapping_stats snapshot (contract
   §4.10) -- three plain counts (mapped, proposed >= 80% awaiting review,
   unmatched) and one row per supplier. Recomputed by the serve process once the
   stored snapshot is 6 hours old (checked at boot and hourly), never on a request (the room per-supplier aggregate
   alone measured 31s on production), so this card only ever reads a stored
   snapshot.

   It has its own try/catch and is awaited BEFORE the proposal queue: a
   statistics failure must not cost the operator the queue, and `#prop-count`
   filling in then means this card has already settled -- which is what the
   e2e screenshot waits on. */
async function loadMappingStats(ctx, entity) {
  const titleEl = $('#stats-title', ctx.view);
  const bodyEl = $('#stats-body', ctx.view);
  const runEl = $('#stats-run', ctx.view);
  if (!bodyEl || !runEl) return;
  if (titleEl) titleEl.textContent = entity === 'room' ? 'Room mapping statistics' : 'Hotel mapping statistics';

  let stats;
  try {
    stats = await api.admin.mappingStats(entity);
  } catch (err) {
    if (ctx.isStale()) return;
    runEl.textContent = '';
    // 404 is an answer, not a failure: nothing has been computed yet.
    if (err.status === 404 || err.code === 'not_found') {
      bodyEl.innerHTML = emptyState({
        icon: 'info',
        title: 'No statistics yet',
        body: 'The server computes them in the background shortly after start.',
      });
      return;
    }
    bodyEl.innerHTML = errorState({
      title: 'Could not load mapping statistics',
      body: err.message,
    });
    return;
  }
  if (ctx.isStale()) return;

  const computedAt = typeof stats?.computed_at === 'string' ? stats.computed_at.slice(0, 16).replace('T', ' ') : '';
  runEl.textContent = computedAt ? `Measured ${computedAt} UTC` : '';

  const noun = entity === 'room' ? 'rooms' : 'hotels';
  const suppliers = Array.isArray(stats?.suppliers) ? stats.suppliers : [];
  bodyEl.innerHTML = `
    <div class="ab-kpis">
      ${statTile('link', 'Mapped', fmtNumber(stats?.mapped), `${noun} with members from two suppliers`)}
      ${statTile('search', 'Proposed, awaiting review', fmtNumber(stats?.pending_high),
        'unmapped, with a proposal at \u2265 80 %')}
      ${statTile('x', 'Unmatched', fmtNumber(stats?.unmatched), 'no proposal at \u2265 80 %')}
      ${suppliers.length ? supplierStatCell(suppliers) : ''}
    </div>
  `;
}

/* --- Hotel proposals (merge v3) -------------------------------------------

   A hotel proposal pairs two CANONICAL hotels, and since v3 either side may
   hold several members (Juniper, Expedia, HyperGuest). Each side therefore
   renders every member, not an arbitrary one, and the stored evidence
   (own_portal.mapping_proposal_evidence, written by the sweep and by
   `-mode match -match-annotate-pending`) says whether the pair is each side's
   best, by how much, who the runner-up is, and what every other member pair
   said (veto / corroboration). */

const CLASS_LABELS = {
  external_code: 'External code',
  source_ref: 'Source ref',
  giata: 'Giata',
  unit_conflict: 'Unit conflict',
  no_coordinates: 'No coordinates',
  identical_name_close: 'Identical name, same spot',
  address_corroborated: 'Address corroborated',
  phone_corroborated: 'Phone corroborated',
  conclusive: 'Conclusive',
  blend: 'Blend',
};

const SIGNAL_LABELS = {
  name: 'Name similarity',
  city: 'Same city',
  postal_code: 'Postal code match',
  country: 'Same country',
  address: 'Address match',
  phone: 'Phone match',
  star: 'Same star rating',
  external_code: 'External code join',
  giata: 'Giata join',
  source_ref: 'Source ref (Juniper → Expedia id)',
  conclusive: 'Conclusive (rare word + location)',
  identical_name_close: 'Identical name, same spot',
  identical_name_nearby: 'Identical name nearby',
  address_corroborated: 'Address + name corroborated',
  phone_corroborated: 'Phone corroborated',
  unit_conflict: 'Different unit numbers',
  no_coordinates: 'No coordinates (review only)',
  cluster: 'Multi-member hotel',
  member_corroborated: 'Triangle corroborated',
  member_veto: 'Member veto',
  mutual_best: 'Mutual best (policy)',
};

/* Signals that argue against the merge, and ones that are neither. */
const NEGATIVE_SIGNALS = new Set(['unit_conflict', 'member_veto']);
const NEUTRAL_SIGNALS = new Set(['no_coordinates', 'cluster']);

const VETO_LABELS = {
  far: 'more than 5 km apart',
  country: 'different country',
  unit: 'different unit numbers',
  low: 'scores under 50 %',
};

function pct(v) {
  return Number.isFinite(v) ? `${(v * 100).toFixed(1)}%` : '—';
}

/* A signed margin in score points: "+4.2 pts" leads, "−1.3 pts" trails. */
function marginText(v) {
  if (!Number.isFinite(v)) return '—';
  const pts = (v * 100).toFixed(1);
  return `${v >= 0 ? '+' : '−'}${pts.replace('-', '')} pts`;
}

function classBadge(cls) {
  return `<span class="ab-badge ab-badge--outline" title="Evidence class: the strongest evidence the signals carry">${icon('layers', 'ab-i--xs')} ${esc(CLASS_LABELS[cls] || cls || 'Blend')}</span>`;
}

function mutualBadge(p) {
  const ev = p.evidence;
  if (!ev) return '<span class="ab-badge ab-badge--outline" title="No evidence stored yet: run -mode match -match-annotate-pending">Not annotated</span>';
  if (!ev.reached) return '<span class="ab-badge ab-badge--warning" title="The sweep no longer finds this target from this source">Not reached</span>';
  if (ev.mutual) return `<span class="ab-badge ab-badge--success" data-mutual="yes">${icon('check-circle', 'ab-i--xs')} Mutual best</span>`;
  return `<span class="ab-badge ab-badge--warning" data-mutual="no">${icon('alert-triangle', 'ab-i--xs')} Not mutual</span>`;
}

function memberBadge(p) {
  const ev = p.evidence;
  const d = ev?.detail;
  if (ev?.veto || (p.signals || []).includes('member_veto')) {
    const why = VETO_LABELS[ev?.veto] || ev?.veto || 'a member contradicts the pair';
    return `<span class="ab-badge ab-badge--danger">${icon('x-circle', 'ab-i--xs')} Member veto: ${esc(why)}</span>`;
  }
  if (d && d.corroborated > 0) {
    return `<span class="ab-badge ab-badge--success">${icon('git-branch', 'ab-i--xs')} Triangle corroborated ×${esc(d.corroborated)}</span>`;
  }
  return '';
}

/* One side's ranking: "rank 1 of 7 · leads by +4.2 pts · runner-up X (H…, 88.0%)". */
function rankLine(label, rank, total, margin, runnerName, runnerID, runnerScore, twin) {
  if (!rank) return `<li><strong>${esc(label)}</strong> <span class="ab-muted">not ranked</span></li>`;
  const lead = rank === 1;
  const ok = lead && Number.isFinite(margin) && margin >= 0.03;
  const runner = runnerID
    ? `${lead ? 'runner-up' : 'best'} <strong>${esc(runnerName || runnerID)}</strong> <span class="ab-mono ab-muted">${esc(runnerID)}</span> at ${esc(pct(runnerScore))}`
    : (lead ? 'no rival candidate' : '');
  return `
    <li class="map-ev-rank map-ev-rank--${ok ? 'ok' : 'weak'}">
      <strong>${esc(label)}</strong>
      <span class="ab-badge ab-badge--${ok ? 'success' : lead ? 'warning' : 'danger'}">rank ${esc(rank)}${total ? ` of ${esc(total)}` : ''}</span>
      <span class="ab-badge ab-badge--outline" title="${lead ? 'Lead over the first non-twin runner-up' : 'Distance below the best candidate'}">${esc(marginText(margin))}</span>
      ${twin ? '<span class="ab-badge ab-badge--info" title="A strict twin (same supplier, same building) is not counted as a rival">twin skipped</span>' : ''}
      <span class="ab-caption">${runner}</span>
    </li>`;
}

function evidenceHTML(p) {
  const ev = p.evidence;
  if (!ev) {
    return `<div class="map-ev map-ev--none ab-caption ab-muted">${icon('info', 'ab-i--xs')} No one-to-one evidence stored for this proposal yet.</div>`;
  }
  const d = ev.detail || {};
  const src = ev.source_side === 'b' ? 'B' : 'A';
  const dst = src === 'A' ? 'B' : 'A';
  if (!ev.reached) {
    return `<div class="map-ev map-ev--unreached">${alertStrip(
      `Searching from side ${src} on the ${ev.leg || 'unknown'} leg no longer finds side ${dst} among its counterparts, so a sweep would not propose this pair again.`,
      'warning', 'Not reached')}</div>`;
  }
  return `
    <div class="map-ev" aria-label="One-to-one evidence">
      <div class="map-ev-head ab-caption">
        <span>Leg <strong class="ab-mono">${esc(ev.leg)}</strong> · source side ${esc(src)}</span>
        ${Number.isFinite(d.score) && Math.abs(d.score - p.score) > 0.005 ? `<span title="The evidence re-reads the pair with its own page's word-rarity corpus, so its score can differ slightly from the stored one">re-read at <strong>${esc(pct(d.score))}</strong></span>` : ''}
        ${Number.isFinite(d.rev_score) && d.rev_score > 0 ? `<span>score from side ${esc(dst)}: <strong>${esc(pct(d.rev_score))}</strong></span>` : ''}
        <span class="ab-muted">annotated ${esc(fmtRelative(ev.annotated_at))}</span>
      </div>
      <ul class="map-ev-ranks">
        ${rankLine(`Side ${src} → ${dst}`, d.rank, d.candidates, d.margin, d.runner_up_name, d.runner_up_id, d.runner_up_score, d.twin_runner_up)}
        ${rankLine(`Side ${dst} → ${src}`, d.rev_rank, d.rev_candidates, d.rev_margin, d.rev_runner_up_name, d.rev_runner_up_id, d.rev_runner_up_score, false)}
      </ul>
    </div>`;
}

function memberCheckChip(c) {
  const score = pct(c.score);
  const dist = Number.isFinite(c.distance_m) && c.distance_m > 0 ? `, ${formatProposalDistance(c.distance_m)}` : '';
  if (c.anchor) {
    return `<span class="ab-badge ab-badge--brand" title="The anchor pair: the proposal's own score">${icon('link', 'ab-i--xs')} anchor pair with ${esc(c.other)} · ${esc(score)}${esc(dist)}</span>`;
  }
  if (c.veto) {
    return `<span class="ab-badge ab-badge--danger" title="This member pair vetoes auto-apply">${icon('x', 'ab-i--xs')} veto vs ${esc(c.other)}: ${esc(VETO_LABELS[c.veto] || c.veto)} · ${esc(score)}${esc(dist)}</span>`;
  }
  if (c.corroborated) {
    return `<span class="ab-badge ab-badge--success" title="This member pair corroborates the anchor pair (≥ 85 %)">${icon('check', 'ab-i--xs')} corroborates ${esc(c.other)} · ${esc(score)}${esc(dist)}</span>`;
  }
  return `<span class="ab-badge ab-badge--outline" title="Neither a veto nor corroboration">${esc(c.other)} · ${esc(score)}${esc(dist)}</span>`;
}

function memberHTML(m) {
  const place = [m.address, m.city, m.postal_code, m.country].filter(Boolean).join(', ');
  const coords = Number.isFinite(m.latitude) && Number.isFinite(m.longitude)
    ? `${m.latitude.toFixed(5)}°, ${m.longitude.toFixed(5)}°` : 'no coordinates';
  const dist = Number.isFinite(m.distance_to_other_m) ? `${formatProposalDistance(m.distance_to_other_m)} from the other side` : '';
  return `
    <li class="map-member${m.anchor ? ' map-member--anchor' : ''}">
      <div class="map-member-head">
        <span class="ab-badge ab-badge--${m.anchor ? 'brand' : 'outline'}">${esc((m.supplier || '?').toUpperCase())}</span>
        <span class="ab-mono ab-caption">${esc(m.code || '—')}</span>
        ${m.anchor ? '<span class="ab-caption ab-muted">anchor</span>' : ''}
      </div>
      <div class="map-member-name">${esc(m.name || '—')}</div>
      <div class="ab-caption">${icon('map-pin', 'ab-i--xs')} ${esc(place || 'No address')}</div>
      <div class="ab-caption ab-muted map-member-meta">
        <span>${esc(coords)}</span>
        ${dist ? `<span>${esc(dist)}</span>` : ''}
        ${m.phone ? `<span>${icon('phone', 'ab-i--xs')} ${esc(m.phone)}</span>` : ''}
      </div>
      ${(m.checks || []).length ? `<div class="map-member-checks">${m.checks.map(memberCheckChip).join('')}</div>` : ''}
    </li>`;
}

function hotelSideHTML({ label, id, members, location, fallback }) {
  const list = members && members.length ? members : [fallback];
  return `
    <div class="map-side ab-stack-2">
      <div class="map-side-head">
        <strong>Side ${esc(label)}</strong>
        <span class="ab-caption ab-mono ab-muted">${esc(id)}</span>
        <span class="ab-badge ab-badge--outline">${esc(list.length)} member${list.length === 1 ? '' : 's'}</span>
      </div>
      <p class="ab-caption${location?.source === 'city_center' ? ' ab-proposal-location--derived' : ''}" style="margin:0">
        ${icon('map-pin', 'ab-i--xs')} ${esc(location?.label || locationSourceCopy(location))}
        <span class="ab-muted">· ${esc(locationSourceCopy(location))}</span>
      </p>
      <ul class="map-members">${list.map(memberHTML).join('')}</ul>
    </div>`;
}

/** One hotel mapping proposal: both canonical hotels with every member, the score, the distance, the evidence and the signals. */
function hotelProposalCardHTML(p) {
  const scorePct = (p.score * 100).toFixed(1);
  const badgeVariant = p.score >= 0.9 ? 'success' : (p.score >= 0.75 ? 'brand' : 'warning');
  const scoreBand = p.score >= 0.9 ? 'high' : (p.score >= 0.75 ? 'mid' : 'low');
  const distance = typeof p.distance_m === 'number' ? formatProposalDistance(p.distance_m) : null;
  const locationA = p.effective_location_a;
  const locationB = p.effective_location_b;
  const canViewMap = typeof p.distance_m === 'number' && hasFiniteCoordinates(locationA) && hasFiniteCoordinates(locationB);
  const signals = (p.signals || []).filter((sig) => sig !== 'distance');

  return `
        <article class="ab-card ab-card--pad ab-stack-4 map-proposal map-proposal--${scoreBand}" data-prop-id="${esc(p.id)}">
          <div style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:var(--space-2)">
            <div class="ab-inline" style="gap:var(--space-2); flex-wrap:wrap">
              <strong class="ab-mono" style="font-size:var(--fs-sm)">Proposal #${esc(p.id)}</strong>
              <strong class="ab-badge ab-badge--${badgeVariant} ab-proposal-score">${esc(scorePct)}<span>%</span></strong>
              ${classBadge(p.class)}
              ${mutualBadge(p)}
              ${memberBadge(p)}
              ${canViewMap ? `<button type="button" class="ab-badge ab-badge--info ab-proposal-distance-control" data-view-map="${esc(p.id)}" title="Show both locations and their distance on a map">${icon('map-pin', 'ab-i--xs')}<span>${esc(distance)} Apart</span><span class="ab-proposal-distance-control__action">View map</span></button>` : ''}
              <span class="ab-caption ab-muted">${fmtDate(p.created_at)}</span>
            </div>
            <div class="ab-btnrow">
              <button type="button" class="ab-btn ab-btn--sm ab-btn--brand" data-decide="accept">
                ${icon('check')}<span>Accept</span>
              </button>
              <button type="button" class="ab-btn ab-btn--sm ab-btn--danger" data-decide="reject">
                ${icon('x')}<span>Reject</span>
              </button>
            </div>
          </div>

          ${evidenceHTML(p)}

          <div class="map-sides">
            ${hotelSideHTML({
        label: 'A', id: p.id_a, members: p.members_a, location: locationA,
        fallback: { supplier: p.supplier_a, code: p.prop_code_a, name: p.name_a, city: p.city_a, country: p.country_a },
      })}
            ${hotelSideHTML({
        label: 'B', id: p.id_b, members: p.members_b, location: locationB,
        fallback: { supplier: p.supplier_b, code: p.prop_code_b, name: p.name_b, city: p.city_b, country: p.country_b },
      })}
          </div>

          <div class="ab-inline" style="gap:var(--space-1); flex-wrap:wrap">
            <span class="ab-caption ab-muted" style="margin-right:var(--space-1)">Match signals:</span>
            ${signals.map((signal) => {
        const negative = NEGATIVE_SIGNALS.has(signal);
        const neutral = NEUTRAL_SIGNALS.has(signal);
        const tone = negative ? 'warning' : 'outline';
        return `<span class="ab-badge ab-badge--${tone}" style="font-size:11px">${icon(negative ? 'x' : neutral ? 'info' : 'check', 'ab-i--xs')} ${esc(SIGNAL_LABELS[signal] || signal)}</span>`;
      }).join('')}
          </div>
        </article>
      `;
}

/* --- The hotel queue's filters --------------------------------------------- */

const MUTUAL_OPTIONS = [
  ['', 'Any one-to-one state'],
  ['mutual', 'Mutual best'],
  ['not_mutual', 'Not mutual'],
  ['unreached', 'Not reached'],
  ['unannotated', 'Not annotated'],
];
const MEMBER_OPTIONS = [
  ['', 'Any member check'],
  ['veto', 'Member veto'],
  ['corroborated', 'Triangle corroborated'],
  ['clean', 'No veto'],
  ['cluster', 'Multi-member hotel'],
];
const SORT_OPTIONS = [
  ['score', 'Score, highest first'],
  ['score_asc', 'Score, lowest first'],
  ['margin_desc', 'Margin (both sides), widest first'],
  ['margin_asc', 'Margin (both sides), most contested first'],
];
const HOTEL_FILTER_KEYS = ['leg', 'class', 'mutual', 'members', 'sort'];

function selectHTML(name, label, options, value, counts) {
  return `
    <div class="ab-field map-filter">
      <label for="mf-${esc(name)}">${esc(label)}</label>
      <select class="ab-select" id="mf-${esc(name)}" name="${esc(name)}">
        ${options.map(([v, text]) => {
          const n = counts && v !== '' ? counts[v] : undefined;
          return `<option value="${esc(v)}"${v === (value || '') ? ' selected' : ''}>${esc(text)}${Number.isFinite(n) ? ` (${esc(fmtNumber(n))})` : ''}</option>`;
        }).join('')}
      </select>
    </div>`;
}

function hotelFiltersHTML(filters, facets) {
  const legs = Object.keys(facets?.legs || {}).sort();
  const classes = Object.keys(CLASS_LABELS).filter((c) => (facets?.classes || {})[c] || c === filters.class);
  return `
    <form class="map-filters" id="map-filters" aria-label="Filter the proposal queue">
      ${selectHTML('leg', 'Leg', [['', 'Every leg'], ...legs.map((l) => [l, l])], filters.leg, facets?.legs)}
      ${selectHTML('class', 'Evidence class', [['', 'Every class'], ...classes.map((c) => [c, CLASS_LABELS[c]])], filters.class, facets?.classes)}
      ${selectHTML('mutual', 'One-to-one', MUTUAL_OPTIONS, filters.mutual, facets?.mutual)}
      ${selectHTML('members', 'Members', MEMBER_OPTIONS, filters.members, facets?.members)}
      ${selectHTML('sort', 'Sort', SORT_OPTIONS, filters.sort || 'score')}
    </form>`;
}

/** One room mapping proposal: both rooms, the score and the signals, or the ambiguity notice. */
function roomProposalCardHTML(p) {
  const scorePct = (p.score * 100).toFixed(1);
  const isAmbiguous = Boolean(p.ambiguous);
  const badgeVariant = isAmbiguous ? 'warning' : (p.score >= 0.9 ? 'success' : (p.score >= 0.75 ? 'brand' : 'warning'));
  const scoreBand = isAmbiguous ? 'low' : (p.score >= 0.9 ? 'high' : (p.score >= 0.75 ? 'mid' : 'low'));
  const supplierA = (p.supplier_a || 'Expedia').toUpperCase();
  const supplierB = (p.supplier_b || 'Juniper').toUpperCase();

  return `
          <article class="ab-card ab-card--pad ab-stack-4 map-proposal map-proposal--${scoreBand}" data-prop-id="${esc(p.id)}" data-room-prop-id="${esc(p.id)}">
            <div style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:var(--space-2)">
              <div class="ab-inline" style="gap:var(--space-2)">
                <strong style="font-size:var(--fs-md)">${esc(p.hotel_name || p.canonical_hotel_id || '—')}</strong>
                <span class="ab-caption ab-muted ab-mono">${esc(p.canonical_hotel_id || '—')} · Proposal #${esc(p.id)}</span>
                <strong class="ab-badge ab-badge--${badgeVariant} ab-proposal-score">${esc(scorePct)}<span>%</span></strong>
                ${isAmbiguous ? `<span class="ab-badge ab-badge--warning">${icon('alert-triangle', 'ab-i--xs')} Ambiguous</span>` : ''}
                <span class="ab-caption ab-muted">${fmtDate(p.created_at)}</span>
              </div>
              <div class="ab-btnrow">
                ${!isAmbiguous ? `
                  <button type="button" class="ab-btn ab-btn--sm ab-btn--brand" data-decide="accept">
                    ${icon('check')}<span>Accept mapping</span>
                  </button>
                ` : ''}
                <button type="button" class="ab-btn ab-btn--sm ab-btn--danger" data-decide="reject">
                  ${icon('x')}<span>Reject</span>
                </button>
              </div>
            </div>

            <div style="display:grid; grid-template-columns:repeat(auto-fit, minmax(280px, 1fr)); gap:var(--space-4); background:var(--surface-tint); padding:var(--space-3); border-radius:var(--radius-md)">
              ${roomProposalSide({
          name: p.name_a,
          normalizedName: p.normalized_name_a,
          supplier: supplierA,
          canonicalRoomID: p.canonical_room_id_a || p.id_a,
          sourceRoomID: p.source_room_id_a,
          propCode: p.prop_code_a,
          variant: 'brand',
        })}
              ${roomProposalSide({
          name: p.name_b,
          normalizedName: p.normalized_name_b,
          supplier: supplierB,
          canonicalRoomID: p.canonical_room_id_b || p.id_b,
          sourceRoomID: p.source_room_id_b,
          propCode: p.prop_code_b,
          variant: 'outline',
        })}
            </div>

            ${isAmbiguous ? `
              <div class="ab-alert ab-alert--warning">
                ${icon('alert-triangle', 'ab-i--sm')}
                <span>This proposal is marked ambiguous (multiple room matches detected) and requires manual review. Automatic acceptance is disabled.</span>
              </div>
            ` : ''}

            <div class="ab-inline" style="gap:var(--space-1); flex-wrap:wrap">
              <span class="ab-caption ab-muted" style="margin-right:var(--space-1)">Match Signals:</span>
              ${(p.signals || []).map((signal) => {
          const labels = {
            exact_name: 'Exact normalized name',
            exact_normalized_name: 'Exact normalized name',
            similar_name: 'Similar name',
            ambiguous: 'Ambiguous',
            ambiguous_duplicate: 'Ambiguous Duplicate',
            name: 'Name Similarity',
            class: 'Same class',
            view: 'Same view',
            bed_type: 'Same bed type',
          };
          return `<span class="ab-badge ab-badge--outline" style="font-size:11px">${icon('check', 'ab-i--xs')} ${esc(labels[signal] || signal)}</span>`;
        }).filter(Boolean).join('')}
            </div>
          </article>
        `;
}

/* --- Batch runs (own_portal.batch_runs) -------------------------------------

   Every batch mode (sweep, dry run, room sweep, supplier-file mapping, sync)
   registers itself, heartbeats every minute and closes its row at exit. A
   running row whose heartbeat is older than RUN_BROKEN_AFTER (1 h) is broken:
   the process died without a trace. The banner tells the operator to re-run
   it and gives the exact command; nothing here starts a run. */

function fmtDuration(seconds) {
  const s = Math.max(0, Math.round(Number(seconds) || 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (h) return `${h} h ${m} min`;
  if (m) return `${m} min ${s % 60} s`;
  return `${s} s`;
}

const RUN_STATE_VARIANT = { running: 'info', finished: 'success', failed: 'danger', broken: 'danger' };

function runArgs(run) {
  return (run.args || []).join(' ');
}

function copyButton(text, label = 'Copy command') {
  return `<button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-copy="${esc(text)}">${icon('copy', 'ab-i--xs')}<span>${esc(label)}</span></button>`;
}

function runCommandBlock(run) {
  return `
    <div class="map-run-cmd">
      <code class="ab-mono">${esc(run.rerun_command)}</code>
      <div class="ab-btnrow">
        ${copyButton(run.rerun_command)}
        ${run.rerun_dry_run_command ? copyButton(run.rerun_dry_run_command, 'Copy dry-run command') : ''}
      </div>
    </div>`;
}

/* The banner over every mapping tab: broken runs (re-run them), suppliers whose
   content no sweep has seen, and live runs (a merge of a PR with a migration has
   to wait for them). */
function runsBannerHTML(res) {
  const runs = res?.runs || [];
  const broken = runs.filter((r) => r.state === 'broken');
  const running = runs.filter((r) => r.state === 'running');
  let out = '';
  if (broken.length) {
    out += `
      <div class="ab-alert ab-alert--danger map-runs-broken" role="alert">
        ${icon('alert-triangle', 'ab-i--md')}
        <div class="ab-stack-2" style="min-width:0">
          <strong class="ab-alert-title">${esc(broken.length)} batch run${broken.length === 1 ? '' : 's'} broken — re-run ${broken.length === 1 ? 'it' : 'them'}</strong>
          <span>A broken run stopped without closing its record (killed, out of memory or its container removed): no heartbeat for more than ${esc(fmtDuration(res.broken_after_s))}. Whatever it had not reached was not done. Run it again on the host with:</span>
          ${broken.map((r) => `
            <div class="map-run-broken" data-run-id="${esc(r.id)}">
              <div class="ab-caption"><strong>Run #${esc(r.id)} · ${esc(r.mode)}</strong>${r.dry_run ? ' (dry run)' : ''} · started ${esc(fmtDateTime(r.started_at))} · last heartbeat ${esc(fmtRelative(r.heartbeat_at))}${r.progress?.message ? ` · last progress: ${esc(r.progress.message)}` : ''}</div>
              ${runCommandBlock(r)}
            </div>`).join('')}
        </div>
      </div>`;
  }
  const unswept = res?.unswept_suppliers || [];
  if (unswept.length) {
    out += `
      <div class="ab-alert ab-alert--warning map-unswept" role="status">
        ${icon('alert-triangle', 'ab-i--md')}
        <div class="ab-stack-2" style="min-width:0">
          <strong class="ab-alert-title">${esc(unswept.length)} supplier${unswept.length === 1 ? '' : 's'} not matched since the last content sync</strong>
          <span>A complete content sync starts matching by itself. This one did not run or did not finish, so the supplier’s hotels may appear twice in search. Match them on the host with:</span>
          ${unswept.map((u) => `
            <div class="map-run-broken" data-supplier="${esc(u.supplier)}">
              <div class="ab-caption"><strong>${esc(u.supplier)}</strong> · ${u.last_sync_at ? `content synced ${esc(fmtDateTime(u.last_sync_at))}` : 'no content sync recorded'} · ${u.last_sweep_at ? `last matched ${esc(fmtDateTime(u.last_sweep_at))}` : 'never matched'}</div>
              ${runCommandBlock({ rerun_command: u.sweep_command })}
            </div>`).join('')}
        </div>
      </div>`;
  }
  if (running.length) {
    out += alertStrip(
      running.map((r) => `#${r.id} ${r.mode} ${runArgs(r)} — running for ${fmtDuration(r.duration_s)}`).join(' · ')
        + '. A deploy that adds a migration waits for it to release its locks.',
      'info',
      `${running.length} batch run${running.length === 1 ? '' : 's'} active`,
    );
  }
  return out;
}

function progressText(p) {
  if (!p) return '';
  const skip = new Set(['message', 'at', 'time', 'level']);
  const parts = Object.entries(p)
    .filter(([k, v]) => !skip.has(k) && (typeof v === 'number' || typeof v === 'string'))
    .slice(0, 8)
    .map(([k, v]) => `${k} ${typeof v === 'number' ? fmtNumber(v) : v}`);
  return `${p.message ? `${p.message}: ` : ''}${parts.join(' · ')}`;
}

function summaryText(summary) {
  if (!summary) return '';
  return Object.entries(summary).map(([msg, attrs]) => {
    const parts = Object.entries(attrs || {})
      .filter(([, v]) => typeof v === 'number' || typeof v === 'boolean' || (typeof v === 'string' && v.length < 60))
      .slice(0, 10)
      .map(([k, v]) => `${k} ${typeof v === 'number' ? fmtNumber(v) : v}`);
    return `${msg}: ${parts.join(' · ')}`;
  }).join(' | ');
}

function runsTableHTML(res) {
  const runs = res?.runs || [];
  if (!runs.length) {
    return emptyState({ icon: 'activity', title: 'No batch runs recorded', body: 'Runs register themselves here from the first deploy carrying the run registry on.' });
  }
  const counts = res.counts || {};
  return `
    <p class="ab-caption" id="runs-counts">${['running', 'broken', 'failed', 'finished'].map((k) => `${esc(k)} ${esc(fmtNumber(counts[k] || 0))}`).join(' · ')}</p>
    <div class="ab-tablewrap">
      <table class="ab-table map-runs-table">
        <thead><tr><th>Run</th><th>State</th><th>Started</th><th>Duration</th><th>Progress / outcome</th><th>Re-run</th></tr></thead>
        <tbody>
          ${runs.map((r) => `
            <tr data-run-id="${esc(r.id)}">
              <td data-label="Run">
                <strong class="ab-mono">#${esc(r.id)} ${esc(r.mode)}</strong>${r.dry_run ? ' <span class="ab-badge ab-badge--outline">dry run</span>' : ''}
                <div class="ab-caption ab-mono map-run-args">${esc(runArgs(r) || '—')}</div>
                <div class="ab-caption ab-muted">${esc(r.container || '')}${r.version ? ` · ${esc(r.version)}` : ''}</div>
              </td>
              <td data-label="State">
                <span class="ab-badge ab-badge--${RUN_STATE_VARIANT[r.state] || 'outline'}">${esc(r.state)}</span>
                ${r.signal ? `<div class="ab-caption">${esc(r.signal)}</div>` : ''}
                ${r.state === 'running' || r.state === 'broken' ? `<div class="ab-caption ab-muted">heartbeat ${esc(fmtRelative(r.heartbeat_at))}</div>` : ''}
              </td>
              <td data-label="Started">${esc(fmtDateTime(r.started_at))}</td>
              <td data-label="Duration">${esc(fmtDuration(r.duration_s))}</td>
              <td data-label="Progress" class="ab-caption map-run-outcome">
                ${r.error ? `<div class="map-run-error">${esc(r.error)}</div>` : ''}
                ${r.summary ? `<div>${esc(summaryText(r.summary))}</div>` : (r.progress ? `<div>${esc(progressText(r.progress))}</div>` : '')}
              </td>
              <td data-label="Re-run">${copyButton(r.rerun_command)}${r.rerun_dry_run_command ? copyButton(r.rerun_dry_run_command, 'Dry run') : ''}</td>
            </tr>`).join('')}
        </tbody>
      </table>
    </div>`;
}

function wireCopyButtons(root) {
  root.addEventListener('click', async (e) => {
    const btn = e.target.closest('button[data-copy]');
    if (!btn) return;
    try {
      await navigator.clipboard.writeText(btn.dataset.copy);
      toast('Command copied. Run it on the host.', 'success');
    } catch {
      toast('Could not copy; select the command text instead.', 'warning');
    }
  });
}

async function loadRunsBanner(ctx) {
  const slot = $('#runs-banner', ctx.view);
  if (!slot) return null;
  try {
    const res = await api.admin.mappingRuns(50);
    if (ctx.isStale()) return null;
    slot.innerHTML = runsBannerHTML(res);
    return res;
  } catch (err) {
    // The registry is observability: a failure to read it must not cost the
    // operator the queue. It is still said, not swallowed.
    if (!ctx.isStale()) slot.innerHTML = alertStrip(err.message, 'warning', 'Batch run registry unavailable');
    return null;
  }
}

/** The mapping workbench frame: the hotels/rooms/runs tabs, the run banner, the stats card and the queue. */
function mappingShellHTML(currentTab) {
  const titles = { hotels: 'Hotel mapping', rooms: 'Room mapping', destinations: 'Destination mapping', taxes: 'Tax mapping', review: 'Review merges', runs: 'Batch runs' };
  const leads = {
    hotels: 'Review the hotel merges the v3 sweep left for an operator: every member of both canonical hotels, whether the pair is each side’s best, and what every other member said.',
    rooms: 'Review and decide on room merge proposals inside one canonical hotel.',
    destinations: 'Juniper zones the destination sweep could not merge on its own: the same name, and most of the zone’s merged hotels inside the Expedia region. Accepting makes the zone searchable through the region’s polygon.',
    taxes: 'Every supplier names its taxes and fees its own way. Map each supplier name to one of our tax types: partners receive the type code and category beside the supplier name, retail agencies read the type’s name. A name nobody mapped yet is listed under “Seen without a mapping”.',
    review: 'Check hotels the system has already merged. A member that does not belong can be detached: it gets a canonical hotel of its own and no sweep merges it back.',
    runs: 'Every sweep, dry run, room sweep and supplier-file mapping, with its heartbeat. A broken run died without a trace and has to be run again.',
  };
  const actions = {
    hotels: `
        <button type="button" class="ab-btn ab-btn--brand" id="btn-merge-all">${icon('zap')}<span>Merge all ≥ 95%</span></button>
        <a class="ab-btn ab-btn--outline" href="/admin/imports">${icon('upload')}<span>Bulk import</span></a>
        <a class="ab-btn ab-btn--outline" href="/internal/v1/mapping/template" download="mapping-template.csv">${icon('download')}<span>CSV template</span></a>`,
    rooms: `<button type="button" class="ab-btn ab-btn--brand" id="btn-run-room-proposals">${icon('zap')}<span>Run room proposals</span></button>`,
    taxes: `
        <button type="button" class="ab-btn ab-btn--brand" id="btn-tax-map">${icon('tag')}<span>Map a name</span></button>
        <button type="button" class="ab-btn ab-btn--outline" id="btn-tax-type">${icon('plus')}<span>New tax type</span></button>`,
    runs: `<button type="button" class="ab-btn ab-btn--outline" id="btn-refresh-runs">${icon('refresh')}<span>Refresh</span></button>`,
  };
  const tab = (key, ico, label) => `
      <button type="button" role="tab" data-tab="${key}" class="${currentTab === key ? 'is-active' : ''}" aria-selected="${currentTab === key}">
        ${icon(ico, 'ab-i--sm')}<span>${label}</span>
      </button>`;
  return `
    ${pageHead(titles[currentTab], { lead: leads[currentTab], actions: actions[currentTab] })}

    <div class="ab-seg" role="tablist" aria-label="Mapping Workbench Sections" id="mapping-tabs" style="margin-bottom:var(--space-4)">
      ${tab('hotels', 'building', 'Hotel mappings')}
      ${tab('rooms', 'bed', 'Room mappings')}
      ${tab('destinations', 'map-pin', 'Destinations')}
      ${tab('taxes', 'receipt', 'Taxes')}
      ${tab('review', 'eye', 'Review merges')}
      ${tab('runs', 'activity', 'Batch runs')}
    </div>
    <div id="runs-banner" class="ab-stack-2"></div>
    ${currentTab === 'review' ? `
    <div class="ab-card ab-card--pad">
      ${sectionHead('Merged hotels', '<span class="ab-caption" id="prop-count"></span>')}
      <div id="review-filters"></div>
      <div id="proposals-list">${skeletonLines(4)}</div>
      <div id="proposals-pager"></div>
    </div>` : currentTab === 'destinations' ? `
    <div class="ab-card ab-card--pad">
      ${sectionHead('Destination proposals', '<span class="ab-caption" id="prop-count"></span>')}
      <div id="proposals-list">${skeletonLines(4)}</div>
      <div id="proposals-pager"></div>
    </div>` : currentTab === 'taxes' ? `
    <div id="taxes-body" class="ab-stack-4">${skeletonLines(5)}</div>` : currentTab === 'runs' ? `
    <div class="ab-card ab-card--pad">
      ${sectionHead('Batch runs', '<span class="ab-caption" id="runs-refreshed"></span>')}
      <div id="runs-list">${skeletonLines(4)}</div>
    </div>` : `
    <section class="ab-card ab-card--pad" id="stats-card" aria-labelledby="stats-title">
      ${sectionHead(`${currentTab === 'hotels' ? 'Hotel' : 'Room'} mapping statistics`, '<span class="ab-caption" id="stats-run"></span>')}
      <div id="stats-body">${skeletonLines(2)}</div>
    </section>

    <div class="ab-card ab-card--pad">
      ${sectionHead(currentTab === 'hotels' ? 'Merge proposals' : 'Room proposals', '<span class="ab-caption" id="prop-count"></span>')}
      ${currentTab === 'hotels' ? '<div id="proposals-filters"></div>' : ''}
      <div id="proposals-list">${skeletonLines(4)}</div>
      <div id="proposals-pager"></div>
    </div>`}
  `;
}

function tabFromQuery(q) {
  return ['rooms', 'destinations', 'taxes', 'review', 'runs'].includes(q?.tab) ? q.tab : 'hotels';
}

export async function pageAdminMapping(ctx) {
  const currentTab = tabFromQuery(ctx.query);

  ctx.view.innerHTML = mappingShellHTML(currentTab);
  wireCopyButtons(ctx.view);
  if (!['runs', 'destinations', 'taxes'].includes(currentTab)) preloadLeaflet();

  $('#mapping-tabs', ctx.view)?.addEventListener('click', (e) => {
    const tabBtn = e.target.closest('button[data-tab]');
    if (!tabBtn) return;
    const tab = tabBtn.dataset.tab;
    if (tab === currentTab) return;
    const url = new URL(location.href);
    [...HOTEL_FILTER_KEYS, ...REVIEW_FILTER_KEYS].forEach((k) => url.searchParams.delete(k));
    if (tab === 'hotels') url.searchParams.delete('tab');
    else url.searchParams.set('tab', tab);
    history.pushState(null, '', url.toString());
    repaintNav();
    ctx.query = Object.fromEntries(url.searchParams.entries());
    pageAdminMapping(ctx);
  });

  if (currentTab === 'runs') {
    await renderRunsTab(ctx);
    return;
  }
  if (currentTab === 'taxes') {
    await renderTaxTab(ctx);
    return;
  }
  if (currentTab === 'review') {
    const banner = loadRunsBanner(ctx);
    await renderReviewTab(ctx);
    await banner;
    return;
  }
  if (currentTab === 'destinations') {
    const banner = loadRunsBanner(ctx);
    await renderDestinationTab(ctx);
    await banner;
    return;
  }

  const bannerDone = loadRunsBanner(ctx);
  await loadMappingStats(ctx, currentTab === 'hotels' ? 'hotel' : 'room');
  if (ctx.isStale()) return;

  if (currentTab === 'hotels') {
    await renderHotelTab(ctx);
  } else {
    await renderRoomTab(ctx);
  }
  await bannerDone;
}

/* ==========================================================================
   Taxes tab (internal/taxlabel, migration 0081)
   ----------------------------------------------------------------------------
   Our tax types are the canonical side, a supplier's line name the member:
   a name is mapped to one type, a type holds any number of names. Partners
   receive the type code and category (tax_lines[].type / .category) beside
   the supplier's raw name; retail agencies read the type's name. A type code
   is part of the partner contract, so it never changes once created.
   ========================================================================== */

const TAX_CATEGORIES = {
  tax: 'Tax', service_fee: 'Service fee', property_fee: 'Property fee', resort_fee: 'Resort fee', other: 'Other',
};
const TAX_NOTICES = { '': 'None', tax_recovery: 'Tax recovery (Expedia disclaimer)' };
const taxRun = async (fn, ok) => {
  try {
    const res = await fn();
    if (ok) toast(ok);
    return res || true;
  } catch (err) {
    toast((err && err.message) || 'The request failed.', 'danger');
    return null;
  }
};
const opts = (pairs, selected) =>
  pairs.map(([v, l]) => `<option value="${esc(v)}"${v === selected ? ' selected' : ''}>${esc(l)}</option>`).join('');

async function renderTaxTab(ctx) {
  const body = $('#taxes-body', ctx.view);
  let data;
  try {
    data = await api.admin.taxMapping();
  } catch (err) {
    if (ctx.isStale()) return;
    body.innerHTML = errorState(err, { retryLabel: 'Load the tax mapping again' });
    $('[data-retry]', body)?.addEventListener('click', () => renderTaxTab(ctx));
    return;
  }
  if (ctx.isStale()) return;
  const reload = () => renderTaxTab(ctx);
  const types = data.types || [];
  const mappings = data.mappings || [];
  const notices = Object.fromEntries((data.notices || []).map((n) => [n.supplier_code, n.notice]));
  const unmapped = data.unmapped || [];
  const categories = data.categories || Object.keys(TAX_CATEGORIES);
  const noticeCodes = ['', ...(data.notice_codes || [])];
  const typeOptions = (selected) => opts(types.map((t) => [t.code, `${t.label_en} (${t.code})`]), selected);
  const suppliers = [...new Set([...mappings.map((m) => m.supplier_code), ...Object.keys(notices)])].sort();
  const catLabel = (c) => TAX_CATEGORIES[c] || c;
  const typeName = Object.fromEntries(types.map((t) => [t.code, t.label_en]));

  const unmappedCard = unmapped.length ? `
    <div class="ab-card ab-card--pad ab-stack-3">
      ${sectionHead('Seen without a mapping', `${esc(fmtNumber(unmapped.length))} name${unmapped.length === 1 ? '' : 's'}`)}
      <p class="ab-body-sm ab-muted">Names a supplier sent that no mapping knows. Until mapped, partners get no type and agencies read the raw name.</p>
      <div class="ab-tablewrap"><table class="ab-table">
        <thead><tr><th scope="col">Supplier</th><th scope="col">Supplier name</th><th scope="col">Last seen</th><th scope="col">Seen</th><th scope="col">Map to</th><th scope="col"></th></tr></thead>
        <tbody>${unmapped.map((u, i) => `<tr>
          <td data-label="Supplier"><span class="ab-mono">${esc(u.supplier_code)}</span></td>
          <td data-label="Supplier name"><span class="ab-mono">${esc(u.name)}</span></td>
          <td data-label="Last seen">${esc(fmtDateTime(u.last_seen_at))}</td>
          <td data-label="Seen">${esc(fmtNumber(u.seen_count))}</td>
          <td data-label="Map to"><select class="ab-input" data-unmapped-type="${i}" aria-label="Tax type for ${esc(u.name)}">
            <option value="">Choose a type…</option>${typeOptions('')}</select></td>
          <td data-label=""><div class="ab-btnrow">
            <button type="button" class="ab-btn ab-btn--brand ab-btn--sm" data-unmapped-map="${i}">${icon('tag')}<span>Map</span></button>
            <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-unmapped-new="${i}">${icon('plus')}<span>New type</span></button>
            <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-unmapped-dismiss="${i}" aria-label="Dismiss ${esc(u.name)}">${icon('x')}</button>
          </div></td></tr>`).join('')}</tbody></table></div>
    </div>` : '';

  const typesCard = `
    <div class="ab-card ab-card--pad ab-stack-3">
      ${sectionHead('Our tax types', `${esc(fmtNumber(types.length))} type${types.length === 1 ? '' : 's'}`)}
      <p class="ab-body-sm ab-muted">The code is what partners receive in <span class="ab-mono">tax_lines[].type</span>; it cannot be changed once created. A type with names mapped to it cannot be deleted.</p>
      ${types.length ? `<div class="ab-tablewrap"><table class="ab-table">
        <thead><tr><th scope="col">Code</th><th scope="col">Category</th><th scope="col">English</th><th scope="col">Turkish</th><th scope="col">Names</th><th scope="col"></th></tr></thead>
        <tbody>${types.map((t) => `<tr>
          <td data-label="Code"><span class="ab-mono">${esc(t.code)}</span></td>
          <td data-label="Category">${esc(catLabel(t.category))}</td>
          <td data-label="English">${esc(t.label_en)}</td>
          <td data-label="Turkish">${esc(t.label_tr)}</td>
          <td data-label="Names">${esc(fmtNumber(t.mapped))}</td>
          <td data-label=""><div class="ab-btnrow">
            <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-type-edit="${esc(t.code)}" aria-label="Edit ${esc(t.code)}">${icon('pencil')}</button>
            <button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-type-delete="${esc(t.code)}" aria-label="Delete ${esc(t.code)}"${t.mapped ? ' disabled title="Names are mapped to this type"' : ''}>${icon('trash')}</button>
          </div></td></tr>`).join('')}</tbody></table></div>`
    : emptyState('No tax types', 'Create a type, then map supplier names to it.', 'receipt')}
    </div>`;

  const supplierCards = suppliers.map((sup) => {
    const rows = mappings.filter((m) => m.supplier_code === sup);
    return `
    <div class="ab-card ab-card--pad ab-stack-3">
      ${sectionHead(`Supplier: ${sup}`, `${esc(fmtNumber(rows.length))} name${rows.length === 1 ? '' : 's'}`)}
      <div class="ab-field ab-field--inline">
        <label for="tn-${esc(sup)}">Notice</label>
        <select class="ab-input" style="max-width:360px" id="tn-${esc(sup)}" data-notice="${esc(sup)}">${opts(noticeCodes.map((n) => [n, TAX_NOTICES[n] ?? n]), notices[sup] || '')}</select>
      </div>
      ${rows.length ? `<div class="ab-tablewrap"><table class="ab-table">
        <thead><tr><th scope="col">Supplier name</th><th scope="col">Our type</th><th scope="col">Updated</th><th scope="col"></th></tr></thead>
        <tbody>${rows.map((m) => `<tr>
          <td data-label="Supplier name"><span class="ab-mono">${esc(m.name)}</span></td>
          <td data-label="Our type"><select class="ab-input" data-remap="${esc(sup)}" data-name="${esc(m.name)}" aria-label="Tax type for ${esc(m.name)}">${typeOptions(m.tax_type)}</select></td>
          <td data-label="Updated"><span class="ab-caption ab-muted">${esc(m.updated_by || '')}${m.updated_at ? `<br>${esc(fmtDateTime(m.updated_at))}` : ''}</span></td>
          <td data-label=""><button type="button" class="ab-btn ab-btn--ghost ab-btn--sm" data-unmap="${esc(sup)}" data-name="${esc(m.name)}" aria-label="Unmap ${esc(m.name)}">${icon('trash')}</button></td>
          </tr>`).join('')}</tbody></table></div>` : '<p class="ab-body-sm ab-muted">No names mapped yet.</p>'}
    </div>`;
  }).join('');

  body.innerHTML = unmappedCard + typesCard + supplierCards;

  const openTypeDialog = (t, then) => {
    const editing = Boolean(t && t.label_en);
    const overlay = openOverlay({
      title: editing ? `Edit tax type — ${t.code}` : 'New tax type',
      body: `<div class="ab-stack-3">
        <div class="ab-field">
          <label for="tt-code">Code</label>
          <input class="ab-input ab-mono" id="tt-code" autocomplete="off" maxlength="64" value="${esc(t?.code || '')}"${editing ? ' readonly' : ' data-autofocus'}>
          <p class="ab-caption ab-muted">a-z, 0-9 and _ (e.g. city_tax). Partners receive it; it cannot be changed later.</p>
        </div>
        <div class="ab-field">
          <label for="tt-category">Category</label>
          <select class="ab-input" id="tt-category">${opts(categories.map((c) => [c, catLabel(c)]), t?.category || 'tax')}</select>
        </div>
        <div class="ab-field"><label for="tt-en">English name</label>
          <input class="ab-input" id="tt-en" maxlength="120" value="${esc(t?.label_en || '')}"${editing ? ' data-autofocus' : ''}></div>
        <div class="ab-field"><label for="tt-tr">Turkish name</label>
          <input class="ab-input" id="tt-tr" maxlength="120" value="${esc(t?.label_tr || '')}"></div>
      </div>`,
      footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
               <button type="button" class="ab-btn ab-btn--brand" id="tt-save">${icon('save')}<span>Save type</span></button>`,
    });
    $('#tt-save', overlay.surface).addEventListener('click', async () => {
      const v = (id) => $(id, overlay.surface).value.trim();
      const code = v('#tt-code').toLowerCase();
      if (!code || !v('#tt-en') || !v('#tt-tr')) {
        toast('Code and both names are required.', 'danger');
        return;
      }
      const ok = await taxRun(() => api.admin.saveTaxType(code, { category: v('#tt-category'), label_en: v('#tt-en'), label_tr: v('#tt-tr') }), 'Tax type saved.');
      if (!ok) return;
      overlay.close();
      if (then) await then(code);
      reload();
    });
  };

  const openMapDialog = () => {
    const overlay = openOverlay({
      title: 'Map a supplier name',
      body: `<div class="ab-stack-3">
        <div class="ab-field"><label for="tm-supplier">Supplier profile code</label>
          <input class="ab-input ab-mono" id="tm-supplier" list="tm-codes" autocomplete="off" maxlength="64" data-autofocus>
          <datalist id="tm-codes">${suppliers.map((c) => `<option value="${esc(c)}"></option>`).join('')}</datalist></div>
        <div class="ab-field"><label for="tm-name">Supplier name</label>
          <input class="ab-input ab-mono" id="tm-name" autocomplete="off" maxlength="120">
          <p class="ab-caption ab-muted">Exactly as the supplier sends it (matched case-insensitively), e.g. mandatory_tax.</p></div>
        <div class="ab-field"><label for="tm-type">Our tax type</label>
          <select class="ab-input" id="tm-type">${typeOptions('')}</select></div>
      </div>`,
      footer: `<button type="button" class="ab-btn ab-btn--outline" data-close>Cancel</button>
               <button type="button" class="ab-btn ab-btn--brand" id="tm-save">${icon('tag')}<span>Map</span></button>`,
    });
    $('#tm-save', overlay.surface).addEventListener('click', async () => {
      const v = (id) => $(id, overlay.surface).value.trim();
      if (!v('#tm-supplier') || !v('#tm-name') || !v('#tm-type')) {
        toast('Supplier, name and type are required.', 'danger');
        return;
      }
      if (await taxRun(() => api.admin.saveTaxNameMapping({ supplier_code: v('#tm-supplier'), name: v('#tm-name'), tax_type: v('#tm-type') }), 'Name mapped.')) {
        overlay.close();
        reload();
      }
    });
  };

  $('#btn-tax-map', ctx.view)?.addEventListener('click', openMapDialog);
  $('#btn-tax-type', ctx.view)?.addEventListener('click', () => openTypeDialog(null));
  const all = (sel) => [...body.querySelectorAll(sel)];

  all('[data-unmapped-map]').forEach((b) => b.addEventListener('click', async () => {
    const u = unmapped[Number(b.dataset.unmappedMap)];
    const type = body.querySelector(`[data-unmapped-type="${b.dataset.unmappedMap}"]`).value;
    if (!type) {
      toast('Choose a tax type first.', 'danger');
      return;
    }
    if (await taxRun(() => api.admin.saveTaxNameMapping({ supplier_code: u.supplier_code, name: u.name, tax_type: type }), `Mapped to ${typeName[type] || type}.`)) reload();
  }));
  all('[data-unmapped-new]').forEach((b) => b.addEventListener('click', () => {
    const u = unmapped[Number(b.dataset.unmappedNew)];
    openTypeDialog({ code: u.name.replace(/[^a-z0-9_]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 64), category: 'tax' }, (code) =>
      taxRun(() => api.admin.saveTaxNameMapping({ supplier_code: u.supplier_code, name: u.name, tax_type: code }), 'Name mapped to the new type.'));
  }));
  all('[data-unmapped-dismiss]').forEach((b) => b.addEventListener('click', async () => {
    const u = unmapped[Number(b.dataset.unmappedDismiss)];
    if (await taxRun(() => api.admin.dismissUnmappedTaxName(u.supplier_code, u.name), 'Dismissed. It comes back if the supplier sends it again.')) reload();
  }));
  all('[data-type-edit]').forEach((b) => b.addEventListener('click', () =>
    openTypeDialog(types.find((t) => t.code === b.dataset.typeEdit))));
  all('[data-type-delete]').forEach((b) => b.addEventListener('click', () => openConfirm({
    title: `Delete ${b.dataset.typeDelete}?`,
    body: 'Partners that already received this code keep it on past bookings. Only a type with no names mapped to it can be deleted.',
    confirmLabel: 'Delete type',
    onConfirm: async () => {
      if (await taxRun(() => api.admin.deleteTaxType(b.dataset.typeDelete), 'Tax type deleted.')) reload();
    },
  })));
  all('[data-remap]').forEach((sel) => sel.addEventListener('change', async () => {
    if (await taxRun(() => api.admin.saveTaxNameMapping({ supplier_code: sel.dataset.remap, name: sel.dataset.name, tax_type: sel.value }), `Mapped to ${typeName[sel.value] || sel.value}.`)) reload();
  }));
  all('[data-unmap]').forEach((b) => b.addEventListener('click', () => openConfirm({
    title: `Unmap ${b.dataset.name}?`,
    body: 'Partners will get no type for this name and agencies will read it raw until it is mapped again.',
    confirmLabel: 'Unmap',
    onConfirm: async () => {
      if (await taxRun(() => api.admin.deleteTaxNameMapping(b.dataset.unmap, b.dataset.name), 'Name unmapped.')) reload();
    },
  })));
  all('[data-notice]').forEach((sel) => sel.addEventListener('change', async () => {
    if (await taxRun(() => api.admin.setTaxSupplierNotice(sel.dataset.notice, sel.value), 'Notice saved.')) reload();
  }));
}

async function renderRunsTab(ctx) {
  const listEl = $('#runs-list', ctx.view);
  const load = async () => {
    try {
      const res = await api.admin.mappingRuns(100);
      if (ctx.isStale()) return;
      $('#runs-banner', ctx.view).innerHTML = runsBannerHTML(res);
      listEl.innerHTML = runsTableHTML(res);
      $('#runs-refreshed', ctx.view).textContent = `Refreshed ${fmtDateTime(new Date().toISOString())}`;
    } catch (err) {
      if (!ctx.isStale()) listEl.innerHTML = errorState({ title: 'Could not load batch runs', body: err.message });
    }
  };
  $('#btn-refresh-runs', ctx.view)?.addEventListener('click', load);
  await load();
}

async function renderHotelTab(ctx) {
  const listEl = $('#proposals-list', ctx.view);
  const countEl = $('#prop-count', ctx.view);
  const pagerEl = $('#proposals-pager', ctx.view);
  const filtersEl = $('#proposals-filters', ctx.view);
  const PAGE_SIZE = 25;
  const filters = {};
  HOTEL_FILTER_KEYS.forEach((k) => { if (ctx.query?.[k]) filters[k] = ctx.query[k]; });
  let offset = 0;
  let proposals = [];
  let proposalsByID = new Map();
  let total = 0;

  function syncURL() {
    const url = new URL(location.href);
    HOTEL_FILTER_KEYS.forEach((k) => {
      if (filters[k]) url.searchParams.set(k, filters[k]);
      else url.searchParams.delete(k);
    });
    history.replaceState(null, '', url.toString());
  }

  function renderPager() {
    const pages = Math.max(1, Math.ceil(total / PAGE_SIZE));
    const page = Math.floor(offset / PAGE_SIZE);
    if (total <= PAGE_SIZE) {
      pagerEl.innerHTML = '';
      return;
    }
    const start = offset + 1;
    const end = Math.min(total, offset + proposals.length);
    pagerEl.innerHTML = `<div class="ab-pager">
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-prev${page === 0 ? ' disabled' : ''}>Previous</button>
      <span class="ab-pager-info">${start}–${end} of ${fmtNumber(total)} · page ${page + 1} of ${fmtNumber(pages)}</span>
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-next${page >= pages - 1 ? ' disabled' : ''}>Next</button>
    </div>`;
    $('[data-page-prev]', pagerEl)?.addEventListener('click', () => { offset = Math.max(0, offset - PAGE_SIZE); load(); });
    $('[data-page-next]', pagerEl)?.addEventListener('click', () => { offset += PAGE_SIZE; load(); });
  }

  async function load() {
    listEl.setAttribute('aria-busy', 'true');
    try {
      const res = await api.admin.mappingProposals('pending', { ...filters, limit: PAGE_SIZE, offset });
      if (ctx.isStale()) return;
      proposals = res.proposals || [];
      proposalsByID = new Map(proposals.map((proposal) => [String(proposal.id), proposal]));
      total = res.total ?? proposals.length;
      if (!proposals.length && offset > 0 && total > 0) {
        offset = Math.max(0, Math.floor((total - 1) / PAGE_SIZE) * PAGE_SIZE);
        return load();
      }
      filtersEl.innerHTML = hotelFiltersHTML(filters, res.facets);
      const filtered = Object.keys(filters).some((k) => k !== 'sort' && filters[k]);
      countEl.textContent = `${fmtNumber(total)} ${filtered ? 'matching' : 'pending'}`;
      if (!proposals.length) {
        listEl.innerHTML = emptyState({
          icon: 'check',
          title: filtered ? 'Nothing matches these filters' : 'All caught up',
          body: filtered ? 'Clear a filter to see more of the queue.' : 'There are no pending mapping proposals waiting for operator decision.',
        });
        pagerEl.innerHTML = '';
        return;
      }
      listEl.innerHTML = proposals.map(hotelProposalCardHTML).join('');
      renderPager();
    } catch (err) {
      if (!ctx.isStale()) listEl.innerHTML = errorState({ title: 'Could not load proposals', body: err.message });
    } finally {
      listEl.removeAttribute('aria-busy');
    }
  }

  filtersEl.addEventListener('change', (e) => {
    const sel = e.target.closest('select');
    if (!sel) return;
    if (sel.value && !(sel.name === 'sort' && sel.value === 'score')) filters[sel.name] = sel.value;
    else delete filters[sel.name];
    offset = 0;
    syncURL();
    load();
  });

  listEl.addEventListener('click', async (e) => {
    const mapButton = e.target.closest('button[data-view-map]');
    if (mapButton) {
      const proposal = proposalsByID.get(mapButton.dataset.viewMap);
      if (proposal) openProposalMap(proposal);
      return;
    }

    const btn = e.target.closest('button[data-decide]');
    if (!btn) return;
    const card = btn.closest('[data-prop-id]');
    const id = card ? card.dataset.propId : null;
    const action = btn.dataset.decide;
    if (!id) return;

    btn.disabled = true;
    try {
      await api.admin.decideMappingProposal(id, { action });
      toast(`Proposal #${id} ${action === 'accept' ? 'accepted and merged' : 'rejected; the sweep will not propose this pair again'}.`, 'success');
      announce(`Proposal ${id} ${action}ed.`);
      // Re-read the page: the queue moved under the operator, and a merge
      // can retire other proposals naming either hotel.
      await load();
    } catch (err) {
      toast(`Failed to update proposal: ${err.message}`, 'danger');
      btn.disabled = false;
    }
  });

  /* "Merge all": every pending proposal at or above 95% that the current
     filters select, merged server-side 200 at a time until none is left. */
  $('#btn-merge-all', ctx.view)?.addEventListener('click', async (e) => {
    const btn = e.currentTarget;
    const selection = {};
    ['leg', 'class', 'mutual', 'members'].forEach((k) => { if (filters[k]) selection[k] = filters[k]; });
    let count;
    try {
      const res = await api.admin.mappingProposals('pending', { ...selection, min_score: MERGE_ALL_MIN_SCORE, limit: 1 });
      count = res.total ?? 0;
    } catch (err) {
      toast(`Could not count the proposals: ${err.message}`, 'danger');
      return;
    }
    if (!count) {
      toast('No pending proposal at or above 95% matches these filters.', 'info');
      return;
    }
    const filtered = Object.keys(selection).length > 0;
    openConfirm({
      title: `Merge ${fmtNumber(count)} hotel proposal${count === 1 ? '' : 's'}?`,
      body: `Every pending proposal at or above 95%${filtered ? ' that the current filters select' : ''} will be accepted and its two hotels merged. A merge cannot be undone as a whole; a wrong member can be detached later from Review merges.`,
      confirmLabel: 'Merge all',
      confirmIcon: 'zap',
      irreversible: true,
      onConfirm: async () => {
        const label = btn.querySelector('span');
        btn.disabled = true;
        let accepted = 0;
        let skipped = 0;
        let failed = 0;
        try {
          for (;;) {
            const res = await api.admin.acceptAllMappingProposals({ ...selection, min_score: MERGE_ALL_MIN_SCORE });
            accepted += res.accepted;
            skipped += res.skipped;
            failed += res.failed;
            if (label) label.textContent = `Merged ${fmtNumber(accepted)} of ${fmtNumber(count)}…`;
            if (!res.accepted || res.remaining <= 0) break;
          }
          toast(`Merged ${fmtNumber(accepted)} proposals${skipped ? `, ${fmtNumber(skipped)} could not be merged as they stand` : ''}${failed ? `, ${fmtNumber(failed)} failed` : ''}.`, failed ? 'warning' : 'success');
          announce(`Merged ${accepted} proposals.`);
        } catch (err) {
          toast(`Merge all stopped after ${fmtNumber(accepted)}: ${err.message}`, 'danger');
        } finally {
          btn.disabled = false;
          if (label) label.textContent = 'Merge all ≥ 95%';
          offset = 0;
          await load();
        }
      },
    });
  });

  await load();
}

/* --- Review merges: the hotels the system already merged ------------------ */

const MERGE_ALL_MIN_SCORE = 0.95;
const REVIEW_FILTER_KEYS = ['class', 'names'];
const REVIEW_NAME_BELOW = 0.4;
const REVIEW_NAME_OPTIONS = [
  ['differ', 'Names do not corroborate (trigram < 0.40)'],
  ['any', 'Any names'],
];

function reviewFiltersHTML(filters, facets) {
  const classOptions = [['', 'Every class'], ...Object.keys(CLASS_LABELS).map((c) => [c, CLASS_LABELS[c]])];
  return `
    <form class="map-filters" aria-label="Filter the merged hotels">
      ${selectHTML('class', 'Evidence class', classOptions, filters.class || '', facets?.classes)}
      ${selectHTML('names', 'Names', REVIEW_NAME_OPTIONS, filters.names || 'differ')}
    </form>`;
}

/** One merged hotel: the proposal that merged it and every member it holds now, each detachable. */
function reviewCardHTML(p) {
  const survivorMembers = (p.members_a || []).length ? p.members_a : (p.members_b || []);
  const survivorID = (p.members_a || []).length ? p.id_a : p.id_b;
  const scorePct = (p.score * 100).toFixed(1);
  const detachable = survivorMembers.length > 1;
  return `
    <article class="ab-card ab-card--pad ab-stack-4 map-proposal" data-prop-id="${esc(p.id)}">
      <div class="ab-inline" style="gap:var(--space-2); flex-wrap:wrap">
        <strong class="ab-mono" style="font-size:var(--fs-sm)">Proposal #${esc(p.id)}</strong>
        <strong class="ab-badge ab-badge--success ab-proposal-score">${esc(scorePct)}<span>%</span></strong>
        ${classBadge(p.class)}
        <span class="ab-caption ab-muted">merged into <span class="ab-mono">${esc(survivorID)}</span> · ${fmtDate(p.created_at)}</span>
      </div>
      ${survivorMembers.length ? `<ul class="map-members">${survivorMembers.map((m) => `
        <li class="map-member">
          <div class="map-member-head">
            <span class="ab-badge ab-badge--outline">${esc((m.supplier || '?').toUpperCase())}</span>
            <span class="ab-caption ab-mono">${esc(m.code || '—')}</span>
            ${detachable ? `<button type="button" class="ab-btn ab-btn--sm ab-btn--outline" data-detach="${esc(m.property_id)}" data-detach-name="${esc(m.name || m.code || '')}" style="margin-left:auto">${icon('x')}<span>Detach</span></button>` : ''}
          </div>
          <div class="map-member-name">${esc(m.name || '—')}</div>
          <div class="ab-caption">${icon('map-pin', 'ab-i--xs')} ${esc([m.address, m.city, m.country].filter(Boolean).join(', ') || 'No address')}</div>
          <div class="ab-caption ab-muted map-member-meta">
            ${Number.isFinite(m.latitude) && Number.isFinite(m.longitude) ? `<span>${esc(`${m.latitude.toFixed(5)}°, ${m.longitude.toFixed(5)}°`)}</span>` : '<span>no coordinates</span>'}
            ${m.phone ? `<span>${icon('phone', 'ab-i--xs')} ${esc(m.phone)}</span>` : ''}
          </div>
        </li>`).join('')}</ul>` : '<p class="ab-caption ab-muted">This hotel no longer exists as merged (it was merged again or split).</p>'}
    </article>`;
}

async function renderReviewTab(ctx) {
  const listEl = $('#proposals-list', ctx.view);
  const countEl = $('#prop-count', ctx.view);
  const pagerEl = $('#proposals-pager', ctx.view);
  const filtersEl = $('#review-filters', ctx.view);
  const PAGE_SIZE = 25;
  const filters = { class: 'phone_corroborated', names: 'differ' };
  REVIEW_FILTER_KEYS.forEach((k) => { if (ctx.query?.[k] !== undefined) filters[k] = ctx.query[k]; });
  let offset = 0;
  let total = 0;

  function query() {
    const q = { limit: PAGE_SIZE, offset };
    if (filters.class) q.class = filters.class;
    if (filters.names !== 'any') q.name_below = REVIEW_NAME_BELOW;
    return q;
  }

  async function load() {
    listEl.setAttribute('aria-busy', 'true');
    try {
      const res = await api.admin.mappingProposals('auto_applied', query());
      if (ctx.isStale()) return;
      const proposals = res.proposals || [];
      total = res.total ?? proposals.length;
      filtersEl.innerHTML = reviewFiltersHTML(filters, res.facets);
      countEl.textContent = `${fmtNumber(total)} merged`;
      if (!proposals.length) {
        listEl.innerHTML = emptyState({ icon: 'check', title: 'Nothing to review', body: 'No automatic merge matches these filters.' });
        pagerEl.innerHTML = '';
        return;
      }
      listEl.innerHTML = proposals.map(reviewCardHTML).join('');
      const pages = Math.max(1, Math.ceil(total / PAGE_SIZE));
      const page = Math.floor(offset / PAGE_SIZE);
      pagerEl.innerHTML = total <= PAGE_SIZE ? '' : `<div class="ab-pager">
        <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-prev${page === 0 ? ' disabled' : ''}>Previous</button>
        <span class="ab-pager-info">page ${page + 1} of ${fmtNumber(pages)}</span>
        <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-next${page >= pages - 1 ? ' disabled' : ''}>Next</button>
      </div>`;
      $('[data-page-prev]', pagerEl)?.addEventListener('click', () => { offset = Math.max(0, offset - PAGE_SIZE); load(); });
      $('[data-page-next]', pagerEl)?.addEventListener('click', () => { offset += PAGE_SIZE; load(); });
    } catch (err) {
      if (!ctx.isStale()) listEl.innerHTML = errorState({ title: 'Could not load merged hotels', body: err.message });
    } finally {
      listEl.removeAttribute('aria-busy');
    }
  }

  filtersEl.addEventListener('change', (e) => {
    const sel = e.target.closest('select');
    if (!sel) return;
    filters[sel.name] = sel.value;
    offset = 0;
    const url = new URL(location.href);
    REVIEW_FILTER_KEYS.forEach((k) => url.searchParams.set(k, filters[k] || ''));
    history.replaceState(null, '', url.toString());
    load();
  });

  listEl.addEventListener('click', (e) => {
    const btn = e.target.closest('button[data-detach]');
    if (!btn) return;
    const propertyID = btn.dataset.detach;
    openConfirm({
      title: 'Detach this property?',
      body: `“${btn.dataset.detachName}” will leave this hotel and get a canonical hotel of its own, with its rooms. The pair is recorded as rejected, so no sweep merges it back.`,
      confirmLabel: 'Detach',
      confirmIcon: 'x',
      onConfirm: async () => {
        btn.disabled = true;
        try {
          const res = await api.admin.detachHotelMember({ property_id: propertyID, reason: 'review merges' });
          toast(`Detached into ${res.new_hotel_id} with ${fmtNumber(res.rooms_moved)} room${res.rooms_moved === 1 ? '' : 's'}.`, 'success');
          announce('Property detached.');
          await load();
        } catch (err) {
          toast(`Could not detach: ${err.message}`, 'danger');
          btn.disabled = false;
        }
      },
    });
  });

  await load();
}

async function renderRoomTab(ctx) {
  try {
    const res = await api.admin.roomMappingProposals('pending');
    const listEl = $('#proposals-list', ctx.view);
    const countEl = $('#prop-count', ctx.view);
    const pagerEl = $('#proposals-pager', ctx.view);
    const proposals = res.proposals || [];
    const PAGE_SIZE = 25;
    let page = 0;

    countEl.textContent = `${fmtNumber(res.returned ?? proposals.length)} of ${fmtNumber(res.total ?? proposals.length)} pending`;

    function renderPager() {
      const total = proposals.length;
      const pages = Math.max(1, Math.ceil(total / PAGE_SIZE));
      if (total <= PAGE_SIZE) {
        pagerEl.innerHTML = '';
        return;
      }
      const start = page * PAGE_SIZE + 1;
      const end = Math.min(total, (page + 1) * PAGE_SIZE);
      pagerEl.innerHTML = `<div class="ab-pager">
        <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-prev${page === 0 ? ' disabled' : ''}>Previous</button>
        <span class="ab-pager-info">${start}–${end} of ${total} pending · page ${page + 1} of ${pages}</span>
        <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-next${page >= pages - 1 ? ' disabled' : ''}>Next</button>
      </div>`;
      $('[data-page-prev]', pagerEl)?.addEventListener('click', () => { page = Math.max(0, page - 1); renderPage(); });
      $('[data-page-next]', pagerEl)?.addEventListener('click', () => { page = Math.min(pages - 1, page + 1); renderPage(); });
    }

    function renderPage() {
      if (!proposals.length) {
        listEl.innerHTML = emptyState({
          icon: 'check',
          title: 'All caught up',
          body: 'There are no pending room mapping proposals waiting for operator decision.',
        });
        pagerEl.innerHTML = '';
        return;
      }
      listEl.innerHTML = proposals.slice(page * PAGE_SIZE, page * PAGE_SIZE + PAGE_SIZE).map(roomProposalCardHTML).join('');
      renderPager();
    }

    renderPage();

    $('#btn-run-room-proposals', ctx.view)?.addEventListener('click', async (e) => {
      const btn = e.currentTarget;
      btn.disabled = true;
      btn.textContent = 'Running proposals...';
      try {
        const summary = await api.admin.runRoomMappingProposals();
        toast(`Proposals queued: ${summary.similar || 0} similar, ${summary.ambiguous || 0} ambiguous. ${summary.would_apply || 0} pairs at or above 95% are left to the sweep (-mode match-rooms).`, 'success');
        pageAdminMapping(ctx);
      } catch (err) {
        toast(`Failed to run proposals: ${err.message}`, 'danger');
        btn.disabled = false;
        btn.textContent = 'Run room proposals';
      }
    });

    listEl.addEventListener('click', async (e) => {
      const btn = e.target.closest('button[data-decide]');
      if (!btn) return;
      const card = btn.closest('[data-room-prop-id]');
      const id = card ? card.dataset.roomPropId : null;
      const action = btn.dataset.decide;
      if (!id) return;

      btn.disabled = true;
      try {
        await api.admin.decideMappingProposal(id, { action });
        toast(`Room proposal #${id} ${action}ed successfully.`, 'success');
        const idx = proposals.findIndex((pp) => String(pp.id) === id);
        if (idx >= 0) proposals.splice(idx, 1);
        countEl.textContent = `${proposals.length} pending`;
        if (page > 0 && page * PAGE_SIZE >= proposals.length) page -= 1;
        renderPage();
      } catch (err) {
        toast(`Failed to update proposal: ${err.message}`, 'danger');
        btn.disabled = false;
      }
    });
  } catch (err) {
    $('#proposals-list', ctx.view).innerHTML = errorState({
      title: 'Could not load room proposals',
      body: err.message,
    });
  }
}

/* Human labels for the destination sweep's hold signals
   (internal/matching/destinations.go). zone_name and hotel_containment are on
   every row and say nothing an operator can act on, so they get no chip. */
const DESTINATION_SIGNAL_LABELS = {
  few_hotels: { label: 'Few hotels', title: 'Fewer than 3 of the zone’s merged hotels — too little evidence to merge automatically' },
  contested: { label: 'Contested', title: 'Another region of the same name holds nearly as many of the zone’s hotels' },
  target_contested: { label: 'Another zone wants it', title: 'Another Juniper zone has more votes for this destination' },
};

function destinationProposalCardHTML(p) {
  const zone = p.zone || {};
  const target = p.target || {};
  const scorePct = (p.score * 100).toFixed(1);
  const variant = p.score >= 0.9 ? 'success' : (p.score >= 0.75 ? 'brand' : 'warning');
  const band = p.score >= 0.9 ? 'high' : (p.score >= 0.75 ? 'mid' : 'low');
  const chips = (p.signals || [])
    .filter((s) => DESTINATION_SIGNAL_LABELS[s])
    .map((s) => `<span class="ab-badge ab-badge--warning" title="${esc(DESTINATION_SIGNAL_LABELS[s].title)}">${icon('alert-triangle', 'ab-i--xs')} ${esc(DESTINATION_SIGNAL_LABELS[s].label)}</span>`)
    .join('');
  const side = (label, name, meta, id) => `
    <div class="ab-stack-2" style="background:var(--surface-card); padding:var(--space-3); border-radius:var(--radius-sm); border:1px solid var(--border-subtle); min-width:0">
      <span class="ab-caption ab-muted">${esc(label)}</span>
      <h3 style="font-size:var(--fs-md); margin:0; font-weight:var(--fw-bold); overflow-wrap:anywhere">${esc(name || '—')}</h3>
      ${meta ? `<p class="ab-caption ab-muted" style="margin:0">${meta}</p>` : ''}
      <span class="ab-caption ab-mono ab-muted">${esc(id || '—')}</span>
    </div>`;
  const targetMeta = [target.type, target.country_code].filter(Boolean).map((v) => esc(v)).join(' · ');
  return `
    <article class="ab-card ab-card--pad ab-stack-4 map-proposal map-proposal--${band}" data-dest-prop-id="${esc(p.id)}">
      <div style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:var(--space-2)">
        <div class="ab-inline" style="gap:var(--space-2); flex-wrap:wrap">
          <strong style="font-size:var(--fs-md)">${esc(zone.name || zone.destination_id || '—')}</strong>
          <span class="ab-caption ab-muted ab-mono">Proposal #${esc(p.id)}</span>
          <strong class="ab-badge ab-badge--${variant} ab-proposal-score" title="Share of the zone’s merged hotels inside the region">${esc(scorePct)}<span>%</span></strong>
          ${chips}
        </div>
        <div class="ab-btnrow">
          <button type="button" class="ab-btn ab-btn--sm ab-btn--brand" data-decide="accept">${icon('check')}<span>Accept</span></button>
          <button type="button" class="ab-btn ab-btn--sm ab-btn--danger" data-decide="reject">${icon('x')}<span>Reject</span></button>
        </div>
      </div>
      <div style="display:grid; grid-template-columns:repeat(auto-fit, minmax(240px, 1fr)); gap:var(--space-4); background:var(--surface-tint); padding:var(--space-3); border-radius:var(--radius-md)">
        ${side('Juniper zone', zone.name_full || zone.name, zone.country_code ? esc(zone.country_code) : '', zone.region_id || zone.destination_id)}
        ${side('Expedia region', target.name_full || target.name, targetMeta, target.region_id || target.destination_id)}
      </div>
    </article>`;
}

async function renderDestinationTab(ctx) {
  const listEl = $('#proposals-list', ctx.view);
  const countEl = $('#prop-count', ctx.view);
  const pagerEl = $('#proposals-pager', ctx.view);
  const PAGE_SIZE = 25;
  let offset = 0;
  let total = 0;
  let proposals = [];

  function renderPager() {
    const pages = Math.max(1, Math.ceil(total / PAGE_SIZE));
    const page = Math.floor(offset / PAGE_SIZE);
    if (total <= PAGE_SIZE) {
      pagerEl.innerHTML = '';
      return;
    }
    const start = offset + 1;
    const end = Math.min(total, offset + proposals.length);
    pagerEl.innerHTML = `<div class="ab-pager">
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-prev${page === 0 ? ' disabled' : ''}>Previous</button>
      <span class="ab-pager-info">${start}–${end} of ${fmtNumber(total)} · page ${page + 1} of ${fmtNumber(pages)}</span>
      <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" data-page-next${page >= pages - 1 ? ' disabled' : ''}>Next</button>
    </div>`;
    $('[data-page-prev]', pagerEl)?.addEventListener('click', () => { offset = Math.max(0, offset - PAGE_SIZE); load(); });
    $('[data-page-next]', pagerEl)?.addEventListener('click', () => { offset += PAGE_SIZE; load(); });
  }

  async function load() {
    listEl.setAttribute('aria-busy', 'true');
    try {
      const res = await api.admin.destinationMappingProposals('pending', { limit: PAGE_SIZE, offset });
      if (ctx.isStale()) return;
      proposals = res.proposals || [];
      total = res.total ?? proposals.length;
      if (!proposals.length && offset > 0 && total > 0) {
        offset = Math.max(0, Math.floor((total - 1) / PAGE_SIZE) * PAGE_SIZE);
        return load();
      }
      countEl.textContent = `${fmtNumber(total)} pending`;
      if (!proposals.length) {
        listEl.innerHTML = emptyState({
          icon: 'check',
          title: 'All caught up',
          body: 'There are no pending destination proposals waiting for operator decision.',
        });
        pagerEl.innerHTML = '';
        return;
      }
      listEl.innerHTML = proposals.map(destinationProposalCardHTML).join('');
      renderPager();
    } catch (err) {
      if (!ctx.isStale()) listEl.innerHTML = errorState({ title: 'Could not load destination proposals', body: err.message });
    } finally {
      listEl.removeAttribute('aria-busy');
    }
  }

  listEl.addEventListener('click', async (e) => {
    const btn = e.target.closest('button[data-decide]');
    if (!btn) return;
    const card = btn.closest('[data-dest-prop-id]');
    const id = card ? card.dataset.destPropId : null;
    const action = btn.dataset.decide;
    if (!id) return;

    btn.disabled = true;
    try {
      await api.admin.decideMappingProposal(id, { action });
      toast(`Destination proposal #${id} ${action === 'accept' ? 'accepted and merged' : 'rejected; the sweep will not propose this pair again'}.`, 'success');
      announce(`Destination proposal ${id} ${action}ed.`);
      // Re-read the page: a merge can retire other proposals naming either side.
      await load();
    } catch (err) {
      toast(`Failed to update proposal: ${err.message}`, 'danger');
      btn.disabled = false;
    }
  });

  await load();
}

export async function pageAdminImports(ctx) {
  const requestedCode = new URLSearchParams(location.search).get('supplier');
  let supplier = null;
  let uploadUnavailable = false;

  if (requestedCode !== null) {
    try {
      const res = await api.admin.suppliers();
      supplier = (res.suppliers || []).find((candidate) => candidate && String(candidate.code) === requestedCode) || null;
      uploadUnavailable = !supplier;
    } catch {
      uploadUnavailable = true;
    }
  }
  if (ctx.isStale()) return;

  const supplierContext = supplier
    ? `<div id="supplier-import-context" class="ab-stack-2">
        ${alertStrip(
          `This mapping import is for ${supplier.name} (${supplier.code}).`,
          'info',
          'Supplier context',
        )}
        <p class="ab-caption"><a href="/admin/suppliers">Back to Supplier Registry</a></p>
      </div>`
    : uploadUnavailable
      ? `<div id="supplier-import-warning">${alertStrip(
          'Supplier context could not be resolved. Return to the registry and choose a supplier before uploading.',
          'warning',
          'Import unavailable',
        )}</div>`
      : '';

  ctx.view.innerHTML = `
    ${pageHead('Bulk mapping import', {
      lead: 'Upload bulk mapping spreadsheets (.csv), review every row\u2019s verdict, then merge. '
        + 'A merge cannot be undone: rolling an import back records the decision but does not separate the hotels again.',
      actions: `<a class="ab-btn ab-btn--outline" href="/admin/mapping">${icon('arrow-left')}<span>Workbench</span></a>
        <a class="ab-btn ab-btn--brand" href="/internal/v1/mapping/template" download="mapping-template.csv">${icon('download')}<span>Template</span></a>`,
    })}

    ${supplierContext}

    <div class="ab-card ab-card--pad">
      ${sectionHead('Upload a spreadsheet')}
      <p class="ab-caption" style="margin-bottom:var(--space-4)">Header format: entity_type, supplier_a, code_a, supplier_b, code_b, hotel_code_a, hotel_code_b, action, note</p>
      
      <form id="import-form" class="ab-stack-4">
        <div class="ab-field">
          <label for="csv-file">Choose CSV file</label>
          <input type="file" id="csv-file" accept=".csv" class="ab-input" required ${uploadUnavailable ? 'disabled' : ''}>
        </div>
        <div>
          <button type="submit" class="ab-btn ab-btn--brand" id="upload-btn" ${uploadUnavailable ? 'disabled' : ''}>${icon('upload')}<span>Upload & Preview</span></button>
        </div>
      </form>
      <div id="dryrun-preview" style="margin-top:var(--space-6)"></div>
    </div>
  `;

  const form = $('#import-form', ctx.view);
  const fileInput = $('#csv-file', ctx.view);
  const uploadBtn = $('#upload-btn', ctx.view);
  const preview = $('#dryrun-preview', ctx.view);

  // The upload is a dry run: POST /api/v1/admin/mapping/imports parses the file,
  // resolves both sides of every row and stores the verdicts, and applies
  // nothing. Committing is a second, explicit call — which is the whole point of
  // the screen, so the two are never folded into one button.
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const file = fileInput.files && fileInput.files[0];
    if (!file) {
      toast('Choose a CSV file first.', 'danger');
      return;
    }

    uploadBtn.disabled = true;
    preview.innerHTML = skeletonLines(3);
    try {
      // Sent as a JSON string rather than multipart: the portal's whole fetch
      // layer is JSON, and the server caps the body at 1 MiB either way.
      const csv = await file.text();
      const res = await api.admin.createMappingImport(file.name, csv);
      renderDryRun(preview, res);
      announce(`Import ${res.import_id} previewed: ${(res.summary || {}).ok || 0} of ${res.total_rows} rows ready to merge.`);
    } catch (err) {
      preview.innerHTML = errorState({
        title: 'Could not read this spreadsheet',
        body: err.message,
      });
    } finally {
      uploadBtn.disabled = false;
    }
  });
}

/* Verdict -> badge variant. `ok` is the only one that merges anything, and
   `conflict` is the only one an operator can promote (with force), so those two
   are the only ones that get a colour. */
const VERDICT_VARIANT = {
  ok: 'brand',
  conflict: 'warning',
  already_linked: 'outline',
  duplicate_in_file: 'outline',
  not_found_a: 'outline',
  not_found_b: 'outline',
};

function renderDryRun(host, res) {
  const summary = res.summary || {};
  const rows = res.rows || [];
  const conflicts = summary.conflict || 0;
  const applicable = summary.ok || 0;

  host.innerHTML = `
    ${alertStrip(
      `${fmtNumber(applicable)} of ${fmtNumber(res.total_rows)} rows are ready to merge. Nothing has been applied yet.`,
      applicable ? 'info' : 'warning',
      `Import #${res.import_id}`,
    )}
    <div class="ab-sec ab-sec--tight" style="margin-top:var(--space-4)">
      <span class="ab-sec-title">Dry-run preview</span>
      <span class="ab-sec-rule"></span>
      <span class="ab-sec-aside"><span class="ab-caption" id="import-counts">${['ok', 'conflict', 'already_linked', 'not_found', 'duplicate']
        .map((k) => `${esc(k)} ${fmtNumber(summary[k] || 0)}`)
        .join(' · ')}</span></span>
    </div>
    <div class="ab-tablewrap">
      <table class="ab-table">
        <thead>
          <tr><th>Line</th><th>Type</th><th>Side A</th><th>Side B</th><th>Verdict</th><th>Detail</th></tr>
        </thead>
        <tbody>
          ${rows.map((r) => `
            <tr>
              <td class="ab-mono" data-label="Line">${esc(r.line_no)}</td>
              <td data-label="Type">${esc(r.entity_type)}</td>
              <td class="ab-mono ab-td-strong" data-label="Side A">${esc(r.side_a)}</td>
              <td class="ab-mono ab-td-strong" data-label="Side B">${esc(r.side_b)}</td>
              <td data-label="Verdict"><span class="ab-badge ab-badge--${esc(VERDICT_VARIANT[r.verdict] || 'outline')}">${esc(r.verdict)}</span></td>
              <td class="ab-caption" data-label="Detail">${esc(r.detail || '—')}</td>
            </tr>
          `).join('')}
        </tbody>
      </table>
    </div>
    ${conflicts ? `
      <label style="display:flex;align-items:flex-start;gap:var(--space-2);margin-top:var(--space-4)">
        <input type="checkbox" id="import-force" style="margin-top:3px">
        <span class="ab-body-sm">Force the ${fmtNumber(conflicts)} conflicting row(s) as well — both sides already belong to
        multi-member groups, so merging them joins two groups that were kept apart.</span>
      </label>
    ` : ''}
    <div class="ab-btnrow" style="margin-top:var(--space-4)">
      <button type="button" class="ab-btn ab-btn--brand" id="import-commit"${applicable || conflicts ? '' : ' disabled'}>
        ${icon('check')}<span>Commit Import</span>
      </button>
    </div>
    <div id="import-result" style="margin-top:var(--space-4)"></div>
  `;

  const commitBtn = $('#import-commit', host);
  const result = $('#import-result', host);
  if (!commitBtn) return;

  commitBtn.addEventListener('click', async () => {
    const force = !!($('#import-force', host) || {}).checked;
    commitBtn.disabled = true;
    try {
      const done = await api.admin.commitMappingImport(res.import_id, force);
      result.innerHTML = `
        ${alertStrip(
          `${fmtNumber(done.applied_merges)} merge(s) applied out of ${fmtNumber(done.total_rows)} rows.`,
          'success',
          `Import #${done.import_id} committed`,
        )}
        <div class="ab-btnrow" style="margin-top:var(--space-4)">
          <button type="button" class="ab-btn ab-btn--outline ab-btn--sm" id="import-rollback">
            ${icon('x')}<span>Roll back</span>
          </button>
        </div>
      `;
      toast(`Import #${done.import_id} committed: ${done.applied_merges} merge(s).`, 'success');
      announce(`Import ${done.import_id} committed with ${done.applied_merges} merges.`);
      wireRollback(result, done.import_id);
    } catch (err) {
      result.innerHTML = errorState({ title: 'Commit failed', body: err.message });
      commitBtn.disabled = false;
    }
  });
}

/* Rollback records a status and reverses nothing: a merge deletes the absorbed
   canonical id and the previous membership is not stored anywhere, so there is
   nothing to restore from. The server says so in its response and the message is
   shown verbatim rather than being summarised into "rolled back". */
function wireRollback(host, importID) {
  const btn = $('#import-rollback', host);
  if (!btn) return;
  btn.addEventListener('click', async () => {
    btn.disabled = true;
    try {
      const res = await api.admin.rollbackMappingImport(importID);
      host.innerHTML = alertStrip(res.message, 'warning', `Import #${res.import_id} rolled back`);
      announce(`Import ${importID} marked rolled back.`);
    } catch (err) {
      host.innerHTML = errorState({ title: 'Rollback failed', body: err.message });
    }
  });
}
