//! The answers of a cancellation and what they say in words.

use std::time::Instant;

use abeds_db::booking_room::BookingRoom;
use abeds_db::bookings::Booking;
use abeds_search::round2;

use crate::cancel::plan::{has_cancelled_room, room};
use crate::cancel::{CancelTerms, Cancelled, CancelledRooms, RoomLine, is_free};
use crate::refund::{CANCELLED, Refund, RoomRefund, active_total, is_cancelled};

/// A booking that was cancelled as a whole just now.
pub(super) fn whole(booking: &Booking, refund: f64, penalty: f64, reason: &str, started: Instant) -> Cancelled {
    let subject = format!("Itinerary {}", booking.itinerary_id);
    let mut message = outcome(&subject, refund, penalty, &booking.currency);
    add_reason(&mut message, reason);
    cancelled(booking, refund, message, started)
}

/// A booking that had been cancelled before. The refund is the one of then: after a penalty, a second
/// request must not read as if everything had come back.
pub(super) fn whole_again(booking: &Booking, refund: f64, started: Instant) -> Cancelled {
    let message = format!(
        "Itinerary was already cancelled; nothing changed. Refund was {refund:.2} {}.",
        booking.currency
    );
    let mut answer = cancelled(booking, refund, message, started);
    if has_cancelled_room(booking) {
        let rooms: Vec<RoomLine> = booking
            .rooms
            .iter()
            .filter(|room| is_cancelled(room))
            .map(stored)
            .collect();
        let penalty = booking.cancel_penalty.unwrap_or_else(|| sums(&rooms).1);
        answer.by_room = Some(by_room(booking, penalty, Vec::new(), rooms));
    }
    answer
}

fn cancelled(booking: &Booking, refund: f64, message: String, started: Instant) -> Cancelled {
    Cancelled {
        itinerary_id: booking.itinerary_id.clone(),
        is_test: false,
        status: CANCELLED.to_owned(),
        refund,
        currency: booking.currency.clone(),
        message,
        took: started.elapsed(),
        by_room: None,
        total: booking.total,
        supplier_refund: None,
    }
}

/// Rooms that were cancelled one by one. `booking` is the booking afterwards, `newly` are the rooms this
/// request cancelled; without any, it only repeats what had happened before.
pub(super) fn rooms(booking: &Booking, covered: &[i64], newly: Vec<i64>, reason: &str, started: Instant) -> Cancelled {
    let lines = covered.iter().filter_map(|index| room(booking, *index));
    let lines = lines.filter(|room| is_cancelled(room)).map(|room| RoomLine {
        was_cancelled: !newly.contains(&room.room_index),
        ..stored(room)
    });
    let lines: Vec<RoomLine> = lines.collect();
    let (refund, penalty) = sums(&lines);
    let currency = &booking.currency;
    let is_replay = newly.is_empty();
    let has_earlier = lines.iter().any(|line| line.was_cancelled);
    let rooms = by_room(booking, penalty, newly, lines);

    let message = if is_replay {
        let indexes: Vec<i64> = rooms.rooms.iter().map(|line| line.room_index).collect();
        format!(
            "{} already cancelled; nothing changed. Refund was {refund:.2} {currency}.",
            numbered(&indexes, "was", "were")
        )
    } else {
        let subject = format!(
            "{} itinerary {}",
            numbered(&rooms.newly, "of", "of"),
            booking.itinerary_id
        );
        let mut message = outcome(&subject, refund, penalty, currency);
        if has_earlier {
            message += " The refund includes rooms cancelled earlier.";
        }
        let total = rooms.active_total;
        message += &match rooms.active_rooms {
            0 => " The itinerary is now cancelled.".to_owned(),
            1 => format!(" 1 room remains active (total {total:.2} {currency})."),
            count => format!(" {count} rooms remain active (total {total:.2} {currency})."),
        };
        add_reason(&mut message, reason);
        message
    };
    Cancelled {
        status: booking.status.clone(),
        by_room: Some(rooms),
        ..cancelled(booking, refund, message, started)
    }
}

fn by_room(booking: &Booking, penalty: f64, newly: Vec<i64>, rooms: Vec<RoomLine>) -> CancelledRooms {
    CancelledRooms {
        penalty,
        newly,
        rooms,
        active_rooms: booking.rooms.iter().filter(|room| !is_cancelled(room)).count() as i64,
        active_total: active_total(booking).unwrap_or(booking.total),
    }
}

/// What cancelling the whole booking would cost. The supplier's deadline fills in when we stored none.
pub(super) fn terms_of_whole(booking: &Booking, refund: Refund, deadline: &str, started: Instant) -> CancelTerms {
    let first = if refund.deadline.is_empty() {
        deadline.to_owned()
    } else {
        refund.deadline
    };
    terms(booking, refund.refund, refund.penalty, first, Vec::new(), started)
}

/// What cancelling the covered rooms would cost: `refunds` for the live ones, and for the others what they
/// did cost.
pub(super) fn terms_of_rooms(
    booking: &Booking,
    covered: &[i64],
    refunds: &[RoomRefund],
    deadline: &str,
    started: Instant,
) -> CancelTerms {
    let line = |index: &i64| match refunds.iter().find(|refund| refund.room_index == *index) {
        Some(refund) => Some(RoomLine {
            room_index: *index,
            refund: refund.refund,
            penalty: refund.penalty,
            deadline: refund.deadline.clone(),
            ..Default::default()
        }),
        None => room(booking, *index).filter(|room| is_cancelled(room)).map(stored),
    };
    let lines: Vec<RoomLine> = covered.iter().filter_map(line).collect();
    let (refund, penalty) = sums(&lines);
    let deadlines = lines
        .iter()
        .map(|line| line.deadline.as_str())
        .filter(|text| !text.is_empty());
    let first = deadlines.min().unwrap_or(deadline).to_owned();
    let mut terms = terms(booking, refund, penalty, first, lines, started);
    if refunds.is_empty() {
        let were = numbered(covered, "was", "were");
        terms.message = format!(
            "{were} already cancelled; the refund was {refund:.2} {}.",
            booking.currency
        );
    }
    terms
}

fn terms(
    booking: &Booking,
    refund: f64,
    penalty: f64,
    deadline: String,
    rooms: Vec<RoomLine>,
    started: Instant,
) -> CancelTerms {
    let currency = &booking.currency;
    let message = if !is_free(refund, penalty) {
        format!("Cancellation penalty is {penalty:.2} {currency}, refund is {refund:.2} {currency}.")
    } else if deadline.is_empty() {
        format!("Cancelling now is free. Full refund of {refund:.2} {currency}.")
    } else {
        format!("Free cancellation applies until {deadline}. Full refund of {refund:.2} {currency}.")
    };
    CancelTerms {
        itinerary_id: booking.itinerary_id.clone(),
        currency: currency.clone(),
        refund,
        penalty,
        deadline,
        message,
        took: started.elapsed(),
        rooms,
        total: booking.total,
    }
}

fn stored(room: &BookingRoom) -> RoomLine {
    RoomLine {
        room_index: room.room_index,
        refund: room.refund_amount.unwrap_or(0.0),
        penalty: room.penalty_amount.unwrap_or(0.0),
        deadline: String::new(),
        was_cancelled: true,
        cancelled_at: room.cancelled_at.clone(),
    }
}

/// Refund and penalty of all lines together.
fn sums(lines: &[RoomLine]) -> (f64, f64) {
    let sum = |amount: fn(&RoomLine) -> f64| round2(lines.iter().fold(0.0, |sum, line| sum + amount(line)));
    (sum(|line| line.refund), sum(|line| line.penalty))
}

fn outcome(subject: &str, refund: f64, penalty: f64, currency: &str) -> String {
    let rest = if refund > 0.0 && penalty == 0.0 {
        format!(" Full refund of {refund:.2} {currency}.")
    } else if refund > 0.0 {
        format!(" Refund of {refund:.2} {currency}; cancellation penalty {penalty:.2} {currency}.")
    } else if penalty > 0.0 {
        format!(" No refund: the cancellation penalty is {penalty:.2} {currency}.")
    } else {
        String::new()
    };
    format!("{subject} cancelled.{rest}")
}

fn add_reason(message: &mut String, reason: &str) {
    if !reason.is_empty() {
        message.push_str(" Reason: ");
        message.push_str(reason);
    }
}

/// Names rooms the way people count, from 1: "Room 2 is", "Rooms 1, 3 are".
pub(super) fn numbered(rooms: &[i64], one: &str, many: &str) -> String {
    let numbers: Vec<String> = rooms.iter().map(|room| (room + 1).to_string()).collect();
    match numbers.as_slice() {
        [number] => format!("Room {number} {one}"),
        numbers => format!("Rooms {} {many}", numbers.join(", ")),
    }
}
