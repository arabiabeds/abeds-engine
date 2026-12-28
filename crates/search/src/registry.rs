//! The offers a client can still quote.
//!
//! ```text
//! supplier call -> Pool ──┬── Answers          the page
//!                         └── OfferRegistry    15 minutes later the quote
//! ```
//!
//! An id names its pool, so the registry keeps whole pools and no entry per offer. The page and the
//! registry share a pool; it takes its place only once.
//!
//! A stream replaces the first, short answer of a supplier by a longer one. Both stay here, because a
//! client may have seen an id of the first.
//!
//! The registry lives in this process: a restart forgets every offer, and a second process does not
//! know the ids of this one.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use abeds_supplier::RoomOccupancy;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};

use crate::pool::{Found, Pool};

/// How long an offer can be quoted, unless its supplier says less.
const LIFETIME: SignedDuration = SignedDuration::from_mins(15);

/// The offers of all searches of the last minutes.
pub struct OfferRegistry {
    capacity: usize,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    /// In the order in which they came, which is also the one in which they expire.
    pools: VecDeque<Entry>,
    /// How many ids they hold together.
    ids: usize,
    live_evicted: u64,
}

struct Entry {
    pool: Arc<Pool>,
    search: Arc<SearchedStay>,
    seller: Seller,
    expires_at: Timestamp,
}

/// Who searched for what: the same for every offer of a search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchedStay {
    /// Only it may quote the offers.
    pub tenant: String,
    pub organization_id: i64,
    /// The session log the search was recorded in; empty when it was not.
    pub session_id: String,
    pub checkin: Date,
    pub checkout: Date,
    pub party: Vec<RoomOccupancy>,
}

/// Whose offers a pool holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seller {
    pub supplier_id: i64,
    /// The supplier account the prices come from; `None` is the main one. A quote must use the same,
    /// because the other one has other prices.
    pub account_id: Option<i64>,
}

/// An offer that can be quoted.
pub struct LiveOffer {
    pool: Arc<Pool>,
    id: String,
    pub search: Arc<SearchedStay>,
    pub seller: Seller,
    pub expires_at: Timestamp,
}

impl LiveOffer {
    pub fn found(&self) -> Found<'_> {
        self.pool.find(&self.id).expect("the registry found it in this pool")
    }
}

/// How full the registry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegistryStats {
    pub offers: usize,
    pub capacity: usize,
    /// How many offers had to go before their time since the start. A client that quotes one of them
    /// has to search again.
    pub live_evicted: u64,
}

impl OfferRegistry {
    /// `capacity` counts ids: an offer has one and each of its further bed options another one.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            kept: Mutex::default(),
        }
    }

    /// Keeps the offers of a supplier call. When there is no room for them, the oldest pools go, a
    /// tenth more than needed, so that a full registry does not have to look again at every call.
    pub fn keep(&self, pool: Arc<Pool>, search: Arc<SearchedStay>, seller: Seller, now: Timestamp) {
        if pool.ids() == 0 {
            return;
        }
        let mut kept = self.unexpired(now);
        if kept.ids + pool.ids() > self.capacity {
            let wanted = self.capacity - self.capacity / 10;
            let mut evicted = 0;
            while kept.ids + pool.ids() > wanted
                && let Some(oldest) = kept.pools.pop_front()
            {
                kept.ids -= oldest.pool.ids();
                evicted += oldest.pool.ids();
            }
            kept.live_evicted += evicted as u64;
            tracing::warn!(
                evicted,
                capacity = self.capacity,
                "the offer registry is full: offers that could still be quoted are gone"
            );
        }
        kept.ids += pool.ids();
        kept.pools.push_back(Entry {
            pool,
            search,
            seller,
            expires_at: now.saturating_add(LIFETIME).unwrap_or(Timestamp::MAX),
        });
    }

    /// The tenant's offer or bed option with this id, as long as it can be quoted. Another tenant's
    /// offer is not found, just like one that never was.
    pub fn find(&self, tenant: &str, id: &str, now: Timestamp) -> Option<LiveOffer> {
        let key = Pool::key_of(id)?;
        let kept = self.unexpired(now);
        let entry = kept.pools.iter().find(|entry| entry.pool.key() == key)?;
        if entry.search.tenant != tenant {
            return None;
        }
        let offer = entry.pool.find(id)?.offer;
        let expires_at = offer.expires_at.map_or(entry.expires_at, |at| at.min(entry.expires_at));
        (now <= expires_at).then(|| LiveOffer {
            pool: entry.pool.clone(),
            id: id.to_owned(),
            search: entry.search.clone(),
            seller: entry.seller,
            expires_at,
        })
    }

    pub fn stats(&self, now: Timestamp) -> RegistryStats {
        let kept = self.unexpired(now);
        RegistryStats {
            offers: kept.ids,
            capacity: self.capacity,
            live_evicted: kept.live_evicted,
        }
    }

    /// Frees the offers whose time is over. Without it the last ones would stay until somebody searches again.
    pub fn forget_old(&self, now: Timestamp) {
        drop(self.unexpired(now));
    }

    /// Nothing removes a pool at the moment it expires; the next access does.
    fn unexpired(&self, now: Timestamp) -> MutexGuard<'_, Kept> {
        // A panic elsewhere cannot leave the list half changed: nothing between two changes panics.
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        while kept.pools.front().is_some_and(|oldest| oldest.expires_at < now) {
            let expired = kept.pools.pop_front().expect("there is a front");
            kept.ids -= expired.pool.ids();
        }
        kept
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::PoolBuilder;
    use crate::catalogue::{Candidate, Candidates};
    use crate::offer::{BedOption, Offer};

    /// A pool of so many offers, and their ids. The last offer has a second bed option, whose id is
    /// the last one.
    fn pool(offers: usize, expires_at: Option<Timestamp>) -> (Arc<Pool>, Vec<String>) {
        let candidates = Candidates {
            hotels: [Candidate::default()].into(),
            hotel_of: [("p".into(), 0)].into(),
            ..Default::default()
        };
        let mut builder = PoolBuilder::new(&candidates);
        let ids: Vec<String> = (0..=offers).map(|_| builder.new_id()).collect();
        for id in &ids[..offers - 1] {
            let offer = Offer {
                property_id: "p",
                offer_id: id,
                expires_at,
                ..Default::default()
            };
            builder.add(&offer, &[b"state"]);
        }
        let bed = |rate_id| BedOption {
            rate_id,
            description: "",
        };
        let last = Offer {
            property_id: "p",
            offer_id: &ids[offers - 1],
            expires_at,
            bed_options: vec![bed(&ids[offers - 1]), bed(&ids[offers])],
            ..Default::default()
        };
        builder.add(&last, &[b"state", b"twin"]);
        (Arc::new(builder.finish()), ids)
    }

    fn search(tenant: &str) -> Arc<SearchedStay> {
        Arc::new(SearchedStay {
            tenant: tenant.to_owned(),
            organization_id: 1,
            session_id: String::new(),
            checkin: date(2027, 6, 1),
            checkout: date(2027, 6, 3),
            party: Vec::new(),
        })
    }

    const SELLER: Seller = Seller {
        supplier_id: 5,
        account_id: Some(7),
    };

    fn minute(minute: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
    }

    #[test]
    fn an_offer_is_its_tenants_for_a_quarter_of_an_hour() {
        let registry = OfferRegistry::new(100);
        let (pool, ids) = pool(2, None);
        registry.keep(pool, search("a"), SELLER, minute(0));

        let live = registry.find("a", &ids[2], minute(15)).unwrap();
        assert_eq!((live.found().bed, live.found().state), (1, &b"twin"[..]));
        assert_eq!(live.found().offer.offer_id, ids[1]);
        assert_eq!(
            (live.seller, live.search, live.expires_at),
            (SELLER, search("a"), minute(15))
        );
        assert!(registry.find("b", &ids[0], minute(1)).is_none());
        for unknown in [
            "",
            "x",
            &"0".repeat(32),
            &format!("{}{}", &ids[0][..16], "0".repeat(16)),
        ] {
            assert!(registry.find("a", unknown, minute(1)).is_none(), "{unknown}");
        }
        assert_eq!(registry.stats(minute(15)).offers, 3);
        assert!(registry.find("a", &ids[0], minute(16)).is_none());
        assert_eq!(registry.stats(minute(16)).offers, 0);
    }

    #[test]
    fn a_supplier_can_shorten_the_time_but_not_extend_it() {
        let registry = OfferRegistry::new(100);
        let (short, short_ids) = pool(1, Some(minute(3)));
        let (long, long_ids) = pool(1, Some(minute(60)));
        registry.keep(short, search("a"), SELLER, minute(0));
        registry.keep(long, search("a"), SELLER, minute(0));
        assert_eq!(
            registry.find("a", &short_ids[0], minute(3)).unwrap().expires_at,
            minute(3)
        );
        assert!(registry.find("a", &short_ids[0], minute(4)).is_none());
        assert_eq!(
            registry.find("a", &long_ids[0], minute(4)).unwrap().expires_at,
            minute(15)
        );
        assert!(registry.find("a", &long_ids[0], minute(16)).is_none());
    }

    #[test]
    fn a_full_registry_gives_up_its_oldest_offers() {
        let registry = OfferRegistry::new(20);
        // Five ids each.
        let pools: Vec<_> = (0..5).map(|_| pool(4, None)).collect();
        for (at, (pool, _)) in (0..).zip(&pools[..4]) {
            registry.keep(pool.clone(), search("a"), SELLER, minute(at));
        }
        assert_eq!(registry.stats(minute(4)).live_evicted, 0);
        registry.keep(pools[4].0.clone(), search("a"), SELLER, minute(4));
        let is_found = pools
            .iter()
            .map(|(_, ids)| registry.find("a", &ids[0], minute(4)).is_some());
        assert_eq!(is_found.collect::<Vec<_>>(), [false, false, true, true, true]);
        let expected = RegistryStats {
            offers: 15,
            capacity: 20,
            live_evicted: 10,
        };
        assert_eq!(registry.stats(minute(4)), expected);

        // An expired offer makes room without being counted.
        registry.keep(pool(4, None).0, search("a"), SELLER, minute(18));
        assert_eq!(registry.stats(minute(18)).live_evicted, 10);

        // A search larger than the whole registry can still be booked.
        let (large, ids) = pool(30, None);
        registry.keep(large, search("a"), SELLER, minute(18));
        assert!(registry.find("a", &ids[0], minute(18)).is_some());
    }

    #[test]
    fn offers_that_are_over_are_freed_without_another_search() {
        let registry = OfferRegistry::new(100);
        let (pool, _) = pool(2, None);
        registry.keep(pool.clone(), search("a"), SELLER, minute(0));
        registry.forget_old(minute(15));
        assert_eq!(Arc::strong_count(&pool), 2);
        registry.forget_old(minute(16));
        assert_eq!(Arc::strong_count(&pool), 1);
    }

    #[test]
    fn offers_without_an_id_take_no_place() {
        let registry = OfferRegistry::new(10);
        let empty = PoolBuilder::new(&Candidates::default()).finish();
        registry.keep(Arc::new(empty), search("a"), SELLER, minute(0));
        assert!(registry.unexpired(minute(0)).pools.is_empty());
    }
}
