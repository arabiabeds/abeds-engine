//! What a request's filters leave of a priced hotel.
//!
//! Two kinds, one after the other:
//!
//! - A filter on rates takes single rates away. The hotel keeps its other rates and gets the price
//!   they make, so a price filter then reads the price of what is still on offer.
//! - A filter on the hotel keeps or drops it as a whole.
//!
//! The filter by supplier is neither. It chooses the offers a hotel is built from, before all this.

use abeds_supplier::{Board, Refundability};

use crate::Search;
use crate::answer::{Hotel, RatePlan};
use crate::hotel::set_price;
use crate::party::cheapest;
use crate::request::Filters;
use crate::text::{equal_fold, lower_case};

/// The hotel as the filters leave it, or `None` when they drop it.
pub(crate) fn filtered<'a>(hotel: Hotel<'a>, search: &Search) -> Option<Hotel<'a>> {
    keep_rates(hotel, search).filter(|hotel| keeps(&search.request.filters, hotel))
}

/// Takes the unwanted rates away, then the rooms without a rate, then a hotel without a room or one
/// whose rates can no longer take the whole party.
///
/// The hotel keeps the content, the star, the room tags and the order of its rooms, even when the
/// rate that gave it them is gone: it is still the same hotel, only with fewer rates.
fn keep_rates<'a>(mut hotel: Hotel<'a>, search: &Search) -> Option<Hotel<'a>> {
    let filters = &search.request.filters;
    let is_filtered = filters.refundable_only
        || filters.breakfast_included
        || !filters.board_types.is_empty()
        || !filters.refundability.is_empty();
    if !is_filtered {
        return Some(hotel);
    }
    for room in &mut hotel.rooms {
        room.rates.retain(|rate| keeps_rate(filters, rate));
    }
    hotel.rooms.retain(|room| !room.rates.is_empty());
    if hotel.rooms.is_empty() {
        return None;
    }
    let party = search.request.party.len();
    let selection = cheapest(&hotel.rooms, party);
    if selection.is_none() && party > 1 {
        return None;
    }
    set_price(&mut hotel, selection, search.now);
    Some(hotel)
}

/// `refundable_only` asks the supplier's own boolean and `refundability` the finer value, which can
/// disagree for a partially refundable rate.
fn keeps_rate(filters: &Filters, rate: &RatePlan) -> bool {
    let is_wanted_board = |board: Board| filters.board_types.contains(&board);
    let is_wanted_refund = |refund: Refundability| filters.refundability.contains(&refund);
    (!filters.refundable_only || rate.refundable)
        && (!filters.breakfast_included || rate.includes_breakfast)
        && (filters.board_types.is_empty() || rate.board_type.is_some_and(is_wanted_board))
        && (filters.refundability.is_empty() || is_wanted_refund(rate.refundability))
}

/// Whether the hotel passes every filter on hotels. Of a list, the hotel must have every value.
fn keeps(filters: &Filters, hotel: &Hotel) -> bool {
    let (price, star) = (hotel.min_rate_per_night, hotel.star_rating);
    // Written as "not outside", because a bound that is no number excludes nothing.
    let is_within = |value: f64, min: Option<f64>, max: Option<f64>| {
        !min.is_some_and(|min| value < min) && !max.is_some_and(|max| value > max)
    };
    let asks_for_star = filters.star_min.is_some() || filters.star_max.is_some();
    let equals = |wanted: &str, value: &str| wanted.is_empty() || equal_fold(wanted, value);
    let amenities = hotel.amenities.iter().flat_map(|amenity| [amenity.name, amenity.code]);

    is_within(price, filters.price_min, filters.price_max)
        && !(asks_for_star && star <= 0.0)
        && is_within(star, filters.star_min, filters.star_max)
        && equals(&filters.country_code, hotel.country_code)
        && equals(&filters.city, hotel.city)
        && (filters.name_contains.is_empty() || lower_case(hotel.name).contains(&lower_case(&filters.name_contains)))
        && has_all(&filters.category, [hotel.category_name])
        && has_all(&filters.amenities, amenities)
        && has_all(&filters.themes, hotel.themes.iter().copied())
        && has_all(&filters.tags, hotel.property_tags.iter().copied())
        && has_all(&filters.room_tags, hotel.room_tags.iter().copied())
}

fn has_all<'a>(wanted: &[String], values: impl IntoIterator<Item = &'a str, IntoIter: Clone>) -> bool {
    let values = values.into_iter();
    wanted
        .iter()
        .all(|wanted| values.clone().any(|value| equal_fold(value.trim(), wanted.trim())))
}
