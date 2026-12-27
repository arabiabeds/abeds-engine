//! The guests a client names for a booking.
//!
//! A test credential and the portal always book as "Test Test": what they try out must never look like
//! a real guest to a hotel.

use abeds_db::booking_room::{BookingRoom, RoomGuest};
use abeds_foundation::error::ApiError;
use abeds_search::request::{MAX_ROOMS, calendar_day};
use abeds_supplier as supplier;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;

use crate::stay::invalid;

/// The most bytes a title has; the longest that is common is `MISS`.
const MAX_TITLE: usize = 8;

/// The lead guest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Guest {
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub phone: String,
    /// Optional. A supplier that needs a billing address uses our own.
    pub address: Address,
    pub title: String,
    pub birth_date: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Address {
    pub line1: String,
    pub city: String,
    pub state_province: String,
    pub postal_code: String,
    pub country_code: String,
}

/// Who sleeps in a requested room: the adults first, then the children in the order of their ages.
/// Whoever is not named gets a name from the supplier's side of our system.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct RoomGuests {
    /// Counted from 0.
    pub room_index: i64,
    pub guests: Vec<RoomGuest>,
}

impl Guest {
    /// The guest as it is booked.
    pub(crate) fn checked(mut self, is_test: bool, now: Timestamp) -> Result<Self, ApiError> {
        if is_test {
            (self.first_name, self.last_name) = test_name();
        }
        if self.first_name.trim().is_empty() || self.last_name.trim().is_empty() {
            return Err(invalid("guest", "guest.first_name and guest.last_name are required"));
        }
        if !self.email.contains('@') {
            return Err(invalid("guest.email", "a valid guest.email is required"));
        }
        self.title = title(&self.title).ok_or_else(|| {
            let message = "guest.title must be a short honorific such as MR, MRS or MS";
            invalid("guest.title", message)
        })?;
        self.birth_date = birth_date(&self.birth_date, now).ok_or_else(|| {
            let message = "guest.birth_date must be a past date in YYYY-MM-DD";
            invalid("guest.birth_date", message)
        })?;
        Ok(self)
    }
}

/// Checks the guests of the rooms as far as that is possible without knowing what is booked.
pub(crate) fn check(rooms: &mut [RoomGuests], is_test: bool, now: Timestamp) -> Result<(), ApiError> {
    if rooms.len() > MAX_ROOMS {
        return Err(refused(format!("rooms names at most {MAX_ROOMS} rooms")));
    }
    let mut is_named = [false; MAX_ROOMS];
    for room in rooms {
        let place = usize::try_from(room.room_index)
            .ok()
            .and_then(|at| is_named.get_mut(at));
        match place {
            Some(is_named) if !*is_named => *is_named = true,
            _ => {
                let message = "each rooms[].room_index must name a different requested room (0-based)";
                return Err(refused(message));
            }
        }
        for guest in &mut room.guests {
            if is_test {
                (guest.first_name, guest.last_name) = test_name();
            }
            guest.first_name = guest.first_name.trim().to_owned();
            guest.last_name = guest.last_name.trim().to_owned();
            if guest.first_name.is_empty() || guest.last_name.is_empty() {
                return Err(refused("every rooms[].guests[] needs a first_name and a last_name"));
            }
            guest.title = title(&guest.title)
                .ok_or_else(|| refused("rooms[].guests[].title must be a short honorific such as MR, MRS or MS"))?;
            guest.birth_date = birth_date(&guest.birth_date, now)
                .ok_or_else(|| refused("rooms[].guests[].birth_date must be a past date in YYYY-MM-DD"))?;
        }
    }
    Ok(())
}

/// Checks that the rooms are there and that nobody sleeps on the floor.
pub(crate) fn fit(rooms: &[RoomGuests], held: &[BookingRoom], count: usize) -> Result<(), ApiError> {
    for RoomGuests { room_index, guests } in rooms {
        let at = *room_index as usize;
        if at >= count {
            let message = format!("rooms[].room_index {at} is not a requested room (the quote has {count})");
            return Err(refused(message));
        }
        let Some(room) = held.get(at).filter(|room| room.adults > 0) else {
            continue;
        };
        let places = room.adults as usize + room.children_ages.len();
        if guests.len() > places {
            let message = format!("room {at} holds {places} guests; rooms[].guests names {}", guests.len());
            return Err(refused(message));
        }
    }
    Ok(())
}

/// Writes the named guests into their rooms.
pub(crate) fn name(rooms: &mut [BookingRoom], named: &[RoomGuests]) {
    for RoomGuests { room_index, guests } in named.iter().filter(|room| !room.guests.is_empty()) {
        for room in rooms.iter_mut().filter(|room| room.room_index == *room_index) {
            room.guests.clone_from(guests);
        }
    }
}

impl From<&Guest> for supplier::Guest {
    fn from(guest: &Guest) -> Self {
        let Guest { address, .. } = guest;
        Self {
            first_name: guest.first_name.clone(),
            last_name: guest.last_name.clone(),
            email: guest.email.clone(),
            phone: guest.phone.clone(),
            address: supplier::Address {
                line1: address.line1.clone(),
                city: address.city.clone(),
                state_province: address.state_province.clone(),
                postal_code: address.postal_code.clone(),
                country_code: address.country_code.clone(),
            },
            title: guest.title.clone(),
            birth_date: guest.birth_date.clone(),
        }
    }
}

impl From<&RoomGuests> for supplier::RoomGuests {
    fn from(room: &RoomGuests) -> Self {
        let guests = room.guests.iter().map(|guest| supplier::RoomGuest {
            first_name: guest.first_name.clone(),
            last_name: guest.last_name.clone(),
            title: guest.title.clone(),
            birth_date: guest.birth_date.clone(),
        });
        Self {
            room_index: room.room_index as usize,
            guests: guests.collect(),
        }
    }
}

pub(crate) fn test_name() -> (String, String) {
    ("Test".to_owned(), "Test".to_owned())
}

/// `None` when it is too long to be one. It may be missing.
fn title(sent: &str) -> Option<String> {
    let title = sent.trim().to_uppercase();
    (title.len() <= MAX_TITLE).then_some(title)
}

/// `None` when it is no day, or a day to come. It may be missing.
fn birth_date(sent: &str, now: Timestamp) -> Option<String> {
    let date = sent.trim();
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    let is_good = date.is_empty() || calendar_day(date).is_some_and(|date| date <= today);
    is_good.then(|| date.to_owned())
}

fn refused(message: impl Into<String>) -> ApiError {
    invalid("rooms", message)
}
