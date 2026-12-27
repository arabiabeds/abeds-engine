//! What a client gets back when it cancels: the terms we sold, applied at a moment.
//!
//! Only our own terms count here, the ones a booking keeps of its quote. What the supplier charges us for
//! the same cancellation can differ, and the difference is our margin.
//!
//! ```text
//! terms of a room -> forfeited       the share of its price that is lost now, 0 to 1
//!                 -> whole_booking   every room together
//!                 -> of_rooms        room by room, to the cent
//!                 -> schedule        every room together, at every moment from now on
//!                 -> share_at        one room or all of them, as a share, at any moment
//! ```
//!
//! Everything here is a calculation: the moment and the conversion of currencies come from the caller.

use abeds_db::booking_room::{BookingRoom, CancelPenalty};
use abeds_db::bookings::Booking;
use abeds_db::cancellations::SupplierFigures;
use abeds_foundation::json::parse_rfc3339;
use abeds_search::round2;
use jiff::Timestamp;
use jiff::civil::Date;

/// Status of a cancelled room, and of a cancelled booking.
pub(crate) const CANCELLED: &str = "CANCELLED";

/// The total without the cancelled rooms, once there is one. What a cancelled room was refunded and
/// charged adds up to its part of the total.
#[must_use]
pub fn active_total(booking: &Booking) -> Option<f64> {
    let cancelled = || booking.rooms.iter().filter(|room| is_cancelled(room));
    let part = |room: &BookingRoom| room.refund_amount.unwrap_or(0.0) + room.penalty_amount.unwrap_or(0.0);
    cancelled().next()?;
    let gone = cancelled().fold(0.0, |sum, room| sum + part(room));
    Some(round2(booking.total - gone).max(0.0))
}

/// Turns an amount into another currency. `None` when it cannot.
pub type Convert<'a> = &'a dyn Fn(f64, &str, &str) -> Option<f64>;

/// The rooms and their terms, as they were or would be sold.
#[derive(Clone, Copy, Debug)]
pub struct Sold<'a> {
    pub rooms: &'a [BookingRoom],
    /// The price of all rooms, in `currency`.
    pub total: f64,
    pub currency: &'a str,
    pub checkin: Date,
    pub checkout: Date,
    /// Decides only when there are no rooms.
    pub refundable: bool,
}

impl<'a> From<&'a Booking> for Sold<'a> {
    fn from(booking: &'a Booking) -> Self {
        Self {
            rooms: &booking.rooms,
            total: booking.total,
            currency: &booking.currency,
            checkin: booking.checkin,
            checkout: booking.checkout,
            refundable: booking.refundable,
        }
    }
}

/// From `from` until the next step a cancellation gives back `share` of the total, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub from: Timestamp,
    pub share: f64,
}

/// How much comes back from `now` on, as long as nothing else happens to the booking. The first step
/// starts now, and each one gives back something else than the one before it.
///
/// Empty when a room is cancelled already or when there is none: what such a booking gives back does not
/// follow from its terms alone.
#[must_use]
pub fn schedule(sold: Sold<'_>, now: Timestamp, convert: Convert<'_>) -> Vec<Step> {
    if sold.rooms.is_empty() || sold.rooms.iter().any(is_cancelled) {
        return Vec::new();
    }
    let stated = sold.rooms.iter().flat_map(|room| {
        let windows = room
            .cancel_penalties
            .iter()
            .flat_map(|window| [&window.start, &window.end]);
        windows.chain([&room.cancel_deadline])
    });
    let mut moments: Vec<Timestamp> = stated
        .filter_map(|text| parse_rfc3339(text))
        .filter(|at| *at > now)
        .collect();
    moments.push(now);
    moments.sort_unstable();
    moments.dedup();

    let mut steps: Vec<Step> = Vec::new();
    for from in moments {
        let share = share_of(by_terms(sold, from, convert).refund, sold.total);
        if steps.last().is_none_or(|last| last.share != share) {
            steps.push(Step { from, share });
        }
    }
    steps
}

/// The part of the price that a cancellation at `at` gives back by the terms the rooms were sold with, 0 to 1: of all
/// rooms, or of one. What was cancelled since does not count, so the same booking always answers the same.
///
/// `None` when the booking kept no rooms. A room that has no price of its own loses nothing.
#[must_use]
pub fn share_at(sold: Sold<'_>, room: Option<i64>, at: Timestamp, convert: Convert<'_>) -> Option<f64> {
    if sold.rooms.is_empty() {
        return None;
    }
    if let Some(index) = room {
        let refund = of_rooms(sold, &[index], None, at, convert).ok();
        let refund = refund.and_then(|rooms| rooms.into_iter().next());
        let refund = refund.filter(|room| room.sale > 0.0);
        return Some(refund.map_or(1.0, |room| share_of(room.refund, room.sale)));
    }
    let mut rooms = sold.rooms.to_vec();
    for room in &mut rooms {
        room.status.clear();
    }
    let refund = by_terms(Sold { rooms: &rooms, ..sold }, at, convert);
    Some(share_of(refund.refund, sold.total))
}

/// A refund as a part of what it is the refund of, 0 to 1.
///
/// A refund of nothing can come in as -0.0, when the penalty was a hair above the total. That is no share of its own: a
/// page would show it as "-0", where `clamp` lets it through.
pub(crate) fn share_of(refund: f64, total: f64) -> f64 {
    let share = refund / total;
    if total > 0.0 && share > 0.0 {
        share.min(1.0)
    } else {
        0.0
    }
}

/// What cancelling a whole booking costs the client, in the currency of the booking.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Refund {
    pub penalty: f64,
    pub refund: f64,
    /// The penalty as a share of the total, 0 to 1.
    pub fraction: f64,
    /// The first of the moments until which a room is free. Empty when none was stored.
    pub deadline: String,
    /// Whether it follows from terms. A booking without rooms kept only whether it is refundable, and then
    /// the outcome says no more than that.
    pub is_known: bool,
}

/// What cancelling one room costs the client. `refund` and `penalty` add up to `sale` to the cent.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RoomRefund {
    pub room_index: i64,
    /// The room's part of the total.
    pub sale: f64,
    pub refund: f64,
    pub penalty: f64,
    /// Until when the room is free, as it was stored. Empty when nothing was.
    pub deadline: String,
}

/// The rooms cannot be priced. It is never answered with a made-up number.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum Unpriced {
    #[error("the booking stored no per-room terms")]
    NoRooms,
    #[error("the booking has no room {0}")]
    NoSuchRoom(i64),
    #[error("the remaining share {0:.2} is negative: the rooms' shares exceed the booking total")]
    SharesExceedTotal(f64),
}

/// The refund when everything that is left of the booking is cancelled now.
///
/// A refundable booking that kept no terms says nothing about how much comes back. Then the client loses
/// the same share as we do at the supplier, if the supplier stated both of its figures.
pub(crate) fn whole_booking<'a>(
    booking: impl Into<Sold<'a>>,
    supplier: SupplierFigures<'_>,
    now: Timestamp,
    convert: Convert<'_>,
) -> Refund {
    let booking = booking.into();
    let refund = by_terms(booking, now, convert);
    match (supplier.refund, supplier.penalty) {
        (Some(back), Some(kept)) if !refund.is_known && booking.refundable && back + kept > 0.0 => Refund {
            deadline: refund.deadline,
            ..priced(booking.total, kept / (back + kept))
        },
        _ => refund,
    }
}

/// With a price on every room the penalties of the rooms are added up. When the supplier priced them only
/// together, the strictest room decides for all. A booking with cancelled rooms keeps what those were
/// charged, whatever their terms say today.
fn by_terms(booking: Sold<'_>, now: Timestamp, convert: Convert<'_>) -> Refund {
    if booking.rooms.is_empty() {
        let fraction = if booking.refundable { 0.0 } else { 1.0 };
        return priced(booking.total, fraction);
    }
    if booking.rooms.iter().any(is_cancelled) {
        return rest_of_booking(booking, now, convert);
    }
    let prices = Prices::of(booking.rooms);
    let mut strictest = 0.0_f64;
    let mut penalty = 0.0;
    for room in booking.rooms {
        let forfeited = forfeited(room, booking, now, convert);
        strictest = strictest.max(forfeited);
        penalty += forfeited * room.total_amount;
    }
    let fraction = match prices {
        Prices::PerRoom { sum } => penalty / sum,
        Prices::Together => strictest,
    };
    Refund {
        deadline: first_deadline(booking.rooms.iter()),
        is_known: true,
        ..priced(booking.total, fraction)
    }
}

/// What the cancelled rooms were charged, and our terms for the live ones. When those cannot be priced, the
/// stored part stands alone and the outcome is not known.
fn rest_of_booking(booking: Sold<'_>, now: Timestamp, convert: Convert<'_>) -> Refund {
    let (gone, live): (Vec<_>, Vec<_>) = booking.rooms.iter().partition(|room| is_cancelled(room));
    let (mut refund, mut penalty, mut sale) = (0.0, 0.0, 0.0);
    for room in gone {
        let (back, kept) = (room.refund_amount.unwrap_or(0.0), room.penalty_amount.unwrap_or(0.0));
        refund += back;
        penalty += kept;
        sale += sale_of(room);
    }
    let indexes: Vec<i64> = live.iter().map(|room| room.room_index).collect();
    let rest = of_rooms(booking, &indexes, Some(sale), now, convert);
    let is_known = rest.is_ok();
    for room in rest.unwrap_or_default() {
        refund += room.refund;
        penalty += room.penalty;
    }
    let penalty = round2(penalty);
    let fraction = if booking.total > 0.0 {
        (penalty / booking.total).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Refund {
        penalty,
        refund: round2(refund),
        fraction,
        deadline: first_deadline(live.into_iter()),
        is_known,
    }
}

/// The refund of each named room, in the same order.
///
/// A room's part of the total follows its own price. Cancelled rooms stay in that sum, so a part never
/// moves. Rooms that were priced only together share the total equally, and each forfeits what the
/// strictest room does, as in [`whole_booking`].
///
/// `gone` is given when nothing stays live after these rooms, with what the rooms cancelled before were
/// sold for. The room with the highest index then takes what remains instead of its own part. Without
/// that, a booking cancelled room by room would miss its total by a cent.
pub(crate) fn of_rooms<'a>(
    booking: impl Into<Sold<'a>>,
    rooms: &[i64],
    gone: Option<f64>,
    now: Timestamp,
    convert: Convert<'_>,
) -> Result<Vec<RoomRefund>, Unpriced> {
    let booking = booking.into();
    if booking.rooms.is_empty() {
        return Err(Unpriced::NoRooms);
    }
    let prices = Prices::of(booking.rooms);
    let part = |room: &BookingRoom| match prices {
        Prices::PerRoom { sum } => round2(booking.total * room.total_amount / sum),
        Prices::Together => round2(booking.total / booking.rooms.len() as f64),
    };
    let forfeited = |room: &BookingRoom| forfeited(room, booking, now, convert);
    let strictest = || booking.rooms.iter().map(forfeited).fold(0.0, f64::max);

    let mut chosen = Vec::with_capacity(rooms.len());
    for &index in rooms {
        // The last of two rooms with the same index counts, as everywhere else.
        let room = booking.rooms.iter().rfind(|room| room.room_index == index);
        let room = room.ok_or(Unpriced::NoSuchRoom(index))?;
        chosen.push((room, part(room)));
    }
    if let Some(gone) = gone
        && let Some(last) = (0..chosen.len()).max_by_key(|&at| (chosen[at].0.room_index, std::cmp::Reverse(at)))
    {
        let others = (0..chosen.len()).filter(|&at| at != last);
        let others = others.fold(0.0, |sum, at| sum + chosen[at].1);
        // The rounded total, because the parts are in cents too.
        let rest = round2(round2(booking.total) - gone - others);
        if rest < 0.0 {
            return Err(Unpriced::SharesExceedTotal(rest));
        }
        chosen[last].1 = rest;
    }
    let refunds = chosen.into_iter().map(|(room, sale)| {
        let fraction = match prices {
            Prices::PerRoom { .. } => forfeited(room),
            Prices::Together => strictest(),
        };
        let penalty = round2(sale * fraction).min(sale).max(0.0);
        RoomRefund {
            room_index: room.room_index,
            sale,
            refund: round2(sale - penalty),
            penalty,
            deadline: room.cancel_deadline.clone(),
        }
    });
    Ok(refunds.collect())
}

/// How the supplier priced the rooms.
#[derive(Clone, Copy)]
enum Prices {
    PerRoom {
        sum: f64,
    },
    /// At least one room has no price of its own.
    Together,
}

impl Prices {
    fn of(rooms: &[BookingRoom]) -> Self {
        let sum = rooms.iter().fold(0.0, |sum, room| sum + room.total_amount);
        if sum > 0.0 && rooms.iter().all(|room| room.total_amount > 0.0) {
            Self::PerRoom { sum }
        } else {
            Self::Together
        }
    }
}

pub(crate) fn is_cancelled(room: &BookingRoom) -> bool {
    room.status == CANCELLED
}

/// What a cancelled room was sold for: every room is refunded and charged exactly its part of the total.
pub(crate) fn sale_of(room: &BookingRoom) -> f64 {
    round2(room.refund_amount.unwrap_or(0.0) + room.penalty_amount.unwrap_or(0.0))
}

fn priced(total: f64, fraction: f64) -> Refund {
    let fraction = fraction.clamp(0.0, 1.0);
    let penalty = round2(total * fraction);
    Refund {
        penalty,
        refund: round2(total - penalty),
        fraction,
        ..Default::default()
    }
}

/// Compared as text, because that is how they are stored: all of one booking come from one supplier and are
/// written the same way.
fn first_deadline<'a>(rooms: impl Iterator<Item = &'a BookingRoom>) -> String {
    let deadlines = rooms
        .map(|room| &room.cancel_deadline)
        .filter(|deadline| !deadline.is_empty());
    deadlines.min().cloned().unwrap_or_default()
}

/// The share of a room's price that is lost when it is cancelled now.
///
/// The windows of a partially refundable room decide even when `refundable` is false, because Expedia says
/// so of such a rate. Any other room that is not refundable loses everything. After that the windows count,
/// then the deadline: "free until X" was sold as "and not refundable afterwards". A room with neither is
/// free.
fn forfeited(room: &BookingRoom, booking: Sold<'_>, now: Timestamp, convert: Convert<'_>) -> f64 {
    let windows = &room.cancel_penalties;
    let is_partial = room.refundability == "partially_refundable" && !windows.is_empty();
    if !is_partial && (!room.refundable || room.refundability == "non_refundable") {
        return 1.0;
    }
    if windows.is_empty() {
        let is_late = parse_rfc3339(&room.cancel_deadline).is_some_and(|deadline| now >= deadline);
        return if is_late { 1.0 } else { 0.0 };
    }
    let open = windows.iter().filter(|window| is_open(window, now));
    let largest = open.map(|window| cost(window, room, booking, convert)).reduce(f64::max);
    match largest {
        Some(share) => share.clamp(0.0, 1.0),
        // Past every window the last word stands: nothing comes back.
        None if windows.iter().any(|window| has_begun(window, now)) => 1.0,
        None => 0.0,
    }
}

fn has_begun(window: &CancelPenalty, now: Timestamp) -> bool {
    parse_rfc3339(&window.start).is_some_and(|start| now >= start)
}

/// A window without an end, or with one that is not after its start, stays open: some suppliers say "from
/// then on" that way.
fn is_open(window: &CancelPenalty, now: Timestamp) -> bool {
    let Some(start) = parse_rfc3339(&window.start).filter(|start| now >= *start) else {
        return false;
    };
    let end = parse_rfc3339(&window.end).filter(|end| *end > start);
    end.is_none_or(|end| now < end)
}

/// What a window costs, as a share of the room's price. A term that cannot be worked out costs everything:
/// a refund that was promised by mistake would be ours to pay.
fn cost(window: &CancelPenalty, room: &BookingRoom, booking: Sold<'_>, convert: Convert<'_>) -> f64 {
    if window.percent > 0.0 {
        return window.percent / 100.0;
    }
    if window.nights > 0 {
        let nights = booking.checkout.duration_since(booking.checkin).as_hours() / 24;
        return if nights > 0 {
            window.nights as f64 / nights as f64
        } else {
            1.0
        };
    }
    if window.amount <= 0.0 {
        return 0.0;
    }
    if room.total_amount <= 0.0 {
        return 1.0;
    }
    let (from, to) = (&*window.currency, booking.currency);
    let is_ours = from.is_empty() || to.is_empty() || from.eq_ignore_ascii_case(to);
    let amount = if is_ours {
        Some(window.amount)
    } else {
        convert(window.amount, from, to)
    };
    amount.map_or(1.0, |amount| amount / room.total_amount)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};

    use flate2::read::GzDecoder;
    use jiff::civil::Date;
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct Case {
        now: Timestamp,
        total: f64,
        currency: String,
        refundable: bool,
        checkin: Date,
        checkout: Date,
        rooms: Option<Vec<BookingRoom>>,
        supplier: (Option<f64>, Option<f64>),
        whole: Whole,
        schedule: Option<Vec<(Timestamp, f64)>>,
        price: Option<Vec<i64>>,
        gone: Option<f64>,
        figures: Option<Vec<Room>>,
        error: String,
    }

    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Whole {
        penalty: f64,
        refund: f64,
        fraction: f64,
        deadline: String,
        known: bool,
    }

    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Room {
        room: i64,
        sale: f64,
        refund: f64,
        penalty: f64,
        deadline: String,
    }

    fn convert(amount: f64, from: &str, to: &str) -> Option<f64> {
        let rate = |currency| match currency {
            "USD" => Some(1.0),
            "EUR" => Some(0.92),
            "SAR" => Some(3.75),
            _ => None,
        };
        Some(amount / rate(from)? * rate(to)?)
    }

    /// Recorded from the Go service: see `parity/goldens/refund`.
    #[test]
    fn clients_get_back_what_the_go_service_gives_them() {
        let file = include_bytes!("../../../parity/goldens/refund/refunds.jsonl.gz");
        let lines = BufReader::new(GzDecoder::new(&file[..])).lines();
        for (at, line) in lines.enumerate() {
            let line = line.unwrap();
            let case: Case = serde_json::from_str(&line).unwrap();
            let booking = Booking {
                total: case.total,
                currency: case.currency,
                refundable: case.refundable,
                checkin: case.checkin,
                checkout: case.checkout,
                rooms: case.rooms.unwrap_or_default(),
                ..Default::default()
            };
            let supplier = SupplierFigures {
                refund: case.supplier.0,
                penalty: case.supplier.1,
                currency: "",
            };
            let whole = whole_booking(&booking, supplier, case.now, &convert);
            let whole = Whole {
                penalty: whole.penalty,
                refund: whole.refund,
                fraction: whole.fraction,
                deadline: whole.deadline,
                known: whole.is_known,
            };
            assert_eq!(case.whole, whole, "case {at}: {line}");

            let steps = schedule((&booking).into(), case.now, &convert);
            let steps: Vec<_> = steps.iter().map(|step| (step.from, step.share)).collect();
            assert_eq!(case.schedule.unwrap_or_default(), steps, "case {at}: {line}");

            let price = case.price.unwrap_or_default();
            let (rooms, error) = match of_rooms(&booking, &price, case.gone, case.now, &convert) {
                Ok(rooms) => (rooms, String::new()),
                Err(error) => (Vec::new(), error.to_string()),
            };
            let rooms: Vec<Room> = rooms
                .into_iter()
                .map(|room| Room {
                    room: room.room_index,
                    sale: room.sale,
                    refund: room.refund,
                    penalty: room.penalty,
                    deadline: room.deadline,
                })
                .collect();
            assert_eq!(case.figures.unwrap_or_default(), rooms, "case {at}: {line}");
            assert_eq!(case.error, error, "case {at}: {line}");
        }
    }
}
