//! The rooms of a quote: what each of them costs and on which terms.
//!
//! A supplier that prices every room on its own states all of it. One that prices the party as a whole
//! does not, and then a room takes what holds for the whole: its terms as they are, and of an amount
//! its share. A partner's refund is computed from these rooms alone. A room without a deadline and
//! without a window would read as free to cancel, so what the supplier charges for must reach every
//! room.

use abeds_db::booking_room::{BookingRoom, CancelPenalty};
use abeds_search::round2;
use abeds_supplier::{Board, Refundability};

use crate::amounts::{scaled, sum, to_millionth};
use crate::confirmed::Confirmed;
use crate::selection::{Item, Selection};
use crate::stay::nights;

/// Every requested room of the selection, in their order.
pub(crate) fn rooms(selection: &Selection, confirmed: &Confirmed) -> Vec<BookingRoom> {
    let count = selection.rooms();
    let states_rooms = confirmed.rooms.len() == count;
    let mut rooms: Vec<BookingRoom> = (0..count)
        .map(|at| {
            let item = selection.of_room(at);
            let room = if states_rooms {
                stated(&confirmed.rooms[at], item, selection, confirmed)
            } else {
                derived(item, selection, confirmed)
            };
            completed(room, at, item, selection, confirmed)
        })
        .collect();

    let has_shares = !selection.is_combined() && !(states_rooms && confirmed.rooms.iter().any(has_windows));
    if has_shares && count > 1 {
        balance(&mut rooms, &confirmed.cancel_penalties, confirmed.total);
    }
    rooms
}

fn has_windows(room: &BookingRoom) -> bool {
    !room.cancel_penalties.is_empty()
}

/// A room the supplier stated itself.
fn stated(room: &BookingRoom, item: &Item, selection: &Selection, confirmed: &Confirmed) -> BookingRoom {
    let mut room = room.clone();
    // A supplier with windows for the whole party has no finer word for a room than yes or no, and
    // "no" would hide that a part is refunded. A supplier with terms per room is taken at its word.
    let partly = Refundability::PartiallyRefundable;
    let has_common_terms = !confirmed.cancel_penalties.is_empty() && !selection.is_combined();
    if has_common_terms && !room.refundable && room.refundability != partly.as_str() {
        let searched = confirmed.refundability.or(item.found.offer.refundability);
        room.refundability = refundability(searched, None, false).as_str().to_owned();
    }
    room
}

/// A room of which the supplier says nothing: it has the terms of the whole. Its price is known only
/// when it is the only room.
fn derived(item: &Item, selection: &Selection, confirmed: &Confirmed) -> BookingRoom {
    // The answer for several offers has no single state that would fit each of them.
    let searched = match selection.is_combined() {
        true => item.found.offer.refundability,
        false => confirmed.refundability.or(item.found.offer.refundability),
    };
    let refundability = refundability(searched, confirmed.refundability, confirmed.refundable);
    let mut room = BookingRoom {
        refundable: confirmed.refundable,
        refundability: refundability.as_str().to_owned(),
        cancellation_policy: confirmed.cancellation_policy.clone(),
        ..Default::default()
    };
    if !selection.is_combined() {
        room.cancel_deadline.clone_from(&confirmed.cancel_deadline);
    }
    if selection.rooms() == 1 {
        room.nightly_amount = confirmed.nightly;
        room.total_amount = confirmed.total;
        room.tax_lines.clone_from(&confirmed.tax_lines);
        room.remarks.clone_from(&confirmed.remarks);
    }
    room
}

/// Fills in what the search knows and the supplier did not repeat.
fn completed(
    mut room: BookingRoom,
    at: usize,
    item: &Item,
    selection: &Selection,
    confirmed: &Confirmed,
) -> BookingRoom {
    let offer = &item.found.offer;
    let fill = |text: &mut String, with: &str| {
        if text.is_empty() {
            with.clone_into(text);
        }
    };
    room.room_index = at as i64;
    item.id.clone_into(&mut room.rate_id);
    fill(&mut room.room_id, offer.source_room_id);
    fill(&mut room.rate_plan_id, offer.rate_id);
    // No supplier repeats the board when it confirms a price.
    fill(&mut room.board_type, offer.board.map_or("", Board::as_str));
    if !selection.is_combined() {
        fill(&mut room.bed_type, &confirmed.bed);
        if !has_windows(&room) {
            room.cancel_penalties = share(confirmed, room.total_amount, selection.rooms());
        }
    }
    fill(&mut room.bed_type, item.bed());

    match item.party().get(at) {
        Some(party) => {
            if room.adults == 0 {
                room.adults = party.adults.into();
            }
            if room.children_ages.is_empty() {
                room.children_ages = party.children_ages.iter().copied().map(i64::from).collect();
            }
        }
        None if room.adults == 0 => room.adults = item.adults().into(),
        None => {}
    }
    room
}

/// How far a room is refunded when the supplier has no word for the room itself: as the confirmation
/// says, else as its yes or no says. A rate that the search found partly refundable stays that:
/// Expedia then says no, which is not the same as never.
pub(crate) fn refundability(
    searched: Option<Refundability>,
    confirmed: Option<Refundability>,
    refundable: bool,
) -> Refundability {
    confirmed.unwrap_or(match searched {
        Some(partly @ Refundability::PartiallyRefundable) if !refundable => partly,
        _ => Refundability::of(refundable),
    })
}

/// The windows of the whole party as one room has them.
///
/// An amount is the party's, but a refund compares it with the room's own price, so each room takes the
/// part that its price is of the total. Percentages and nights are shares already. A room whose price is
/// unknown keeps the whole amount: it then loses everything inside the window, which is too much for
/// the client to be charged but never too much to be refunded.
fn share(confirmed: &Confirmed, room_total: f64, rooms: usize) -> Vec<CancelPenalty> {
    let mut windows = confirmed.cancel_penalties.clone();
    if rooms > 1 && room_total > 0.0 && confirmed.total > 0.0 {
        let part = room_total / confirmed.total;
        for window in windows.iter_mut().filter(|window| window.amount > 0.0) {
            window.amount = round2(window.amount * part);
        }
    }
    windows
}

/// Gives the last room the cents that rounding left over, so that the rooms add up to the party's
/// amount in every window.
fn balance(rooms: &mut [BookingRoom], windows: &[CancelPenalty], total: f64) {
    let is_shared = |room: &BookingRoom| room.total_amount > 0.0 && room.cancel_penalties.len() == windows.len();
    if total <= 0.0 || !rooms.iter().all(is_shared) {
        return;
    }
    let (last, others) = rooms.split_last_mut().expect("there are several rooms");
    for (at, window) in windows.iter().enumerate().filter(|(_, window)| window.amount > 0.0) {
        let others = others
            .iter()
            .fold(0.0, |sum, room| sum + room.cancel_penalties[at].amount);
        last.cancel_penalties[at].amount = round2(window.amount - others).max(0.0);
    }
}

/// The held rooms at the moment they are booked.
///
/// The client pays what it was quoted, so the prices stay those of the hold. The terms are the
/// supplier's last word, as far as it has one for each room; what it does not repeat stays as well.
pub(crate) fn at_booking(held: &[BookingRoom], confirmed: &Confirmed) -> Vec<BookingRoom> {
    if confirmed.rooms.len() != held.len() {
        return held.to_vec();
    }
    // Windows for the whole party are the sign of a supplier that says less about a single room than it
    // did about the offer: no windows, and "no" where the offer was partly refundable.
    let has_common_terms = !confirmed.cancel_penalties.is_empty();
    let rooms = held.iter().zip(&confirmed.rooms);
    rooms
        .map(|(held, now)| {
            let mut room = BookingRoom {
                room_index: held.room_index,
                rate_id: held.rate_id.clone(),
                nightly_amount: held.nightly_amount,
                total_amount: held.total_amount,
                ..now.clone()
            };
            for (text, held) in [
                (&mut room.room_id, &held.room_id),
                (&mut room.room_name, &held.room_name),
                (&mut room.rate_plan_id, &held.rate_plan_id),
                (&mut room.board_type, &held.board_type),
                (&mut room.bed_type, &held.bed_type),
            ] {
                if text.is_empty() {
                    text.clone_from(held);
                }
            }
            if room.adults == 0 {
                room.adults = held.adults;
                room.children_ages.clone_from(&held.children_ages);
            }
            if has_common_terms && !has_windows(&room) {
                room.cancel_penalties.clone_from(&held.cancel_penalties);
                if room.cancel_deadline.is_empty() {
                    room.cancel_deadline.clone_from(&held.cancel_deadline);
                }
            }
            let partly = Refundability::PartiallyRefundable.as_str();
            if has_common_terms && !room.refundable && held.refundability == partly {
                partly.clone_into(&mut room.refundability);
            }
            room
        })
        .collect()
}

/// The rooms at the prices of the search, for a hold that keeps its total.
///
/// The rooms of one offer are scaled together, and the last of them takes the rounding. A room without
/// a price gets that of its offer when the offer prices nothing else. Several rooms that only have a
/// common price stay without one.
pub(crate) fn at_searched_prices(selection: &Selection, mut rooms: Vec<BookingRoom>) -> Vec<BookingRoom> {
    for (place, item) in selection.offers.iter().enumerate() {
        let priced: Vec<usize> = selection.rooms_of(place).collect();
        let Some((&last, others)) = priced.split_last() else {
            continue;
        };
        let searched = item.found.offer.total_amount;
        let confirmed = sum(priced.iter().map(|&at| rooms[at].total_amount));
        if confirmed > 0.0 {
            for &at in &priced {
                rooms[at].nightly_amount = scaled(rooms[at].nightly_amount, searched, confirmed);
            }
            for &at in others {
                rooms[at].total_amount = scaled(rooms[at].total_amount, searched, confirmed);
            }
            let others = sum(others.iter().map(|&at| rooms[at].total_amount));
            rooms[last].total_amount = sum([searched, -others]);
        } else if others.is_empty() {
            rooms[last].total_amount = searched;
            let stay = &item.live.search;
            let nights = nights(stay.checkin, stay.checkout);
            if nights > 0 {
                rooms[last].nightly_amount = to_millionth(searched / f64::from(nights));
            }
        }
    }
    rooms
}

#[cfg(test)]
mod tests {
    use abeds_supplier::Confirmation;

    use super::*;

    fn room(index: i64, board: &str, total: f64) -> BookingRoom {
        BookingRoom {
            room_index: index,
            room_name: format!("Room {index}"),
            board_type: board.to_owned(),
            adults: 2,
            total_amount: total,
            ..BookingRoom::default()
        }
    }

    fn confirmed(rooms: Vec<BookingRoom>) -> Confirmed {
        Confirmed {
            nightly: 0.0,
            total: 0.0,
            refundable: false,
            refundability: None,
            cancellation_policy: String::new(),
            cancel_penalties: Vec::new(),
            cancel_deadline: String::new(),
            confirmation: Confirmation::Instant,
            tax_lines: Vec::new(),
            remarks: Vec::new(),
            bed: String::new(),
            rooms,
        }
    }

    /// The voucher prints the board of a room. A supplier that says nothing about it when it books must not take away
    /// what the guest was sold.
    #[test]
    fn a_booked_room_keeps_what_the_supplier_does_not_repeat() {
        let held = [room(0, "Breakfast", 100.0), room(1, "Half board", 80.0)];
        let mut now = [room(5, "", 1.0), room(6, "Full board", 1.0)];
        now[0].room_name.clear();
        now[0].adults = 0;

        let booked = at_booking(&held, &confirmed(now.to_vec()));

        assert_eq!(
            booked,
            [
                held[0].clone(),
                BookingRoom {
                    room_name: "Room 6".to_owned(),
                    ..room(1, "Full board", 80.0)
                }
            ]
        );
    }

    #[test]
    fn a_supplier_that_counts_the_rooms_differently_changes_none() {
        let held = [room(0, "Breakfast", 100.0), room(1, "Half board", 80.0)];
        assert_eq!(at_booking(&held, &confirmed(vec![room(0, "Full board", 1.0)])), held);
    }
}
