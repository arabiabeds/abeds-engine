//! Rooms that our operators cancelled at the platform, without the agency.
//!
//! The platform keeps what was tried with every room. A room that is cancelled there and booked here has not been
//! refunded yet. It is before the agency cancels anything itself, by the terms of the moment the operator asked for it.
//! Then no room is refunded twice, and none is forgotten.
//!
//! Until an attempt is over nothing is done with its room. The platform refuses the agency's cancellation meanwhile.

use abeds_booking::SupplierRefund;
use abeds_db::retail_bookings::{RetailBooking, Room};
use abeds_db::retail_cancellations::CANCEL_REVIEW;
use abeds_db::room_cancellations::{LastAttempt, last_attempts};
use abeds_db::{Error, Result};

use super::money::RoomRefund;
use super::{Unwritten, failed, news_of, not_started, release, release_unwritten};
use crate::RetailService;
use crate::bookings::tenant_of;
use crate::letters::tell;
use crate::on_behalf::ON_BEHALF;
use crate::wording::itinerary_of;

/// When it is not known that one of our operators did.
const FOLLOWED: &str = "platform cancellation followed by retail";

/// How the rooms of a booking differ from what the platform knows.
#[derive(Debug, Default)]
pub(super) struct Alignment {
    /// Cancelled at the platform and not here, in ascending order.
    pub refunds: Vec<RoomRefund>,
    /// Under review here, and at the platform nothing came of it.
    pub released: Vec<i64>,
    /// A room that is booked here is being cancelled at the platform.
    pub is_waiting: bool,
    /// The platform has no outcome yet for this room under review.
    pub undecided: Option<i64>,
    /// For all `refunds` together, in the currency of our books. `None` as soon as one is unknown.
    pub supplier_refund: Option<f64>,
}

impl Alignment {
    /// The rooms that change, in ascending order.
    pub fn rooms(&self) -> Vec<i64> {
        let refunded = self.refunds.iter().map(|refund| refund.index);
        let mut rooms: Vec<i64> = refunded.chain(self.released.iter().copied()).collect();
        rooms.sort_unstable();
        rooms
    }
}

/// Whether somebody ever cancelled a single room at the platform, or is about to.
pub(super) fn went_by_room(attempts: &[LastAttempt]) -> bool {
    attempts.iter().any(|attempt| attempt.status != RELEASED)
}

pub(super) const CANCELLED: &str = "cancelled";
const RELEASED: &str = "released";

impl RetailService {
    /// The rooms of a booking that were cancelled at the platform and are not refunded. `None` when there is none.
    pub(super) async fn unfollowed(&self, booking: &RetailBooking) -> Result<Option<Alignment>> {
        if booking.rooms.len() < 2 {
            return Ok(None);
        }
        let compared = async { self.alignment(booking, &attempts(booking).await?, false).await };
        let alignment: Result<Alignment> = compared.await;
        let alignment = alignment.map_err(|error| not_started(booking.id, &error))?;
        Ok(Some(alignment).filter(|alignment| !alignment.refunds.is_empty()))
    }

    /// Refunds what [`unfollowed`](Self::unfollowed) finds. Returns the booking as it is then.
    pub(super) async fn align(&self, booking: RetailBooking) -> Result<RetailBooking> {
        if self.unfollowed(&booking).await?.is_none() {
            return Ok(booking);
        }
        let booking = self.claim(booking.id).await?;
        let aligned = self.refund_unfollowed(&booking).await;
        let Err(unwritten) = aligned else {
            return aligned.map_err(|unwritten| unwritten.error);
        };
        let is_kept = unwritten.is_card_refunded;
        let error = release_unwritten(&booking, unwritten).await;
        let refusal = not_started(booking.id, &error);
        Err(if is_kept {
            failed("the cancellation could not be recorded; ArabiaBeds will correct it")
        } else {
            refusal
        })
    }

    async fn refund_unfollowed(&self, booking: &RetailBooking) -> Result<RetailBooking, Unwritten> {
        let attempts = attempts(booking).await?;
        let mut alignment = self.alignment(booking, &attempts, false).await?;
        if alignment.refunds.is_empty() {
            release(booking).await;
            return Ok(booking.clone());
        }
        let actor = actor(&attempts, &alignment.refunds);
        let supplier = alignment.supplier_refund;
        let refunds = &mut alignment.refunds;
        let after = self
            .refund_rooms(booking.clone(), refunds, &[], supplier, actor)
            .await?;
        tell(booking.id, news_of(&after, refunds));
        let (id, rooms) = (booking.id, alignment.rooms());
        tracing::warn!(
            id,
            ?rooms,
            "rooms that were cancelled at the platform are refunded to the agency"
        );
        Ok(after)
    }

    /// Compares every room with the last attempt to cancel it. Rooms under review are left out unless `with_reviews`.
    ///
    /// Fails when a cancelled room has no refund at the platform: nothing is made up for it.
    pub(super) async fn alignment(
        &self,
        booking: &RetailBooking,
        attempts: &[LastAttempt],
        with_reviews: bool,
    ) -> Result<Alignment> {
        let mut alignment = Alignment::default();
        if attempts.is_empty() && !with_reviews {
            return Ok(alignment);
        }
        let terms = self.booked_terms(booking).await;
        let mut supplier_refund = Some(0.0);
        for room in &booking.rooms {
            let index = room.room_index;
            let is_reviewed = room.status == CANCEL_REVIEW;
            if !is_reviewed && !room.status.is_empty() || is_reviewed && !with_reviews {
                continue;
            }
            let attempt = attempts.iter().find(|attempt| attempt.room_index == index);
            match attempt {
                Some(attempt) if attempt.status == CANCELLED => {
                    let at = room.review_requested_at.filter(|_| is_reviewed);
                    let share = share(room, attempt)?;
                    let refund = terms.room(index, share, at.unwrap_or(attempt.asked_at));
                    alignment.refunds.push(refund);
                    let ours = attempt.supplier_refund.and_then(|amount| {
                        let currency = attempt.supplier_currency.clone();
                        self.for_our_books(booking, SupplierRefund { amount, currency })
                    });
                    supplier_refund = supplier_refund.zip(ours).map(|(sum, refund)| sum + refund);
                }
                Some(attempt) if attempt.status == RELEASED => {
                    if is_reviewed {
                        alignment.released.push(index);
                    }
                }
                None if !is_reviewed => {}
                _ if is_reviewed => alignment.undecided = alignment.undecided.or(Some(index)),
                _ => alignment.is_waiting = true,
            }
        }
        alignment.refunds.sort_unstable_by_key(|refund| refund.index);
        alignment.supplier_refund = supplier_refund.filter(|_| !alignment.refunds.is_empty());
        Ok(alignment)
    }
}

pub(super) async fn attempts(booking: &RetailBooking) -> Result<Vec<LastAttempt>> {
    last_attempts(&tenant_of(booking), itinerary_of(booking)).await
}

/// The part of the room's price that the platform gave back.
fn share(room: &Room, attempt: &LastAttempt) -> Result<f64> {
    let (Some(refund), Some(penalty)) = (attempt.refund, attempt.penalty) else {
        let message = format!("room {} is cancelled at the platform without a refund", room.room_index);
        return Err(Error::msg(message));
    };
    let paid = refund + penalty;
    Ok(if paid > 0.0 { refund / paid } else { 0.0 })
}

fn actor(attempts: &[LastAttempt], refunds: &[RoomRefund]) -> &'static str {
    let is_ours = |refund: &RoomRefund| {
        let attempt = attempts.iter().find(|attempt| attempt.room_index == refund.index);
        attempt.is_some_and(|attempt| attempt.is_ours)
    };
    if refunds.iter().all(is_ours) {
        ON_BEHALF
    } else {
        FOLLOWED
    }
}
