//! The rooms of one hotel, built from its supplier offers.
//!
//! ```text
//! all prices:   offers -> group     one group per supplier room, one offer per rate and requested rooms
//! best prices:  offers -> collapse  one offer per canonical room and requested rooms
//!
//! then for both         -> describe   our content of the room
//!                       -> rate_plan  one plan per offer
//! ```
//!
//! Offers are handled by index, not copied: this runs for every hotel of a search, and an offer is
//! a few hundred bytes.

use std::cmp::Ordering;

use hashbrown::HashMap;

use crate::amenity::room_amenities;
use crate::answer::{Amenity, RatePlan, Room};
use crate::catalogue::Catalogue;
use crate::money::compare;
use crate::offer::Offer;
use crate::priority::SupplierPriority;
use crate::rate_plan::rate_plan;
use crate::sandbox::TestRoom;
use crate::{FxTable, Search};

/// What offers are compared in. Exchange rates are per 1 USD, so comparing in it does not depend on
/// the currency the caller asked for.
const BASE_CURRENCY: &str = "USD";

/// The rooms of the view the caller asked for, cheapest first, and whether the currency of some offer
/// has no exchange rate.
pub(crate) fn rooms<'a>(offers: &[Offer<'a>], search: &Search<'a>) -> (Vec<Room<'a>>, bool) {
    let prices: Vec<Price> = offers.iter().map(|offer| Price::of(offer, search.fx)).collect();
    let has_unknown_currency = prices.iter().any(|price| price.in_base.is_none());
    let rooms = if search.request.best_rate_only {
        best_prices(offers, &prices, search)
    } else {
        all_prices(offers, &prices, search)
    };
    (rooms, has_unknown_currency)
}

/// One row per supplier room with all its rates. Offers of different suppliers are never merged, nor
/// are two supplier rooms that are mapped to the same canonical room.
///
/// Rows are ordered by price, then name, then the supplier room itself. The last one is unique, so
/// the order does not depend on which supplier answered first.
fn all_prices<'a>(offers: &[Offer<'a>], prices: &[Price], search: &Search<'a>) -> Vec<Room<'a>> {
    let groups = group(offers, prices, search.priority);
    let mut rows: Vec<(&Group, Description)> = groups
        .iter()
        .map(|group| (group, describe(search.catalogue, &offers[group.best])))
        .collect();
    rows.sort_unstable_by(|(a, a_room), (b, b_room)| {
        prices[a.best]
            .compare(&prices[b.best])
            .then_with(|| a_room.name.cmp(b_room.name))
            .then_with(|| room_key(&offers[a.best]).cmp(&room_key(&offers[b.best])))
    });
    let build = |(group, room): (&Group, Description<'a>)| {
        let best = &offers[group.best];
        let mut rates: Vec<RatePlan> = group.members.iter().map(|&i| rate_plan(&offers[i], search)).collect();
        rates.sort_unstable_by(compare_plans);
        Room {
            suppliers: vec![best.supplier_code],
            ..room_of(best, room, rates)
        }
    };
    rows.into_iter().map(build).collect()
}

/// One row with one rate per canonical room and requested rooms: the best offer of all suppliers for
/// it. A supplier's room without a canonical one is a row of its own.
///
/// Rows are ordered by price, then the name the best offer gives the room, then the row itself.
fn best_prices<'a>(offers: &[Offer<'a>], prices: &[Price], search: &Search<'a>) -> Vec<Room<'a>> {
    let mut best_of: HashMap<(RoomKey, &str, &[u8]), usize> = HashMap::with_capacity(offers.len());
    for (i, offer) in offers.iter().enumerate() {
        let canonical = search.catalogue.canonical_room_of.get(offer.source_room_id);
        let row = match canonical.map_or("", |id| &**id) {
            "" => (room_key(offer), ""),
            canonical => (RoomKey::default(), canonical),
        };
        let best = best_of.entry((row.0, row.1, &offer.room_indexes)).or_insert(i);
        if is_better(offers, prices, search.priority, i, *best) {
            *best = i;
        }
    }
    let mut rows: Vec<_> = best_of.into_iter().collect();
    rows.sort_unstable_by(
        |((a_room, a_canonical, a_covers), a), ((b_room, b_canonical, b_covers), b)| {
            prices[*a]
                .compare(&prices[*b])
                .then_with(|| offers[*a].room_name.cmp(offers[*b].room_name))
                .then_with(|| (a_canonical, a_room).cmp(&(b_canonical, b_room)))
                .then_with(|| covers(a_covers).cmp(&covers(b_covers)))
        },
    );
    let build = |(_, i): (_, usize)| {
        let best = &offers[i];
        room_of(best, describe(search.catalogue, best), vec![rate_plan(best, search)])
    };
    rows.into_iter().map(build).collect()
}

fn room_of<'a>(best: &Offer<'a>, room: Description<'a>, rates: Vec<RatePlan<'a>>) -> Room<'a> {
    Room {
        room_id: best.source_room_id,
        name: room.name,
        supplier_code: best.supplier_code,
        suppliers: Vec::new(),
        bed_summary: room.bed_summary,
        max_occupancy: room.max_occupancy,
        room_category: room.category,
        images: &[],
        amenities: room.amenities,
        tags: room.tags,
        rates,
    }
}

/// Cheapest first, then by ids, so that the order does not depend on which offer came first.
fn compare_plans(a: &RatePlan, b: &RatePlan) -> Ordering {
    compare(a.nightly_rate, b.nightly_rate)
        .then_with(|| a.rate_id.cmp(b.rate_id))
        .then_with(|| a.supplier_code.cmp(b.supplier_code))
        // As text, the way the Go service orders them: `10` comes before `2`.
        .then_with(|| covers(&a.room_indexes).cmp(&covers(&b.room_indexes)))
}

fn covers(indexes: &[u8]) -> String {
    indexes.iter().map(u8::to_string).collect::<Vec<_>>().join(",")
}

/// An offer's price for comparison. A currency without a rate loses to every known one: its amount
/// cannot be compared, and a guess could put an expensive offer first.
struct Price<'a> {
    in_base: Option<f64>,
    currency: &'a str,
    total: f64,
}

impl<'a> Price<'a> {
    fn of(offer: &Offer<'a>, fx: &FxTable) -> Self {
        Self {
            in_base: fx.convert(offer.total_amount, offer.currency, BASE_CURRENCY),
            currency: offer.currency,
            total: offer.total_amount,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self.in_base, other.in_base) {
            (Some(a), Some(b)) => compare(a, b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            // The amounts share no known unit, so they are not compared across currencies: the
            // order is arbitrary, but always the same.
            (None, None) => self.currency.cmp(other.currency).then(compare(self.total, other.total)),
        }
    }
}

/// Whether offer `a` beats offer `b`, both by their place. Only a better one replaces the best so
/// far, so the first of two equal offers stays.
fn is_better(offers: &[Offer], prices: &[Price], priority: &SupplierPriority, a: usize, b: usize) -> bool {
    let (a_code, b_code) = (offers[a].supplier_code, offers[b].supplier_code);
    prices[a]
        .compare(&prices[b])
        .then_with(|| priority.of(a_code).cmp(&priority.of(b_code)))
        .then_with(|| a_code.cmp(b_code))
        .is_lt()
}

/// A supplier, its property and its room. The property belongs in the key because a supplier's room
/// ids need not be unique across its own hotels.
type RoomKey<'a> = (&'a str, &'a str, &'a str);

fn room_key<'a>(offer: &Offer<'a>) -> RoomKey<'a> {
    (offer.supplier_code, offer.property_id, offer.source_room_id)
}

/// The offers of one supplier room, as indexes: one per rate and requested rooms.
struct Group {
    best: usize,
    members: Vec<usize>,
}

/// Groups offers by supplier room, both in first-seen order, keeping the cheapest offer of each
/// identity and the first one on a tie.
///
/// An identity is a rate and the requested rooms it prices: the same rate for another room of the
/// party is an offer of its own.
fn group(offers: &[Offer], prices: &[Price], priority: &SupplierPriority) -> Vec<Group> {
    let better = |a, b| is_better(offers, prices, priority, a, b);
    let mut groups: Vec<Group> = Vec::new();
    let mut room_of: HashMap<RoomKey, usize> = HashMap::new();
    let mut slot_of: HashMap<(usize, &str, &[u8]), usize> = HashMap::with_capacity(offers.len());
    let mut previous: Option<(RoomKey, usize)> = None;
    for (i, offer) in offers.iter().enumerate() {
        let key = room_key(offer);
        // A supplier's offers of one room usually arrive together.
        let room = match previous {
            Some((same, room)) if same == key => room,
            _ => *room_of.entry(key).or_insert_with(|| {
                groups.push(Group {
                    best: i,
                    members: Vec::new(),
                });
                groups.len() - 1
            }),
        };
        previous = Some((key, room));
        let members = &mut groups[room].members;
        match slot_of.entry((room, offer.rate_id, &offer.room_indexes[..])) {
            hashbrown::hash_map::Entry::Vacant(slot) => {
                slot.insert(members.len());
                members.push(i);
            }
            hashbrown::hash_map::Entry::Occupied(slot) => {
                let kept = &mut members[*slot.get()];
                if better(i, *kept) {
                    *kept = i;
                }
            }
        }
    }
    for group in &mut groups {
        let cheapest = group
            .members
            .iter()
            .copied()
            .reduce(|best, i| if better(i, best) { i } else { best });
        group.best = cheapest.unwrap_or(group.best);
    }
    groups
}

/// How a row describes an offered room: our content of that room, that of a test room, or two guests
/// and nothing more.
struct Description<'a> {
    name: &'a str,
    bed_summary: &'a str,
    category: &'a str,
    max_occupancy: u32,
    amenities: Vec<Amenity<'a>>,
    tags: Vec<&'a str>,
}

/// The offer's own room name stays, because the customer sees the room as its supplier sells it;
/// ours only fills an empty one. The view and the category count as tags of the room.
fn describe<'a>(catalogue: &'a Catalogue, offer: &Offer<'a>) -> Description<'a> {
    let or = |own: &'a str, ours: &'a str| if own.is_empty() { ours } else { own };
    let Some(room) = catalogue.rooms.get(offer.source_room_id) else {
        let test = TestRoom::find(offer.property_id, offer.source_room_id);
        return Description {
            name: or(offer.room_name, test.map_or("", |room| room.name)),
            bed_summary: test.map_or("", |room| room.bed_summary),
            category: test.map_or("", |room| room.category),
            max_occupancy: test.map_or(2, |room| room.max_occupancy),
            amenities: Vec::new(),
            tags: Vec::new(),
        };
    };
    let own = room.tags.iter().chain([&room.view_type, &room.category]);
    let mut tags: Vec<&str> = own.map(|tag| tag.trim()).filter(|tag| !tag.is_empty()).collect();
    tags.sort_unstable();
    tags.dedup();
    Description {
        name: or(offer.room_name, &room.name),
        bed_summary: &room.bed_summary,
        category: &room.category,
        max_occupancy: if room.max_occupancy > 0 { room.max_occupancy } else { 2 },
        amenities: room_amenities(&room.amenity_names),
        tags,
    }
}
