//! One priced hotel: its rooms, its price for the party and the content that belongs to that price.
//!
//! The order of the steps matters. The rooms give the price, the price decides whose content is
//! shown, and the returned rates are an input of the tags. A filter on rates changes the price and
//! the tags once more, but not the content: see [`set_price`].

use jiff::Timestamp;

use crate::amenity::{hotel_amenities, hotel_tags, themes};
use crate::answer::Hotel;
use crate::catalogue::{Candidate, Property};
use crate::distance::kilometres;
use crate::money::{round1, round2};
use crate::offer::{Confirmation, Offer};
use crate::party::{Selection, cheapest};
use crate::rate_plan::cancels_free;
use crate::rooms::rooms;
use crate::{Search, Text};

/// Prices one hotel; `None` when it cannot take the whole party. A search for one room keeps a
/// hotel without a selection, at a price of 0.
///
/// The content is that of the supplier property whose rates make up the price, exactly as that
/// supplier sent it. The canonical hotel only fills a field this property leaves empty. Content of
/// two suppliers is never mixed, because a wrong mapping must not put one supplier's address or
/// photos next to another supplier's room.
pub(crate) fn hotel<'a>(candidate: &'a Candidate, offers: &[Offer<'a>], search: &Search<'a>) -> Option<Hotel<'a>> {
    let Search { catalogue, request, .. } = *search;
    let (rooms, has_unknown_currency) = rooms(offers, search);
    let selection = cheapest(&rooms, request.party.len());
    if selection.is_none() && request.party.len() > 1 {
        return None;
    }
    let fallback = || {
        catalogue
            .properties
            .get(catalogue.candidates.fallback_of.get(&candidate.hotel_id)?)
    };
    let winner = selection.as_ref().and_then(|s| catalogue.properties.get(s.property_id));
    let content = winner.or_else(fallback);

    // The property's own star, then the canonical hotel's, else 0 for unknown. Never a guess.
    let star = content
        .and_then(|c| known_star(c.star))
        .or(known_star(Some(candidate.star_rating)));
    let star = star.unwrap_or(0.0);
    let images = content.map_or(&[][..], |c| &c.images);
    // Looked for among the photos shown: a hero further back is not used.
    let hero = images.iter().find(|image| image.hero).or(images.first());
    let (latitude, longitude) = coordinates(content, candidate);
    let distance = |around| Some(kilometres(around, latitude?, longitude?));
    let names = content.map_or(&[][..], |c| &c.amenity_names);
    let text = |of: fn(&Property) -> &Text| content.map_or("", |content| &**of(content));
    let or = |own: &'a str, canonical: &'a str| if own.is_empty() { canonical } else { own };

    let mut hotel = Hotel {
        property_id: &candidate.hotel_id,
        content_property_id: text(|c| &c.property_id),
        name: or(text(|c| &c.name), &candidate.name),
        city: or(text(|c| &c.city), &candidate.city),
        country_code: or(text(|c| &c.country_code), &candidate.country_code),
        address: text(|c| &c.address),
        star_rating: star,
        category_name: text(|c| &c.category_name),
        image_url: hero.map_or("", |image| &*image.url),
        images,
        latitude,
        longitude,
        distance_km: request.around.and_then(distance),
        suppliers: distinct(rooms.iter().flat_map(|room| room.suppliers.iter().copied())),
        min_rate_per_night: 0.0,
        total_amount: 0.0,
        currency: &request.currency,
        refundable: false,
        amenities: hotel_amenities(names),
        themes: themes(names, text(|c| &c.category_name), star),
        property_tags: Vec::new(),
        room_tags: distinct(rooms.iter().flat_map(|room| room.tags.iter().copied())),
        rooms,
        has_unknown_currency,
    };
    set_price(&mut hotel, selection, search.now);
    Some(hotel)
}

/// Sets what follows from a hotel's rates and the selection out of them: the price, whether anything
/// is refundable, and the tags. Without a selection the price is 0.
pub(crate) fn set_price(hotel: &mut Hotel, selection: Option<Selection>, now: Timestamp) {
    let (nightly, total) = selection.map_or((0.0, 0.0), |s| (round2(s.nightly), round2(s.total)));
    let rates = || hotel.rooms.iter().flat_map(|room| &room.rates);
    let free_cancellation = rates().any(|rate| cancels_free(rate, now));
    let instant = rates().any(|rate| rate.confirmation == Some(Confirmation::Instant));
    let refundable = rates().any(|rate| rate.refundable);
    hotel.min_rate_per_night = nightly;
    hotel.total_amount = total;
    hotel.refundable = refundable;
    hotel.property_tags = hotel_tags(hotel.star_rating, nightly, free_cancellation, instant);
}

/// To one decimal. A star that is 0 or less after that is an unknown one.
pub(crate) fn known_star(star: Option<f64>) -> Option<f64> {
    star.map(round1).filter(|star| *star > 0.0)
}

/// The property's position, or the canonical hotel's when the property lacks either half. There, 0
/// and 0 together are a missing position, not a place.
fn coordinates(content: Option<&Property>, candidate: &Candidate) -> (Option<f64>, Option<f64>) {
    if let Some((latitude, longitude)) = content.and_then(|c| c.latitude.zip(c.longitude)) {
        return (Some(latitude), Some(longitude));
    }
    if candidate.latitude == 0.0 && candidate.longitude == 0.0 {
        return (None, None);
    }
    (Some(candidate.latitude), Some(candidate.longitude))
}

/// Each value once, in alphabetical order.
fn distinct<'a>(values: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = Vec::new();
    for value in values {
        if !seen.contains(&value) {
            seen.push(value);
        }
    }
    seen.sort_unstable();
    seen
}
