//! The offers of one search, supplier call by supplier call.
//!
//! ```text
//! call 0 ── PoolBuilder ── Pool ──┐
//! call 1 ── PoolBuilder ── Pool ──┼── Answers ── page, find
//! call 2 ── (still waiting)       ┘
//! ```
//!
//! Every call collects into a [`Pool`] of its own, so calls do not wait for each other and an answer
//! can be replaced as a whole. A search that is streamed asks some suppliers twice, with a short time
//! limit first and a longer one after it; the longer one's answer takes the place of the shorter
//! one's.
//!
//! What a page shows depends only on the answers that are here, never on the pages made before it.
//! That is why the last page of a stream equals the answer of an ordinary search.

use std::sync::Arc;

use crate::facets::Count;
use crate::offer::Offer;
use crate::pool::{Found, Pool};

/// The answers of a search's supplier calls, as far as they have come in. A clone shares them, so a
/// page can be made from one while more answers arrive.
#[derive(Clone, Default)]
pub struct Answers {
    /// By the number of the call.
    calls: Vec<Option<Answer>>,
    /// The calls that brought offers, in the order in which they first did. It is the order of a
    /// hotel's offers, and of two equal offers the first one wins.
    order: Vec<usize>,
}

#[derive(Clone)]
struct Answer {
    tier: usize,
    pool: Arc<Pool>,
}

impl Answers {
    /// Keeps the successful answer of a call. `tier` counts the time limits a call is made with, the
    /// shortest being 0; a call that is made once has tier 0.
    ///
    /// The answer replaces one of a lower tier and is never added to it, because both price the same
    /// rooms. After one of the same or a higher tier it is dropped. A failed call is not put here at
    /// all: an earlier answer stays.
    ///
    /// Returns whether the offers of the search are other ones now, so that a new page is worth
    /// making.
    pub fn put(&mut self, call: usize, tier: usize, pool: Arc<Pool>) -> bool {
        if self.calls.len() <= call {
            self.calls.resize_with(call + 1, || None);
        }
        let kept = &mut self.calls[call];
        if kept.as_ref().is_some_and(|kept| tier <= kept.tier) {
            return false;
        }
        let had_offers = kept.as_ref().is_some_and(|kept| !kept.pool.is_empty());
        let has_offers = !pool.is_empty();
        *kept = Some(Answer { tier, pool });
        if has_offers && !self.order.contains(&call) {
            self.order.push(call);
        }
        had_offers || has_offers
    }

    /// Whether every offer of `other` is here too. It is not when a longer time limit replaced the
    /// answer that `other` still has.
    pub(crate) fn has_all_of(&self, other: &Self) -> bool {
        let mut others = other.calls.iter().flatten().filter(|answer| !answer.pool.is_empty());
        others.all(|answer| {
            let mut own = self.calls.iter().flatten();
            own.any(|own| Arc::ptr_eq(&own.pool, &answer.pool))
        })
    }

    /// The offer or bed option with this id.
    pub fn find(&self, id: &str) -> Option<Found<'_>> {
        self.pools().find_map(|pool| pool.find(id))
    }

    /// How many offers there are.
    pub fn len(&self) -> usize {
        self.pools().map(Pool::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.pools().all(Pool::is_empty)
    }

    /// The offers of the `hotel`-th candidate from the named suppliers, or from all of them
    /// when none is named.
    pub fn offers(&self, hotel: usize, suppliers: &[String]) -> Vec<Offer<'_>> {
        let mut offers = Vec::new();
        for pool in self.pools() {
            pool.offers(hotel, suppliers, &mut offers);
        }
        offers
    }

    /// For how many hotels each supplier brought an offer, by supplier code. It counts what the
    /// suppliers sent: also the hotels that turn out not to take the party.
    pub(crate) fn hotels_per_supplier(&self) -> Vec<Count> {
        let mut pairs: Vec<(&str, u32)> = self.pools().flat_map(Pool::suppliers).collect();
        pairs.sort_unstable();
        pairs.dedup();
        let per_supplier = pairs.chunk_by(|a, b| a.0 == b.0);
        per_supplier
            .map(|hotels| Count {
                value: hotels[0].0.into(),
                count: hotels.len(),
            })
            .collect()
    }

    fn pools(&self) -> impl Iterator<Item = &Pool> {
        let answers = self.order.iter().filter_map(|&call| self.calls[call].as_ref());
        answers.map(|answer| &*answer.pool)
    }
}
