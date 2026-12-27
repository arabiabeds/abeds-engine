/* The agent's current quotation (a customer offer -- NOT the quote of
   quote-store.js, the short-lived price check before checkout). "Add to
   quotation" on the results and the hotel page adds rates of the live search to
   the current draft offer, creating one when there is none. Only the id is
   remembered here (per browser, a convenience): the offer itself lives on the
   server, and an id that no longer exists simply starts a new offer. */

import { api, busy, errorHTML, icon, esc, toast } from './core.js';
import { t } from './i18n.js';
import { bedOffers } from './bed-choice.js';

const KEY = 'ab-retail-offer';

/** {id, title} of the offer additions go to, or null. */
export function currentOffer() {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || 'null');
    return v && Number.isInteger(v.id) ? v : null;
  } catch { return null; }
}

export function setCurrentOffer(offer) {
  try {
    if (offer) localStorage.setItem(KEY, JSON.stringify({ id: offer.id, title: offer.title || '' }));
    else localStorage.removeItem(KEY);
  } catch { /* storage may be blocked: the offer just is not remembered */ }
}

/** The "Add to quotation" button of one rate (or of a hotel's cheapest
    selection: `ids` is then several offer ids, comma separated). */
export function offerAddButtonHTML(ids, { label = t('offer.add'), small = true, cls = 'r-btn--ghost' } = {}) {
  const list = (Array.isArray(ids) ? ids : [ids]).filter(Boolean);
  if (!list.length || !offerAllowed) return '';
  return `<button type="button" class="r-btn ${cls}${small ? ' r-btn--sm' : ''}" data-offer-add="${esc(list.join(','))}">${icon('file-text', 'r-i--sm')}<span>${esc(label)}</span></button>`;
}

let offerAllowed = false;
/** Whoever can search can quote (the server checks the same permission). */
export function setCanOffer(on) { offerAllowed = !!on; }

/** Click handler of a [data-offer-add] button: snapshot its rates of search
    `searchId` into the current offer (a new one when there is none, or the
    remembered one is gone). A refusal is shown right under the button. */
export async function addToOffer(ctx, button, searchId) {
  // A rate's own offer id stands for its picked bed option (bed-choice.js).
  const ids = bedOffers(searchId, button.dataset.offerAdd.split(',').filter(Boolean));
  const row = button.closest('.r-rate') || button.parentElement;
  row.querySelector('[data-offer-error]')?.remove();
  try {
    const offer = await busy(button, () => addTo(searchId, ids));
    if (!ctx.alive()) return;
    toast(t('offer.added', { title: offer.title || t('offer.untitled'), n: offer.lines.length }));
    button.querySelector('span').textContent = t('offer.addedShort');
  } catch (e) {
    if (!ctx.alive()) return;
    const slot = document.createElement('div');
    slot.className = 'r-rate-error';
    slot.dataset.offerError = '';
    slot.innerHTML = errorHTML(e);
    row.append(slot);
  }
}

async function addTo(searchId, ids) {
  const cur = currentOffer();
  if (cur) {
    try {
      const offer = await api.addOfferLines(cur.id, searchId, ids);
      setCurrentOffer(offer);
      return offer;
    } catch (e) {
      // 404: the offer is gone (deleted, or not this agent's any more) -- or
      // the search expired, which a fresh offer will report again below.
      if (e.status !== 404) throw e;
    }
  }
  const fresh = await api.createOffer({});
  const offer = await api.addOfferLines(fresh.id, searchId, ids);
  setCurrentOffer(offer);
  return offer;
}

/** The ids of the cheapest complete selection of a hotel's rates (one rate, or
    one per requested room of one group), mirroring the server's partyPrice:
    what the hotel row's "from" price is made of. [] when there is none. */
export function cheapestOfferIds(rates, rooms) {
  let best = null;
  const consider = (total, ids) => { if (!best || total < best.total) best = { total, ids }; };
  const groups = new Map();
  for (const r of rates) {
    const idx = r.room_indexes || [];
    if (!idx.length) { consider(Number(r.total), [r.offer_id]); continue; }
    if (idx.length !== 1 || idx[0] < 0 || idx[0] >= rooms) continue;
    if (!groups.has(r.group)) groups.set(r.group, new Array(rooms).fill(null));
    const slots = groups.get(r.group);
    if (!slots[idx[0]] || Number(r.total) < Number(slots[idx[0]].total)) slots[idx[0]] = r;
  }
  for (const key of [...groups.keys()].sort()) {
    const slots = groups.get(key);
    if (slots.some((x) => !x)) continue;
    consider(slots.reduce((n, x) => n + Number(x.total), 0), slots.map((x) => x.offer_id));
  }
  return best ? best.ids : [];
}
