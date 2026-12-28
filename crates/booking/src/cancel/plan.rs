//! Which rooms of a booking a request is about, before anybody is asked.

use abeds_db::booking_room::BookingRoom;
use abeds_db::bookings::Booking;
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json;
use abeds_search::round2;
use jiff::Timestamp;

use crate::cancel::refusal::{already_cancelled, awaits_confirmation, not_by_room, refused};
use crate::refund::{CANCELLED, RoomRefund, is_cancelled, sale_of};
use crate::stay::invalid;

/// What a request means for the booking as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// The rooms the request is about, in ascending order.
    pub covered: Vec<i64>,
    /// Those of them that are still booked. The others were cancelled before.
    pub live: Vec<i64>,
    /// Nothing stays booked after these.
    pub is_last: bool,
    /// It takes the rest of a booking that has lost rooms before. That must always be possible, so it
    /// passes where the first cancellation of a room would not.
    pub is_completing: bool,
}

impl Plan {
    /// `named` is a [`selection`], or `None` for the whole booking. Naming a cancelled room next to a live
    /// one is refused: a client that does so does not know what it still has.
    pub fn new(booking: &Booking, named: Option<Vec<i64>>) -> Result<Self, ApiError> {
        let is_gone = |index: &i64| room(booking, *index).is_some_and(is_cancelled);
        let mut all: Vec<i64> = match booking.rooms.as_slice() {
            [] => (0..count(booking)).collect(),
            rooms => rooms.iter().map(|room| room.room_index).collect(),
        };
        all.sort_unstable();
        let is_named = named.is_some();
        let covered = named.unwrap_or_else(|| all.clone());
        let (gone, live): (Vec<i64>, Vec<i64>) = covered.iter().partition(|index| is_gone(index));
        if is_named && !gone.is_empty() && !live.is_empty() {
            return Err(already_cancelled(&gone));
        }
        all.retain(|index| !is_gone(index));
        let is_last = !live.is_empty() && live.len() == all.len();
        Ok(Self {
            is_completing: live == all && !live.is_empty() && has_cancelled_room(booking),
            is_last,
            covered,
            live,
        })
    }
}

/// The rooms in the values of a query field `room_indexes`, which can be sent as a list, several times, or both.
pub fn listed_rooms<'a>(values: impl Iterator<Item = &'a str>) -> Result<Vec<i64>, ApiError> {
    let lists = values.filter(|list| !list.trim().is_empty());
    let rooms = lists.flat_map(|list| list.split(',')).map(str::trim).map(|text| {
        text.parse().map_err(|_| {
            let message = format!("room_indexes must be whole numbers separated by commas; {text:?} is not one");
            invalid("room_indexes", message)
        })
    });
    rooms.collect()
}

/// The rooms a client named, checked and in ascending order. `None` when it named none. A room that is
/// named twice is refused, because it can be a typing error for another one.
pub(super) fn selection(named: &[i64], booking: &Booking) -> Result<Option<Vec<i64>>, ApiError> {
    selected_rooms(named, count(booking))
}

/// [`selection`] in a booking of `count` rooms.
pub fn selected_rooms(named: &[i64], count: i64) -> Result<Option<Vec<i64>>, ApiError> {
    if named.is_empty() {
        return Ok(None);
    }
    let mut rooms = named.to_vec();
    rooms.sort_unstable();
    for (at, room) in rooms.iter().enumerate() {
        let problem = if *room < 0 {
            format!("room_indexes must not contain a negative index ({room})")
        } else if at > 0 && rooms[at - 1] == *room {
            format!("room_indexes must not repeat a room ({room} is listed more than once)")
        } else if *room >= count {
            format!("room_indexes names room {room} but the booking has {count} room(s); room indexes start at 0")
        } else {
            continue;
        };
        return Err(invalid("room_indexes", problem));
    }
    Ok(Some(rooms))
}

/// Whether the booking is cancelled as one. Once a room is gone, it goes room by room.
pub(super) fn takes_whole(booking: &Booking, named: Option<&[i64]>) -> bool {
    let is_all = named.is_none_or(|rooms| rooms.len() as i64 == count(booking));
    !has_cancelled_room(booking) && (is_all || booking.is_cancelled())
}

pub(super) fn has_cancelled_room(booking: &Booking) -> bool {
    booking.rooms.iter().any(is_cancelled)
}

pub(super) fn room(booking: &Booking, index: i64) -> Option<&BookingRoom> {
    booking.rooms.iter().find(|room| room.room_index == index)
}

/// What the cancelled rooms were sold for.
pub(super) fn gone(booking: &Booking) -> f64 {
    let cancelled = booking.rooms.iter().filter(|room| is_cancelled(room));
    cancelled.fold(0.0, |sum, room| sum + sale_of(room))
}

/// The booking after these rooms were cancelled. With the last one it ends as a whole, and the client has
/// got back what it got for every room.
pub(super) fn mark(booking: &mut Booking, refunds: &[RoomRefund], now: Timestamp) {
    for room in &mut booking.rooms {
        if let Some(refund) = refunds.iter().find(|refund| refund.room_index == room.room_index) {
            CANCELLED.clone_into(&mut room.status);
            room.cancelled_at = json::rfc3339(now);
            (room.refund_amount, room.penalty_amount) = (Some(refund.refund), Some(refund.penalty));
        }
    }
    booking.updated_at = now;
    if !booking.rooms.iter().all(is_cancelled) {
        return;
    }
    CANCELLED.clone_into(&mut booking.status);
    let sum = |amount: fn(&BookingRoom) -> Option<f64>| {
        round2(
            booking
                .rooms
                .iter()
                .filter_map(amount)
                .fold(0.0, |sum, amount| sum + amount),
        )
    };
    let (refund, penalty) = (sum(|room| room.refund_amount), sum(|room| room.penalty_amount));
    (booking.cancel_refund, booking.cancel_penalty) = (Some(refund), Some(penalty));
}

/// A booking from before the rooms were kept has only their number.
fn count(booking: &Booking) -> i64 {
    match booking.rooms.len() {
        0 => booking.room_count.max(1),
        count => count as i64,
    }
}

pub(super) fn check_not_pending(booking: &Booking) -> Result<(), ApiError> {
    if booking.status.eq_ignore_ascii_case("PENDING") {
        return Err(awaits_confirmation());
    }
    Ok(())
}

/// Without terms of its own there is no price for a room.
pub(super) fn check_breakdown(booking: &Booking) -> Result<(), ApiError> {
    if booking.rooms.is_empty() {
        return Err(not_by_room());
    }
    Ok(())
}

pub(super) fn not_active(itinerary_id: &str) -> ApiError {
    let message = format!("itinerary {itinerary_id} has no active room that can be cancelled");
    refused(Code::Conflict, message, "booking_not_active")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn booking(rooms: &[(i64, &str)], room_count: i64) -> Booking {
        let room = |&(room_index, status): &(i64, &str)| BookingRoom {
            room_index,
            status: status.to_owned(),
            ..Default::default()
        };
        Booking {
            rooms: rooms.iter().map(room).collect(),
            room_count,
            ..Default::default()
        }
    }

    /// Only what was begun may be finished where a first room could not be cancelled.
    #[test]
    fn a_booking_that_lost_no_room_is_not_completed() {
        let whole = Plan::new(&booking(&[(0, ""), (1, "")], 2), Some(vec![0, 1])).unwrap();
        assert!(whole.is_last && !whole.is_completing);

        let rest = Plan::new(&booking(&[(0, CANCELLED), (1, "")], 2), Some(vec![1])).unwrap();
        assert!(rest.is_last && rest.is_completing);
    }

    #[test]
    fn a_booking_has_a_room_even_when_nobody_wrote_down_how_many() {
        let booking = booking(&[], 0);
        assert_eq!(selection(&[0], &booking).unwrap(), Some(vec![0]));
        assert!(takes_whole(&booking, Some(&[0])));
        assert!(selection(&[1], &booking).is_err());
    }
}
