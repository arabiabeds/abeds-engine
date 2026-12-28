//! What is left of a booking when some of its rooms were cancelled.
//!
//! The figures of the booking never change. A room has the share of them that its own price has among the prices of
//! all rooms, and the shares add up to the cent, so the rooms that are gone and those that are left do too.

use abeds_db::retail_bookings::{RetailBooking, Room};
use abeds_search::round2;

/// The rooms nobody cancelled. One under review still counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Active {
    pub count: usize,
    pub net_total: f64,
    pub sale_total: f64,
    /// Of what the viewer's agency is charged.
    pub my_cost: f64,
}

impl Active {
    pub fn of(booking: &RetailBooking, my_cost: f64) -> Self {
        let rooms = &booking.rooms;
        let left = |total| {
            let shares = shares(total, rooms).into_iter().zip(rooms);
            round2(
                shares
                    .filter(|(_, room)| !room.is_cancelled())
                    .fold(0.0, |sum, (share, _)| sum + share),
            )
        };
        Self {
            count: rooms.iter().filter(|room| !room.is_cancelled()).count(),
            net_total: left(booking.net_total),
            sale_total: left(booking.sale_total),
            my_cost: left(my_cost),
        }
    }
}

/// The part of `total` that belongs to one room, 0 when the booking has no such room.
pub(crate) fn share_of_room(total: f64, rooms: &[Room], index: i64) -> f64 {
    let at = rooms.iter().rposition(|room| room.room_index == index);
    at.map_or(0.0, |at| shares(total, rooms)[at])
}

/// Splits `total` in proportion to the prices of the rooms, or equally when they have none. The last room takes what
/// rounding leaves.
pub(crate) fn shares(total: f64, rooms: &[Room]) -> Vec<f64> {
    let sum: f64 = rooms.iter().fold(0.0, |sum, room| sum + room.net_total);
    let mut given = 0.0;
    let mut shares: Vec<f64> = rooms
        .iter()
        .map(|room| {
            let part = if sum > 0.0 {
                room.net_total / sum
            } else {
                1.0 / rooms.len() as f64
            };
            round2(total * part)
        })
        .collect();
    if let Some((last, others)) = shares.split_last_mut() {
        for share in others {
            given += *share;
        }
        *last = round2(total - given);
    }
    shares
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A booking on credit whose rooms cost the agency this much.
    pub(crate) fn booking(prices: &[f64]) -> RetailBooking {
        let net_total = prices.iter().sum();
        RetailBooking {
            net_total,
            sale_total: net_total,
            rooms: rooms(prices),
            payment_method: "credit".to_owned(),
            ..Default::default()
        }
    }

    fn rooms(prices: &[f64]) -> Vec<Room> {
        let room = |(room_index, net_total): (i64, &f64)| Room {
            room_index,
            net_total: *net_total,
            ..Default::default()
        };
        (0..).zip(prices).map(room).collect()
    }

    #[test]
    fn shares_add_up_to_the_cent() {
        assert_eq!(shares(100.0, &rooms(&[1.0, 1.0, 1.0])), [33.33, 33.33, 33.34]);
        assert_eq!(shares(100.0, &rooms(&[300.0, 100.0])), [75.0, 25.0]);
        assert_eq!(shares(10.0, &rooms(&[0.0, 0.0])), [5.0, 5.0]);
        assert_eq!(shares(10.0, &rooms(&[])), [0.0; 0]);
    }
}
