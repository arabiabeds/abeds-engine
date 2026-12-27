//! Who may load photos, and how much everybody does.
//!
//! The list is read from the database every now and then, so that access is given and taken without a deploy. Everybody
//! is let in by the two ranges `0.0.0.0/0` and `::/0`. The counters are there to decide that on numbers.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError, RwLock};

use abeds_db::Result;
use abeds_db::image_cdn::{self, Visits};
use ipnet::IpNet;
use jiff::Timestamp;

/// How many counters there are at most until they are written down. Every further address is counted as [`OTHERS`], so
/// that a scan from many of them fills neither the memory nor the table.
const MOST_COUNTERS: usize = 10_000;
const OTHERS: &str = "other";

/// What became of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Outcome {
    /// The photo was in the folder.
    Hit,
    /// It was fetched for this request, or while this one waited.
    Miss,
    /// There is none, and the client got a picture that says so.
    Fallback,
    /// The address is not on the list.
    Denied,
    /// The link is not one of ours.
    Invalid,
}

impl Outcome {
    /// As the table and the portal call it.
    fn name(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::Miss => "miss",
            Self::Fallback => "fallback",
            Self::Denied => "denied",
            Self::Invalid => "invalid",
        }
    }
}

/// Somebody who loads a photo: the address, and the range that lets it in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Visitor {
    pub address: IpAddr,
    pub range_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Counter {
    day: String,
    address: String,
    range_id: i64,
    outcome: Outcome,
}

#[derive(Clone, Copy, Debug, Default)]
struct Count {
    requests: i64,
    bytes: i64,
}

#[derive(Default)]
pub(crate) struct Visitors {
    /// Empty until the list was read for the first time, and then nobody is let in.
    ranges: RwLock<Vec<(i64, IpNet)>>,
    counts: Mutex<HashMap<Counter, Count>>,
}

impl Visitors {
    /// Reads the list again. When that fails the old one stays.
    pub async fn reload(&self) -> Result<()> {
        let ranges = image_cdn::allowed().await?.into_iter().filter(|range| range.enabled);
        let ranges = ranges.filter_map(|range| Some((range.id, range.cidr.parse().ok()?)));
        *self.ranges.write().unwrap_or_else(PoisonError::into_inner) = ranges.collect();
        Ok(())
    }

    pub fn visitor(&self, address: IpAddr) -> Visitor {
        let address = address.to_canonical();
        let ranges = self.ranges.read().unwrap_or_else(PoisonError::into_inner);
        let range = ranges.iter().find(|(_, range)| range.contains(&address));
        Visitor {
            address,
            range_id: range.map(|&(id, _)| id),
        }
    }

    pub fn count(&self, visitor: Visitor, outcome: Outcome, bytes: u64, now: Timestamp) {
        let mut counter = Counter {
            day: now.strftime("%Y-%m-%d").to_string(),
            address: visitor.address.to_string(),
            range_id: visitor.range_id.unwrap_or(0),
            outcome,
        };
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if counts.len() >= MOST_COUNTERS && !counts.contains_key(&counter) {
            OTHERS.clone_into(&mut counter.address);
            counter.range_id = 0;
        }
        let count = counts.entry(counter).or_default();
        count.requests += 1;
        count.bytes += bytes.cast_signed();
    }

    /// Writes the counters down. When that fails they are counted on, and written the next time.
    pub async fn write_down(&self) -> Result<()> {
        let counts = std::mem::take(&mut *self.counts.lock().unwrap_or_else(PoisonError::into_inner));
        if counts.is_empty() {
            return Ok(());
        }
        let visits = counts.iter().map(|(counter, count)| Visits {
            day: counter.day.clone(),
            client_ip: counter.address.clone(),
            allowlist_id: counter.range_id,
            outcome: counter.outcome.name(),
            requests: count.requests,
            bytes: count.bytes,
        });
        let written = image_cdn::count(&Vec::from_iter(visits)).await;
        if written.is_err() {
            let mut now = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
            for (counter, before) in counts {
                let count = now.entry(counter).or_default();
                count.requests += before.requests;
                count.bytes += before.bytes;
            }
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_from_many_addresses_is_counted_together() {
        let visitors = Visitors::default();
        let visit = |address: u32| {
            let visitor = visitors.visitor(IpAddr::V4(address.into()));
            visitors.count(visitor, Outcome::Denied, 0, Timestamp::UNIX_EPOCH);
        };
        for address in 0..u32::try_from(MOST_COUNTERS).unwrap() + 5 {
            visit(address);
        }
        visit(0);

        let counts = visitors.counts.lock().unwrap();
        assert_eq!(counts.len(), MOST_COUNTERS + 1);
        let of = |address: &str| {
            let counter = Counter {
                day: "1970-01-01".to_owned(),
                address: address.to_owned(),
                range_id: 0,
                outcome: Outcome::Denied,
            };
            counts[&counter].requests
        };
        assert_eq!((of(OTHERS), of("0.0.0.0"), of("0.0.0.1")), (5, 2, 1));
    }
}
