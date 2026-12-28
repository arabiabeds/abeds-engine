//! Which rooms a request is about, before the platform is asked.
//!
//! The platform checks all of this too. It is checked here first because the two bookings can differ, and because a
//! booking of an agency must not be claimed for a request that is refused.

use abeds_booking::cancel_refusal::{already_cancelled, awaits_confirmation, not_by_room};
use abeds_booking::selected_rooms;
use abeds_db::retail_bookings::{ON_REQUEST, RetailBooking, Room};
use abeds_foundation::error::ApiError;

/// A cancellation room by room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// The request named its rooms. Otherwise it is about everything that is left.
    is_named: bool,
    /// The rooms the request is about, in ascending order.
    pub covered: Vec<i64>,
    /// Those of them that are still booked. Without any the request asks for what has happened already.
    pub live: Vec<i64>,
}

impl Plan {
    /// `None` when the booking is cancelled as one: no room of it is gone, and the request names none or all.
    pub fn of(booking: &RetailBooking, named: &[i64]) -> Result<Option<Self>, ApiError> {
        let rooms = &booking.rooms;
        // A booking from before the rooms were kept has one.
        let count = rooms.len().max(1);
        let named = selected_rooms(named, count as i64)?;
        let has_lost_rooms = rooms.iter().any(Room::is_cancelled);
        if !has_lost_rooms && named.as_ref().is_none_or(|named| named.len() == count) {
            return Ok(None);
        }
        if rooms.len() < 2 {
            return Err(not_by_room());
        }
        let left = left(booking);
        let is_named = named.is_some();
        let covered = named.unwrap_or_else(|| sorted(rooms.iter()));
        let (live, gone): (Vec<i64>, Vec<i64>) = covered.iter().partition(|index| left.contains(index));
        if is_named && !live.is_empty() && !gone.is_empty() {
            return Err(already_cancelled(&gone));
        }
        // What was begun can always be finished.
        let is_completing = has_lost_rooms && live == left;
        if booking.status == ON_REQUEST && !live.is_empty() && !is_completing {
            return Err(awaits_confirmation());
        }
        Ok(Some(Self {
            is_named,
            covered,
            live,
        }))
    }

    /// The platform cancelled the whole booking, so the request became one about all of it.
    pub fn extend(&mut self, booking: &RetailBooking) {
        self.covered = sorted(booking.rooms.iter());
        self.live = left(booking);
    }

    /// The rooms as the platform is asked for them, none for everything that is left.
    pub fn asked(&self) -> &[i64] {
        if self.is_named { &self.live } else { &[] }
    }
}

/// The rooms that nobody cancelled, in ascending order.
pub(super) fn left(booking: &RetailBooking) -> Vec<i64> {
    sorted(booking.rooms.iter().filter(|room| !room.is_cancelled()))
}

fn sorted<'a>(rooms: impl Iterator<Item = &'a Room>) -> Vec<i64> {
    let mut indexes: Vec<i64> = rooms.map(|room| room.room_index).collect();
    indexes.sort_unstable();
    indexes
}

#[cfg(test)]
mod tests {
    use abeds_db::retail_bookings::{CANCELLED, CONFIRMED};
    use abeds_foundation::error::Code;

    use super::*;
    use crate::bookings::rooms::tests::booking;

    fn plan(rooms: &[&str], status: &str, named: &[i64]) -> Result<Option<Plan>, Code> {
        let mut booking = booking(&vec![100.0; rooms.len()]);
        status.clone_into(&mut booking.status);
        for (room, status) in booking.rooms.iter_mut().zip(rooms) {
            (*status).clone_into(&mut room.status);
        }
        Plan::of(&booking, named).map_err(|refusal| refusal.code)
    }

    #[test]
    fn a_booking_that_lost_no_room_is_cancelled_as_one() {
        for named in [&[][..], &[1, 0]] {
            assert_eq!(plan(&["", ""], CONFIRMED, named), Ok(None));
        }
        assert_eq!(plan(&[], CONFIRMED, &[0]), Ok(None));
        assert_eq!(plan(&[], CONFIRMED, &[1]), Err(Code::InvalidRequest));
    }

    #[test]
    fn what_is_left_is_asked_for_without_naming_it() {
        let rest = plan(&[CANCELLED, "", ""], CONFIRMED, &[]).unwrap().unwrap();
        assert_eq!(
            (&*rest.covered, &*rest.live, rest.asked()),
            (&[0, 1, 2][..], &[1, 2][..], &[][..])
        );
        let one = plan(&[CANCELLED, "", ""], CONFIRMED, &[2]).unwrap().unwrap();
        assert_eq!(one.asked(), [2]);
        assert_eq!(plan(&[CANCELLED, ""], CONFIRMED, &[0, 1]), Err(Code::Conflict));
    }

    /// The hotel has not said yes, so there is no part of a booking that could stay. The rest of one can still go.
    #[test]
    fn a_booking_on_request_loses_its_first_room_only_with_all_others() {
        assert_eq!(plan(&["", ""], ON_REQUEST, &[0]), Err(Code::Conflict));
        assert_eq!(plan(&["", ""], ON_REQUEST, &[]), Ok(None));
        assert_eq!(plan(&[CANCELLED, "", ""], ON_REQUEST, &[1]), Err(Code::Conflict));
        assert!(plan(&[CANCELLED, "", ""], ON_REQUEST, &[1, 2]).is_ok());
    }
}
