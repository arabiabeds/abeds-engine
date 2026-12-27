/* The bed option picked on a rate (Expedia bed groups, contract §4.13 rate
   `bed_options`). A rate with several options shows a radio group of their
   descriptions; every option is the same rate at the same price, quoted with
   its own offer_id. The rows keep the rate's own offer_id in their markup
   (Book, Select, Add to quotation) and the pick is applied when that id is
   used: bedOffers() swaps each rate's own id for the picked option's.

   A pick is remembered per search and rate (`rateKey`: hotel, room type and
   the rate's terms), not per offer id, so it survives a revision that
   re-issues the ids: the option with the same id, else the same description,
   else the default (the first). Memory only, like the multi-room picks. */

/** `${searchId}|${rateKey}` -> {id, description} of a non-default pick. */
const picked = new Map();
/** `${searchId}|${rate's own offer_id}` -> the picked option's offer_id. */
const swap = new Map();

/** The identity of a rate across revisions within one hotel's room type. */
export function bedRateKey(base, rate) {
  return [base, rate.board_type, rate.refundability, (rate.room_indexes || []).join('.'), rate.group,
    (rate.bed_options || []).map((o) => o.description).join('/')].join('|');
}

/** The bed option a rate row shows: the remembered pick when the rate still
    offers it (by id, then by description), else the first; null for a rate
    without options. Brings the swap of this revision's ids up to date. */
export function bedOption(searchId, rateKey, rate) {
  const opts = (rate.bed_options || []).filter((o) => o && o.offer_id);
  if (!opts.length) return null;
  const k = `${searchId}|${rateKey}`;
  const want = picked.get(k);
  const o = (want && (opts.find((x) => x.offer_id === want.id) || opts.find((x) => x.description === want.description))) || opts[0];
  const own = `${searchId}|${rate.offer_id}`;
  if (o === opts[0]) {
    picked.delete(k);
    swap.delete(own);
  } else {
    picked.set(k, { id: o.offer_id, description: o.description });
    swap.set(own, o.offer_id);
  }
  return o;
}

/** Records the agent's pick from a row's bed radio (data-bed-key, data-bed-rate, data-bed-default). */
export function chooseBed(searchId, radio) {
  const k = `${searchId}|${radio.dataset.bedKey}`;
  const own = `${searchId}|${radio.dataset.bedRate}`;
  if (radio.dataset.bedDefault === '1') {
    picked.delete(k);
    swap.delete(own);
    return;
  }
  picked.set(k, { id: radio.value, description: radio.nextElementSibling ? radio.nextElementSibling.textContent : '' });
  swap.set(own, radio.value);
}

/** The offer ids to quote or snapshot: each rate's own id, or its picked bed option's. */
export function bedOffers(searchId, ids) {
  return ids.map((id) => swap.get(`${searchId}|${id}`) || id);
}
