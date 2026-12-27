//! Cancellations of single rooms that nobody knows the end of.
//!
//! The supplier was told to cancel a room, and its answer never came or said nothing. Until somebody finds out, the room
//! is neither booked nor free, and its line is held so that it is not cancelled twice. An operator asks the supplier and
//! writes down what it said:
//!
//! ```text
//! cancelled       the client gets back what our terms gave when it asked
//! not_cancelled   the room is booked as before, and can be cancelled again
//! ```

use abeds_db::bookings::{self, Booking};
use abeds_db::cancellations::SupplierFigures;
use abeds_db::room_settlements::{self, ABANDONED_AFTER, Attempt, Filter, Verdict};
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use laravel::db;
use serde::Deserialize;

use super::{Listed, MAX_NOTE};
use crate::BookingService;
use crate::booked::not_found;
use crate::events::RoomsGone;
use crate::failure::failed;
use crate::refund::{self, Unpriced, is_cancelled};
use crate::stay::invalid;

const CANCELLED: &str = "cancelled";
const NOT_CANCELLED: &str = "not_cancelled";

/// The first amount with too many digits for its column.
const TOO_MUCH: f64 = 1e8;

/// What an operator found out. The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RoomVerdict {
    /// `cancelled` or `not_cancelled`.
    pub outcome: String,
    /// How they found out.
    pub note: String,
    /// What the supplier gives back and keeps, when it said so. Without them what it said at the time stays.
    pub supplier_refund: Option<f64>,
    pub supplier_penalty: Option<f64>,
    pub supplier_currency: String,
}

/// A settled attempt, and what it has left of the booking.
#[derive(Clone, Debug)]
pub struct RoomSettled {
    pub attempt: Attempt,
    pub is_booking_cancelled: bool,
    /// Another room of the same request is still open.
    pub is_line_held: bool,
    pub active_rooms: i64,
}

impl BookingService {
    /// Every attempt to cancel a room at a supplier of the organization, or at any supplier for `None`. `attention` stands
    /// for those that an operator has to settle, and an empty text for all.
    pub async fn room_attempts(
        &self,
        organization_id: Option<i64>,
        status: &str,
        offset: i64,
        limit: i64,
    ) -> Result<Listed<Attempt>, ApiError> {
        let needs_attention = status == "attention";
        if !["", "attention", "claimed", CANCELLED, "unknown", "released"].contains(&status) {
            let message = "status must be attention, claimed, cancelled, unknown or released";
            return Err(invalid("status", message));
        }
        let filter = Filter {
            status: if needs_attention { "" } else { status },
            needs_attention,
            organization_id,
        };
        let failed = |error| failed("room cancellations could not be listed", &error);
        Ok(Listed {
            total: room_settlements::count(&filter).await.map_err(failed)?,
            rows: room_settlements::page(&filter, offset, limit).await.map_err(failed)?,
        })
    }

    /// The attempts of one booking. A booking at a supplier of another organization does not exist for the operator.
    pub async fn room_attempts_of(
        &self,
        organization_id: Option<i64>,
        itinerary_id: &str,
    ) -> Result<Vec<Attempt>, ApiError> {
        let attempts = async {
            let Some(booking) = bookings::find(itinerary_id, None).await? else {
                return Ok(None);
            };
            attempts_of(&booking, organization_id).await
        };
        let attempts = attempts
            .await
            .map_err(|error| failed("room cancellations could not be listed", &error))?;
        attempts.ok_or_else(|| not_found(itinerary_id))
    }

    /// Writes down what became of a room. The client is told when the room is gone.
    pub async fn settle_room(
        &self,
        organization_id: Option<i64>,
        itinerary_id: &str,
        id: i64,
        verdict: &RoomVerdict,
        operator: &str,
    ) -> Result<RoomSettled, ApiError> {
        let currency = verdict.supplier_currency.trim().to_ascii_uppercase();
        let stated = verdict.checked(&currency)?;
        let note = verdict.note.trim();
        let now = (self.clock)();
        let not_found = || {
            let message = format!("room cancellation {id} of itinerary {itinerary_id} was not found");
            ApiError::not_found(message)
        };
        let settled = db::transaction(async |tx| {
            // The lock lets nobody else settle a room of the booking between here and the end.
            let Some(booking) = bookings::lock(tx, itinerary_id, None).await? else {
                return Ok(Err(not_found()));
            };
            let attempts = attempts_of(&booking, organization_id).await?.unwrap_or_default();
            let Some(attempt) = attempts.iter().find(|attempt| attempt.id == id) else {
                return Ok(Err(not_found()));
            };
            if !attempt.settleable {
                return Ok(Err(refusal(attempt, now)));
            }
            // Whoever has a line in a booking sees all of its attempts, and settles only their own.
            if let Some(organization_id) = organization_id
                && !room_settlements::is_line_of_organization(attempt.line_id, organization_id).await?
            {
                return Ok(Err(not_found()));
            }
            let (outcome, gone) = if verdict.outcome == CANCELLED {
                let [sale, refund, penalty] = self
                    .shares(&booking, &attempts, attempt)
                    .map_err(laravel::Error::from)?;
                let gone = RoomsGone {
                    room_indexes: vec![attempt.room_index],
                    refund_amount: refund,
                    penalty_amount: penalty,
                    currency: booking.currency.clone(),
                };
                let supplier = stated.unwrap_or(SupplierFigures {
                    refund: attempt.supplier_refund,
                    penalty: attempt.supplier_penalty,
                    currency: &attempt.supplier_currency,
                });
                let outcome = Verdict::Cancelled {
                    sale,
                    refund,
                    penalty,
                    supplier,
                };
                (outcome, Some(gone))
            } else {
                (Verdict::NotCancelled, None)
            };
            let settled = room_settlements::settle(tx, &booking, attempt, outcome, operator, note, now).await?;
            self.tell_cancelled(tx, &booking, gone.as_ref()).await?;
            let attempts = room_settlements::of_booking(&booking.booking_id).await?;
            let attempt = attempts.into_iter().find(|attempt| attempt.id == id);
            Ok(Ok(RoomSettled {
                attempt: attempt.ok_or_else(|| laravel::Error::msg("a settled room is gone"))?,
                is_booking_cancelled: settled.is_booking_cancelled,
                is_line_held: settled.is_line_held,
                active_rooms: settled.active_rooms,
            }))
        });
        settled
            .await
            .map_err(|error| failed("the room cancellation could not be settled", &error))?
    }

    /// The room's part of the total, what the client gets back of it and what it is charged.
    ///
    /// They were written down when the answer of the supplier was unknown. A request that died before that left nothing,
    /// so they are worked out as it would have done: for all of its rooms, at the moment it came.
    fn shares(&self, booking: &Booking, attempts: &[Attempt], attempt: &Attempt) -> Result<[f64; 3], Unpriced> {
        if let (Some(sale), Some(refund), Some(penalty)) =
            (attempt.sale_amount, attempt.partner_refund, attempt.partner_penalty)
        {
            return Ok([sale, refund, penalty]);
        }
        let (asked, others): (Vec<&Attempt>, Vec<_>) =
            attempts.iter().partition(|other| other.claim_id == attempt.claim_id);
        let mut rooms: Vec<i64> = asked.iter().map(|other| other.room_index).collect();
        rooms.sort_unstable();
        let gone = || others.iter().filter(|other| other.status == CANCELLED);
        let is_last = booking.rooms.iter().all(|room| {
            let index = room.room_index;
            rooms.contains(&index) || is_cancelled(room) || gone().any(|other| other.room_index == index)
        });
        let sold = gone().fold(0.0, |sum, other| sum + other.sale_amount.unwrap_or_default());
        let convert = |amount, from: &str, to: &str| self.convert(amount, from, to);
        let refunds = refund::of_rooms(booking, &rooms, is_last.then_some(sold), attempt.created_at, &convert)?;
        let room = refunds.into_iter().find(|room| room.room_index == attempt.room_index);
        let room = room.ok_or(Unpriced::NoSuchRoom(attempt.room_index))?;
        Ok([room.sale, room.refund, room.penalty])
    }
}

impl RoomVerdict {
    /// What the supplier said about the money, or `None` when that is not known. `currency` is the stated one, tidied.
    fn checked<'a>(&self, currency: &'a str) -> Result<Option<SupplierFigures<'a>>, ApiError> {
        let Self {
            supplier_refund: refund,
            supplier_penalty: penalty,
            ..
        } = *self;
        if ![CANCELLED, NOT_CANCELLED].contains(&&*self.outcome) {
            let message = "outcome must be cancelled (the supplier did cancel the room) or not_cancelled";
            return Err(invalid("outcome", message));
        }
        let note = self.note.trim();
        if note.is_empty() {
            return Err(invalid("note", "note is required: say how the outcome was established"));
        }
        if note.chars().count() > MAX_NOTE {
            return Err(invalid("note", format!("note is at most {MAX_NOTE} characters")));
        }
        let amounts = [("supplier_refund", refund), ("supplier_penalty", penalty)];
        let sent = amounts
            .iter()
            .find(|(_, amount)| amount.is_some())
            .map(|(field, _)| *field);
        let sent = sent.or((!currency.is_empty()).then_some("supplier_currency"));
        let Some(sent) = sent else {
            return Ok(None);
        };
        if self.outcome == NOT_CANCELLED {
            let message = "supplier figures are only accepted when the outcome is cancelled";
            return Err(invalid(sent, message));
        }
        // A currency alone would erase the amounts that the supplier stated at the time.
        if refund.is_none() && penalty.is_none() {
            let message = "supplier_currency is only accepted with supplier_refund or supplier_penalty";
            return Err(invalid(sent, message));
        }
        for (field, amount) in amounts {
            if amount.is_some_and(|amount| !(0.0..TOO_MUCH).contains(&amount)) {
                let message = format!("{field} must be a finite number, zero or more");
                return Err(invalid(field, message));
            }
        }
        if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            let message = "supplier_currency is required with a supplier figure and must be a 3-letter currency code";
            return Err(invalid("supplier_currency", message));
        }
        Ok(Some(SupplierFigures {
            refund,
            penalty,
            currency,
        }))
    }
}

/// `None` when the organization has no supplier in the booking.
async fn attempts_of(booking: &Booking, organization_id: Option<i64>) -> laravel::Result<Option<Vec<Attempt>>> {
    let booking_id = &booking.booking_id;
    if let Some(organization_id) = organization_id
        && !room_settlements::is_of_organization(booking_id, organization_id).await?
    {
        return Ok(None);
    }
    room_settlements::of_booking(booking_id).await.map(Some)
}

/// Why an attempt cannot be settled: somebody has done it, or the request that claimed the room is still at work.
fn refusal(attempt: &Attempt, now: Timestamp) -> ApiError {
    let room = attempt.room_index + 1;
    if attempt.status == "claimed" {
        let idle = now.duration_since(attempt.updated_at).as_secs();
        let message = format!(
            "a request to cancel room {room} is still in progress; wait for it to finish (it can be settled by hand once \
             it has been idle for {} minutes)",
            ABANDONED_AFTER / 60
        );
        return ApiError::conflict(message)
            .with_detail("reason", &"claim_in_flight")
            .with_detail("retry_after_sec", &(ABANDONED_AFTER - idle).max(1));
    }
    let message = format!("room {room} of this booking is already settled; nothing was changed");
    ApiError::conflict(message).with_detail("reason", &"already_settled")
}
