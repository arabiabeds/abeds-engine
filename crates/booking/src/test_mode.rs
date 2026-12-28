//! Quotes of a test credential, which reach no supplier.
//!
//! There are two kinds. A rate from a real search is quoted at the price the search showed, after the
//! same checks as for a live one, so that a client can test its whole way through. A made-up rate
//! (`rate_…`) needs no search: it is computed again from the property, the room and the stay.

use abeds_db::booking_room::BookingRoom;
use abeds_db::rooms::Detail;
use abeds_db::{AmenityDictionary, hotels, properties, rooms};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json::parse_rfc3339;
use abeds_search::free_until;
use abeds_search::sandbox::{self, TestRate, TestRoom};
use abeds_supplier::Confirmation;
use jiff::Timestamp;
use jiff::civil::Date;

use crate::amounts::sum;
use crate::confirmed::Confirmed;
use crate::failure::failed;
use crate::rooms::refundability;
use crate::selection::Selection;
use crate::stay::{Named, Stay, invalid, nights};

/// The places a room without any stated limit has.
const DEFAULT_MAX_OCCUPANCY: u32 = 2;

/// What a test booking is made of.
#[derive(Clone, Debug)]
pub(crate) struct TestHold {
    pub supplier_code: String,
    /// Our hotel, or empty when the offer belongs to none.
    pub hotel_id: String,
    pub property_id: String,
    pub room_id: String,
    pub rate_id: String,
    pub checkin: Date,
    pub checkout: Date,
    pub adults: u32,
    pub currency: String,
    pub total: f64,
    pub refundable: bool,
    pub confirmation: Confirmation,
    pub expires_at: Timestamp,
    pub rooms: Vec<BookingRoom>,
}

/// The answer a supplier would give if nothing had changed since the search.
pub(crate) fn as_searched(selection: &Selection) -> Confirmed {
    let offers = || selection.offers.iter().map(|item| &item.found.offer);
    let search = &selection.lead().live.search;
    let nights = f64::from(nights(search.checkin, search.checkout));
    let per_night = |total: f64| if nights > 0.0 { total / nights } else { total };

    let total = sum(offers().map(|offer| offer.total_amount));
    let refundable = offers().all(|offer| offer.refundable);
    let deadlines = offers().map(|offer| free_until(&offer.cancel_penalties));
    let earliest = deadlines
        .filter_map(|text| Some((parse_rfc3339(&text)?, text)))
        .min_by_key(|(at, _)| *at);

    // One offer has the terms of the whole; of several each room has its own.
    let rooms = if selection.is_combined() { selection.rooms() } else { 0 };
    let rooms = (0..rooms).map(|at| {
        let offer = &selection.of_room(at).found.offer;
        BookingRoom {
            nightly_amount: per_night(offer.total_amount),
            total_amount: offer.total_amount,
            refundable: offer.refundable,
            refundability: refundability(offer.refundability, None, offer.refundable)
                .as_str()
                .to_owned(),
            cancellation_policy: policy(offer.refundable).to_owned(),
            cancel_deadline: free_until(&offer.cancel_penalties).into_owned(),
            ..Default::default()
        }
    });
    Confirmed {
        nightly: per_night(total),
        total,
        refundable,
        refundability: None,
        cancellation_policy: policy(refundable).to_owned(),
        cancel_penalties: Vec::new(),
        cancel_deadline: earliest.map(|(_, text)| text.into_owned()).unwrap_or_default(),
        confirmation: confirmation(offers().map(|offer| offer.confirmation)),
        tax_lines: Vec::new(),
        remarks: Vec::new(),
        bed: String::new(),
        rooms: rooms.collect(),
    }
}

/// One hotel that has to confirm makes the whole wait.
fn confirmation(offers: impl IntoIterator<Item = Option<Confirmation>>) -> Confirmation {
    match offers.into_iter().any(|offer| offer == Some(Confirmation::OnRequest)) {
        true => Confirmation::OnRequest,
        false => Confirmation::Instant,
    }
}

fn policy(refundable: bool) -> &'static str {
    if refundable {
        "Refundable. The supplier's cancellation terms apply."
    } else {
        "Non-refundable. No refund is available for cancellation or no-show."
    }
}

/// A made-up rate that exists.
pub(crate) struct Found {
    /// The property and the room behind the ids of the request, which can be those of a hotel.
    pub property_id: String,
    pub room_id: String,
    pub room_name: String,
    pub rate: TestRate,
    pub confirmation: Confirmation,
}

/// Looks up a made-up rate the way the search made it: the same property, the same room and the same
/// star give the same price.
pub(crate) async fn find(named: &Named<'_>, stay: &Stay, amenities: &AmenityDictionary) -> Result<Found, ApiError> {
    let property = match property(named.property_id).await {
        Ok(found) => found.ok_or_else(|| {
            ApiError::not_found(format!("property {} was not found", named.property_id)).with_field("property_id")
        })?,
        Err(error) => return Err(failed("property lookup failed", &error)),
    };
    let rooms = rooms::of_property(&property.property_id, amenities).await;
    let rooms = rooms.map_err(|error| failed("room lookup failed", &error))?;
    let (room_name, max_occupancy) = room(&property.property_id, &rooms, named.room_id).ok_or_else(|| {
        let message = format!(
            "room {} does not belong to property {}",
            named.room_id, named.property_id
        );
        invalid("room_id", message)
    })?;
    let room_id = named.room_id.to_owned();

    let priced = sandbox::Stay {
        property_id: &property.property_id,
        room_id: &room_id,
        star: property.star.unwrap_or_default(),
        checkin: stay.checkin,
        nights: stay.nights,
    };
    let rate = sandbox::find(&priced, named.rate_id).ok_or_else(|| {
        let message = format!(
            "rate_id {} is not available for room {room_id} on these dates",
            named.rate_id
        );
        ApiError::not_found(message).with_field("rate_id")
    })?;
    if named.occupancy > i64::from(max_occupancy) {
        let message = format!(
            "occupancy {} exceeds the maximum of {max_occupancy} for room {room_id}",
            named.occupancy
        );
        return Err(ApiError::new(Code::RuleViolation, message).with_field("occupancy"));
    }
    Ok(Found {
        confirmation: sandbox::confirmation(&property.supplier_code, &property.property_id, &room_id),
        property_id: property.property_id,
        room_id,
        room_name,
        rate,
    })
}

/// The property with this id, or the one a hotel with this id shows.
async fn property(id: &str) -> abeds_db::Result<Option<properties::Head>> {
    if let Some(property) = properties::head(id).await? {
        return Ok(Some(property));
    }
    match hotels::presented_property(id).await? {
        Some(member) => properties::head(&member).await,
        None => Ok(None),
    }
}

/// The room's name and how many people it takes. The made-up room counts only for a property without any room
/// of its own, because a search offers it for no other.
fn room(property_id: &str, rooms: &[Detail], id: &str) -> Option<(String, u32)> {
    if rooms.is_empty() && id == TestRoom::id(property_id) {
        let room = TestRoom::of(property_id);
        return Some((room.name.to_owned(), room.max_occupancy));
    }
    let room = rooms.iter().find(|room| room.room_id == id)?;
    let max_occupancy = match room.max_occupancy {
        0 => DEFAULT_MAX_OCCUPANCY,
        stated => stated,
    };
    Some((room.name.clone(), max_occupancy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_hotel_that_has_to_confirm_makes_the_whole_wait() {
        let (instant, on_request) = (Some(Confirmation::Instant), Some(Confirmation::OnRequest));

        assert_eq!(confirmation([instant, on_request, None]), Confirmation::OnRequest);
        assert_eq!(confirmation([instant, None]), Confirmation::Instant);
    }
}
