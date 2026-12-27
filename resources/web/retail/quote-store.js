/* The quote the checkout screen books. A quote is minted by POST /quotes from
   a rate of a search that is in memory (search-run.js), and it lives here,
   in memory only: it holds a supplier price for ~15 minutes, so a reload of
   /checkout deliberately finds nothing and sends the agent back to search.
   The search id and offer ids are kept beside it so "Quote again" can ask for
   a fresh quote of the same rates while the search is still remembered. A
   multi-room booking is one quote of several offers, one per requested room. */

import { api, busy, errorHTML } from './core.js';
import { bedOffers } from './bed-choice.js';

const MAX_KEPT = 8;
/** quote_id -> {quote, searchId, offerIds, draft} */
const quotes = new Map();

export function remember(quote, searchId, offerIds, draft = null) {
  quotes.delete(quote.quote_id);
  quotes.set(quote.quote_id, { quote, searchId, offerIds, draft });
  while (quotes.size > MAX_KEPT) quotes.delete(quotes.keys().next().value);
}

export function quoteEntry(id) { return (id && quotes.get(id)) || null; }

/** Asks for a quote of one offer, or of one offer per room, and remembers it. */
export async function requestQuote(searchId, offerIds, draft = null) {
  const quote = await api.quote(searchId, offerIds);
  remember(quote, searchId, offerIds, draft);
  return quote;
}

/** The Book button of a rate, or of a multi-room selection (its data-book is
    the offer ids, comma separated): quote it and open the checkout. A refusal
    (an incomplete selection, an expired search, the supplier no longer
    offering the rate) is shown right under the button. change is the booking
    a change-mode search replaces ('' otherwise). */
export async function startQuote(ctx, button, searchId, change = '') {
  // A rate's own offer id stands for its picked bed option (bed-choice.js).
  const offerIds = bedOffers(searchId, button.dataset.book.split(',').filter(Boolean));
  const row = button.closest('.r-rate') || button.parentElement;
  row.querySelector('[data-book-error]')?.remove();
  try {
    const quote = await busy(button, () => requestQuote(searchId, offerIds));
    if (!ctx.alive()) return;
    // In change mode (F4) the quote is for the stay replacing a booking: the
    // change checkout takes it instead of the ordinary one.
    ctx.navigate(`/checkout?q=${encodeURIComponent(quote.quote_id)}${change ? `&change=${encodeURIComponent(change)}` : ''}`);
  } catch (e) {
    if (!ctx.alive()) return;
    const slot = document.createElement('div');
    slot.className = 'r-rate-error';
    slot.dataset.bookError = '';
    slot.innerHTML = errorHTML(e);
    row.append(slot);
  }
}
