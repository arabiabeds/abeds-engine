//! A change whose new stay is booked on the retail site, by the agency that is linked to the client.
//!
//! The new booking is the agency's own, and the client cannot read it. So the change belongs to nobody, like one an
//! operator makes, and no answer to the client names it: the client learns only that its booking was cancelled. While
//! the hotel has not confirmed the new stay, the change waits and is [settled](crate::BookingService::settle_changes)
//! like any other.
//!
//! The agency books and cancels itself. Here the change is only written down, which also keeps the client from changing
//! the same booking at that time.

use abeds_db::booking_changes::{self, Ending, NewChange, Status};
use abeds_db::bookings::Booking;
use abeds_foundation::error::ApiError;
use laravel::db;

use super::{awaiting, kept_of, leave_to_operations, sold_total};
use crate::failure::failed;
use crate::quote::random_hex;
use crate::{BookingService, Buyer};

/// Why a change is refused, for a page that has words of its own for it.
const IN_PROGRESS: &str = "change_in_progress";

/// The new booking, at what the agency pays for it.
#[derive(Clone, Copy, Debug)]
pub struct LinkedStay<'a> {
    /// Empty when nobody knows it.
    pub itinerary_id: &'a str,
    pub total: f64,
    pub currency: &'a str,
}

#[derive(Clone, Debug)]
pub enum LinkedEnding {
    /// The old booking is cancelled, for this refund.
    Completed(f64),
    /// The new stay is not confirmed yet.
    Waits,
    /// There are two bookings now, and this is why.
    OldKept(String),
}

impl BookingService {
    /// Returns the id of the change.
    pub async fn begin_linked_change(&self, buyer: &Buyer, old: &Booking) -> Result<String, ApiError> {
        let refused = |message| ApiError::conflict(message).with_detail("reason", &IN_PROGRESS);
        let itinerary_id = &old.itinerary_id;
        if let Some(message) = awaiting(buyer, itinerary_id).await? {
            return Err(refused(message));
        }
        let change_id = format!("ABD-CHG-{}", random_hex::<6>().to_uppercase());
        let session_id = match &buyer.recorder {
            Some(recorder) => Some(recorder.id().await.to_string()),
            None => None,
        };
        let change = NewChange {
            change_id: &change_id,
            client_id: None,
            old_itinerary_id: itinerary_id,
            old_total: sold_total(old),
            old_currency: &old.currency,
            new_total: None,
            new_currency: "",
            session_id: session_id.as_deref(),
        };
        let started = db::transaction(async |tx| booking_changes::start(tx, &change).await).await;
        if started.map_err(|error| failed("booking change could not be recorded", &error))? {
            return Ok(change_id);
        }
        Err(refused(format!(
            "itinerary {itinerary_id} already has a change in progress or done; it cannot be changed again"
        )))
    }

    /// There is no new stay, and the old booking is as it was.
    pub async fn fail_linked_change(&self, change_id: &str, why: &str) {
        let ending = Ending {
            status: Status::Failed,
            new_itinerary_id: None,
            refund: None,
            penalty: None,
            error: why,
        };
        self.end_change(change_id, &ending).await;
    }

    /// Writes down what came of a change whose new stay is booked. Our operations settle it when there are two bookings.
    pub async fn end_linked_change(&self, change_id: &str, old: &Booking, new: LinkedStay<'_>, ending: &LinkedEnding) {
        let LinkedStay {
            itinerary_id,
            total,
            currency,
        } = new;
        let priced = db::transaction(async |tx| booking_changes::set_new_price(tx, change_id, total, currency).await);
        if let Err(error) = priced.await {
            tracing::error!(%error, change_id, "a change does not say what the new stay costs");
        }
        let (status, refund, why) = match ending {
            LinkedEnding::Completed(refund) => (Status::Completed, Some(*refund), ""),
            LinkedEnding::Waits => (Status::AwaitingConfirmation, None, ""),
            LinkedEnding::OldKept(why) => (Status::OldCancelUnknown, None, &**why),
        };
        let ending = Ending {
            status,
            new_itinerary_id: Some(itinerary_id).filter(|id| !id.is_empty()),
            refund,
            penalty: refund.map(|refund| kept_of(old, refund)),
            error: why,
        };
        self.end_change(change_id, &ending).await;
        if status == Status::OldCancelUnknown {
            tracing::error!(
                change_id,
                old_itinerary_id = old.itinerary_id,
                new_itinerary_id = itinerary_id,
                why,
                "a guest has two bookings: the new stay is booked and the old one is not cancelled"
            );
            leave_to_operations(&old.booking_id, change_id, itinerary_id, why).await;
        }
    }
}
