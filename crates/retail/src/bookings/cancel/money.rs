//! What a cancellation gives back to every level of the chain.
//!
//! The platform says which part of the price comes back by our own terms. The agency's part can be smaller, because its
//! free time ends one buffer earlier (see [`terms`](crate::terms)). Every level gets the same part of what it was
//! charged, so nobody in the chain earns or loses on a cancellation.
//!
//! A room has a fixed part of every amount, whatever was cancelled before it. So the refunds of rooms that were all free
//! add up to the charge, in whatever order and in however many steps they go.

use abeds_booking::{BookingService, Sold, share_at};
use abeds_db::bookings::Booking;
use abeds_db::retail_bookings::{CANCELLED, RetailBooking, Room};
use abeds_db::retail_cancellations::Refund;
use abeds_search::offer::Refundability;
use abeds_search::round2;
use jiff::{SignedDuration, Timestamp};

use crate::bookings::rooms::share_of_room;
use crate::terms::buffer_of;

/// The part of what the agency paid that comes back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    /// 0 to 1.
    pub share: f64,
    /// The agency gets less than we do, because its free time ended earlier.
    pub is_in_buffer: bool,
}

impl Part {
    const fn same(share: f64) -> Self {
        Self {
            share,
            is_in_buffer: false,
        }
    }

    pub fn is_free(self) -> bool {
        self.share >= 0.9999
    }
}

/// One room that is cancelled now. The amounts are those of the booking agency, in the currency of the booking.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RoomRefund {
    pub index: i64,
    pub part: Part,
    pub refund: f64,
    pub penalty: f64,
    /// What the cards paid for the room, 0 for a booking on credit.
    pub card_paid: f64,
    /// What they get back of it.
    pub card: f64,
}

impl RoomRefund {
    /// Only `reached` of what the cards should get back has reached them: 1 for all, 0 for nothing.
    pub fn scale_card(&mut self, reached: f64) {
        self.card = round2(self.card_paid * self.part.share * reached);
    }
}

/// The terms one booking was sold with, for the agency.
pub(super) struct BookedTerms<'a> {
    bookings: &'a BookingService,
    booking: &'a RetailBooking,
    buffer: SignedDuration,
    platform: Option<Booking>,
}

impl<'a> BookedTerms<'a> {
    /// `platform` is only looked at when there is a buffer. When it is `None` or kept no rooms, the two deadlines of the
    /// booking decide alone.
    pub fn new(bookings: &'a BookingService, booking: &'a RetailBooking, platform: Option<Booking>) -> Self {
        Self {
            bookings,
            booking,
            buffer: buffer(booking),
            platform,
        }
    }

    /// What comes back at `at` when the platform gives back `share`: for one room, or for the whole booking.
    pub fn part(&self, room: Option<i64>, share: f64, at: Timestamp) -> Part {
        let booking = self.booking;
        if booking.refundability == Refundability::NonRefundable.as_str() {
            return Part::same(0.0);
        }
        let share = share.clamp(0.0, 1.0);
        if self.buffer.is_zero() {
            return Part::same(share);
        }
        if let Some(later) = self.share_later(room, at) {
            return Part {
                share: share.min(later),
                is_in_buffer: later < share,
            };
        }
        let is_over = |deadline: Option<Timestamp>| deadline.map(|deadline| at >= deadline);
        match (is_over(booking.agency_deadline), is_over(booking.supplier_deadline)) {
            (Some(true), Some(false)) => Part {
                share: 0.0,
                is_in_buffer: true,
            },
            _ => Part::same(share),
        }
    }

    /// What the platform would give back one buffer after `at`.
    fn share_later(&self, room: Option<i64>, at: Timestamp) -> Option<f64> {
        let later = at.saturating_add(self.buffer).unwrap_or(Timestamp::MAX);
        let sold = Sold::from(self.platform.as_ref()?);
        share_at(sold, room, later, &|amount, from, to| {
            self.bookings.convert(amount, from, to)
        })
    }

    pub fn room(&self, index: i64, share: f64, at: Timestamp) -> RoomRefund {
        let RetailBooking { rooms, net_total, .. } = self.booking;
        let part = self.part(Some(index), share, at);
        let paid = share_of_room(*net_total, rooms, index);
        let refund = round2(paid * part.share);
        let card_paid = share_of_room(paid_by_card(self.booking), rooms, index);
        RoomRefund {
            index,
            part,
            refund,
            penalty: round2(paid - refund),
            card_paid,
            card: round2(card_paid * part.share),
        }
    }
}

pub(super) fn buffer(booking: &RetailBooking) -> SignedDuration {
    let stored = SignedDuration::from_hours(booking.buffer_hours.into());
    buffer_of(stored, booking.agency_deadline, booking.supplier_deadline)
}

/// What the customer paid by card, in the currency of the booking.
pub(super) fn paid_by_card(booking: &RetailBooking) -> f64 {
    if !booking.is_paid_by_card() {
        0.0
    } else if booking.card_amount > 0.0 {
        booking.card_amount
    } else {
        booking.sale_total
    }
}

/// The refund of every level when the whole booking is cancelled. `card_share` is what the cards got back of what they
/// paid.
pub(super) fn of_whole(booking: &RetailBooking, part: Part, card_share: f64) -> Vec<Refund> {
    refunds(
        booking,
        |charged| round2(charged * part.share),
        |paid| round2(paid * card_share),
    )
}

/// The refund of every level for these rooms. The cards got `reached` of what they should have, from 0 to 1.
pub(super) fn of_rooms(booking: &RetailBooking, cancelled: &[RoomRefund], reached: f64) -> Vec<Refund> {
    let of_all = |amount: f64, reached: f64| {
        let rooms = cancelled
            .iter()
            .map(|room| round2(share_of_room(amount, &booking.rooms, room.index) * room.part.share * reached));
        round2(rooms.fold(0.0, |sum, refund| sum + refund))
    };
    refunds(booking, |charged| of_all(charged, 1.0), |paid| of_all(paid, reached))
}

fn refunds(booking: &RetailBooking, refund: impl Fn(f64) -> f64, card: impl Fn(f64) -> f64) -> Vec<Refund> {
    let levels = booking.chain.iter().map(|charge| Refund {
        agency_id: charge.agency_id,
        amount: refund(charge.credit_amount),
        card: card(charge.card_credit),
        currency: charge.credit_currency.clone(),
    });
    levels.collect()
}

/// The booking once these rooms are cancelled, and `released` ones are booked again after their review. When no room is
/// left it is cancelled itself.
pub(super) fn without(
    mut booking: RetailBooking,
    cancelled: &[RoomRefund],
    released: &[i64],
    now: Timestamp,
) -> RetailBooking {
    for room in &mut booking.rooms {
        if let Some(refund) = cancelled.iter().find(|refund| refund.index == room.room_index) {
            CANCELLED.clone_into(&mut room.status);
            room.cancelled_at = Some(now);
            room.agency_refund = Some(refund.refund);
            room.agency_penalty = Some(refund.penalty);
            room.refund_ratio = Some(refund.part.share);
            room.review_requested_at = None;
        } else if released.contains(&room.room_index) {
            room.status.clear();
            room.review_requested_at = None;
        }
    }
    if booking.rooms.iter().all(Room::is_cancelled) {
        CANCELLED.clone_into(&mut booking.status);
    }
    booking
}
