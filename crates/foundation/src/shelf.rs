//! Things kept in memory for a while, each for its owner alone: the holds and bookings of a test credential, of which
//! nothing is stored, and the quotes an agent may book. A restart forgets them, and another process never had them.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use jiff::Timestamp;

pub struct Shelf<T> {
    /// How many there are at most. Somebody in a loop must not fill the memory.
    capacity: usize,
    items: Mutex<HashMap<String, Item<T>>>,
}

struct Item<T> {
    owner: String,
    expires_at: Timestamp,
    thing: T,
}

impl<T> Shelf<T> {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            items: Mutex::default(),
        }
    }

    pub fn keep(&self, id: String, owner: &str, expires_at: Timestamp, thing: T, now: Timestamp) {
        let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        if items.len() >= self.capacity {
            items.retain(|_, item| item.expires_at > now);
        }
        if items.len() >= self.capacity {
            // The next to expire. Making room for many at once keeps the next ones from searching the
            // whole table again.
            let mut ids: Vec<(Timestamp, String)> =
                items.iter().map(|(id, item)| (item.expires_at, id.clone())).collect();
            ids.sort_unstable();
            for (_, id) in &ids[..items.len() - self.capacity / 10 * 9] {
                items.remove(id);
            }
        }
        let owner = owner.to_owned();
        items.insert(
            id,
            Item {
                owner,
                expires_at,
                thing,
            },
        );
    }

    /// Takes the thing out, so that it is used once. It stays when `may` says no. `None` when it is not
    /// there, or somebody else's.
    pub fn take<E>(
        &self,
        id: &str,
        owner: &str,
        now: Timestamp,
        may: impl FnOnce(&T) -> Result<(), E>,
    ) -> Option<Result<T, E>> {
        let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        let item = items.get(id).filter(|item| item.is_for(owner, now))?;
        if let Err(refusal) = may(&item.thing) {
            return Some(Err(refusal));
        }
        items.remove(id).map(|item| Ok(item.thing))
    }

    /// Forgets a thing, whoever's it is.
    pub fn remove(&self, id: &str) {
        self.items.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
    }

    pub fn get(&self, id: &str, owner: &str, now: Timestamp) -> Option<T>
    where
        T: Clone,
    {
        let items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        let item = items.get(id).filter(|item| item.is_for(owner, now))?;
        Some(item.thing.clone())
    }

    /// Changes the thing where it lies. Nobody else reads or changes it meanwhile. `None` when it is not
    /// there, or somebody else's.
    pub fn change<R>(&self, id: &str, owner: &str, now: Timestamp, change: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        let item = items.get_mut(id).filter(|item| item.is_for(owner, now))?;
        Some(change(&mut item.thing))
    }
}

impl<T> Item<T> {
    fn is_for(&self, owner: &str, now: Timestamp) -> bool {
        self.owner == owner && self.expires_at > now
    }
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;

    use super::*;

    const NOW: Timestamp = Timestamp::UNIX_EPOCH;

    fn after(minutes: i64) -> Timestamp {
        NOW + SignedDuration::from_mins(minutes)
    }

    #[test]
    fn a_thing_is_taken_once_by_its_owner() {
        let shelf = Shelf::new(10);
        shelf.keep("t".into(), "key", after(1), 7, NOW);
        let take = |owner: &str, now, may: Result<(), &'static str>| shelf.take("t", owner, now, |_| may);
        assert_eq!(take("other", NOW, Ok(())), None);
        assert_eq!(take("key", after(1), Ok(())), None);
        assert_eq!(take("key", NOW, Err("no")), Some(Err("no")));
        assert_eq!(shelf.get("t", "other", NOW), None);
        assert_eq!(shelf.get("t", "key", after(1)), None);
        assert_eq!(shelf.get("t", "key", NOW), Some(7));
        assert_eq!(take("key", NOW, Ok(())), Some(Ok(7)));
        assert_eq!(take("key", NOW, Ok(())), None);
    }

    #[test]
    fn a_full_shelf_first_loses_what_has_expired() {
        let shelf = Shelf::new(100);
        let count = || shelf.items.lock().unwrap().len();
        for at in 0..100 {
            shelf.keep(at.to_string(), "key", after(if at < 10 { 0 } else { at }), at, NOW);
        }
        assert_eq!(count(), 100);
        shelf.keep("a".into(), "key", after(1000), 0, NOW);
        assert_eq!(count(), 91);
        for at in 0..9 {
            shelf.keep(format!("b{at}"), "key", after(1000), 0, NOW);
        }
        assert_eq!(count(), 100);
        shelf.keep("c".into(), "key", after(1000), 0, NOW);
        assert_eq!(count(), 91);
        assert_eq!(shelf.get("19", "key", NOW), None);
        assert_eq!(shelf.get("20", "key", NOW), Some(20));
    }
}
