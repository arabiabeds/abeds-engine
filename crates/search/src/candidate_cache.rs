//! The hotels of a place, remembered for a short time.
//!
//! Finding them takes 25 to 60 ms for a city and half a second for a country, and it is the same list
//! for every caller. What a caller may see is decided afterwards and for every search anew; only a
//! limit to some suppliers takes part in the selection, and that limit is part of the [`Key`].
//!
//! A hotel that was merged or moved meanwhile stays as it was until the list expires, as if the search
//! had come a moment earlier. A list is shared and never copied: every kept search of a city holds
//! the same one.

use std::sync::{Arc, Mutex, PoisonError};

use abeds_db::destinations::Shape;
use abeds_db::hotels::Cap;
use hashbrown::HashMap;
use jiff::{SignedDuration, Timestamp};

use crate::catalogue::Candidate;

const MAX_LISTS: usize = 512;
/// A hotel takes about 150 bytes, so all lists stay below 25 MB.
const MAX_HOTELS: usize = 150_000;

/// Everything the database is asked with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub place: PlaceKey,
    pub cap: Cap,
    pub suppliers: Option<Vec<String>>,
}

/// Numbers are compared by their bits, because one that differs is another question.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PlaceKey {
    Destination {
        id: String,
        shape: Shape,
    },
    Around([u64; 3]),
    Viewport([u64; 4]),
    Named {
        city: String,
        country_code: String,
        name_contains: String,
        star_min: Option<u64>,
        star_max: Option<u64>,
    },
}

/// The hotels found, and whether the place has more.
#[derive(Clone, Debug, Default)]
pub(crate) struct Selected {
    pub hotels: Arc<[Candidate]>,
    pub is_truncated: bool,
}

pub(crate) struct CandidateCache {
    lifetime: SignedDuration,
    lists: Mutex<Lists>,
}

#[derive(Default)]
struct Lists {
    by_key: HashMap<Key, List>,
    hotels: usize,
    /// Counts the uses, to know which list was not used for the longest time.
    uses: u64,
}

struct List {
    selected: Selected,
    expires_at: Timestamp,
    last_use: u64,
}

impl CandidateCache {
    /// A `lifetime` of zero remembers nothing.
    pub fn new(lifetime: SignedDuration) -> Self {
        Self {
            lifetime,
            lists: Mutex::default(),
        }
    }

    pub fn get(&self, key: &Key, now: Timestamp) -> Option<Selected> {
        let mut lists = self.lists.lock().unwrap_or_else(PoisonError::into_inner);
        lists.uses += 1;
        let use_now = lists.uses;
        let list = lists.by_key.get_mut(key).filter(|list| now < list.expires_at)?;
        list.last_use = use_now;
        Some(list.selected.clone())
    }

    pub fn put(&self, key: Key, selected: Selected, now: Timestamp) {
        let mut lists = self.lists.lock().unwrap_or_else(PoisonError::into_inner);
        lists.uses += 1;
        lists.hotels += selected.hotels.len();
        let list = List {
            selected,
            expires_at: now.saturating_add(self.lifetime).unwrap_or(Timestamp::MAX),
            last_use: lists.uses,
        };
        if let Some(old) = lists.by_key.insert(key, list) {
            lists.hotels -= old.selected.hotels.len();
        }
        // Looking through all lists for the oldest is quick, because they are few.
        while lists.by_key.len() > MAX_LISTS || lists.hotels > MAX_HOTELS {
            let oldest = lists.by_key.iter().min_by_key(|(_, list)| list.last_use);
            let Some(oldest) = oldest.map(|(key, _)| key.clone()) else {
                break;
            };
            let removed = lists.by_key.remove(&oldest);
            lists.hotels -= removed.map_or(0, |list| list.selected.hotels.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: usize) -> Key {
        Key {
            place: PlaceKey::Destination {
                id: id.to_string(),
                shape: Shape::Outline,
            },
            cap: Cap::new(0),
            suppliers: None,
        }
    }

    fn list(hotels: usize) -> Selected {
        Selected {
            hotels: vec![Candidate::default(); hotels].into(),
            is_truncated: false,
        }
    }

    fn second(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    #[test]
    fn a_list_is_shared_until_it_expires() {
        let cache = CandidateCache::new(SignedDuration::from_mins(2));
        let kept = list(3);
        cache.put(key(1), kept.clone(), second(0));
        let found = cache.get(&key(1), second(119)).unwrap();
        assert!(Arc::ptr_eq(&found.hotels, &kept.hotels));
        assert!(cache.get(&key(1), second(120)).is_none());

        let only_nobody = Key {
            suppliers: Some(Vec::new()),
            ..key(1)
        };
        assert!(cache.get(&only_nobody, second(0)).is_none());
        let deeper = Key {
            cap: Cap::new(2000),
            ..key(1)
        };
        assert!(cache.get(&deeper, second(0)).is_none());
    }

    #[test]
    fn the_list_that_was_not_used_for_the_longest_time_goes_first() {
        let cache = CandidateCache::new(SignedDuration::from_mins(2));
        let is_kept = |id| cache.get(&key(id), second(0)).is_some();
        for id in 0..MAX_LISTS {
            cache.put(key(id), list(1), second(0));
        }
        assert!(is_kept(0));
        cache.put(key(MAX_LISTS), list(1), second(0));
        assert_eq!([0, 1, 2].map(is_kept), [true, false, true]);

        // One list of everything there is room for leaves no other one.
        cache.put(key(9999), list(MAX_HOTELS), second(0));
        assert!(is_kept(9999));
        assert!(!is_kept(0));
        cache.put(key(9999), list(1), second(0));
        cache.put(key(1), list(MAX_HOTELS - 1), second(0));
        assert_eq!([1, 9999].map(is_kept), [true, true]);
    }
}
