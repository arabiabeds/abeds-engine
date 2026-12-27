//! What some hotels could be at a supplier.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use abeds_db::hotel_candidates::{self, Asked, Counterpart};
use abeds_db::{Error, Result};
use abeds_matching::Cluster;
use laravel::task;

use super::hotels::{Found, asked};

/// How many hotels one statement asks for. A hotel that is not on the map takes the database a quarter of a second, and
/// those have the lowest ids, so they come all at once.
const CHUNK: usize = 500;

/// What each hotel could be, by the id of the hotel, the likeliest first. No list has a hotel twice.
pub(super) type Shortlists = HashMap<String, Vec<Found>>;

/// Looks `hotels` up at `supplier`, `at_once` statements at a time. `heard` is told the name and the city of everything
/// that is found for a hotel, because a page has too many of them to keep.
pub(super) async fn look_up<'c>(
    hotels: impl IntoIterator<Item = &'c Cluster>,
    supplier: &str,
    at_once: usize,
    heard: impl FnMut(&str, &str, &str) + Send,
) -> Result<Shortlists> {
    let asked: Vec<Asked> = hotels.into_iter().filter_map(|hotel| asked(hotel, supplier)).collect();
    let shortlists = Mutex::new((Shortlists::new(), heard));
    let ask = async |asked: &[Asked<'_>]| {
        let found = hotel_candidates::counterparts(supplier, asked).await?;
        let mut shortlists = shortlists.lock().unwrap_or_else(PoisonError::into_inner);
        let (shortlists, heard) = &mut *shortlists;
        for counterpart in found {
            heard(&counterpart.asked, &counterpart.name, &counterpart.city);
            add(shortlists, counterpart);
        }
        Ok::<_, Error>(())
    };
    task::map(asked.chunks(CHUNK), at_once, ask).await?;
    let (shortlists, _) = shortlists.into_inner().unwrap_or_else(PoisonError::into_inner);
    Ok(shortlists)
}

/// A hotel with two properties of the supplier is found by both. The first one counts.
fn add(shortlists: &mut Shortlists, counterpart: Counterpart) {
    let list = shortlists.entry(counterpart.asked).or_default();
    if list.iter().all(|found| found.hotel_id != counterpart.hotel_id) {
        list.push(Found {
            hotel_id: counterpart.hotel_id,
            property_id: counterpart.property_id,
        });
    }
}
