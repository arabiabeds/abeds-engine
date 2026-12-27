//! A client gives a booking back, all of it or some of its rooms, or asks what that would cost.
//!
//! ```text
//! request -> whole   no room named, or every one       each line is cancelled at its supplier
//!         -> rooms   some of them, or the rest of a    one line that stays live for the other rooms
//!                    booking that lost rooms before
//! ```
//!
//! Before a supplier is told anything, what is to be cancelled is claimed. So two requests at a time never
//! cancel or refund the same thing twice. When nobody knows what a supplier did, the claim stays: the
//! client is told so, and one of our operators finds out.
//!
//! What the client gets back follows from the terms we sold ([`refund`](crate::refund)). The supplier's
//! figures are written down for our books and never shown.
//!
//! The refund of an answer is that of the rooms the request covers. A request that names no room covers
//! all of them, also those that were cancelled before.

mod answer;
mod plan;
pub mod refusal;
mod rooms;
mod test_mode;
mod whole;

use std::sync::Arc;
use std::time::{Duration, Instant};

use abeds_db::attempts::{self, Operation};
use abeds_db::bookings::Booking;
use abeds_db::cancellations::{Line, SupplierFigures};
use abeds_foundation::error::{ApiError, Code};
use abeds_search::normalize_currency;
use abeds_supplier::Reference;
use laravel::db;
use serde_json::json;

use crate::booked::check_made;
use crate::cancel::plan::{selection, takes_whole};
use crate::cancel::refusal::{may_be_cancelled, refused};
use crate::failure::Failure;
use crate::refund::share_of;
use crate::{BookingService, Buyer};

pub use self::plan::{listed_rooms, selected_rooms};

/// The bookings of our retail agencies belong to a client of this name.
const RETAIL_CLIENT: &str = "retail:agency:";

/// How far apart the client's share of a penalty and ours may be before it is worth a warning.
const MARGIN_TOLERANCE: f64 = 0.01;

/// What a cancellation led to.
#[derive(Clone, Debug, PartialEq)]
pub struct Cancelled {
    pub itinerary_id: String,
    /// Nothing was written.
    pub is_test: bool,
    /// The booking's status now. It stays what it was while a room is still booked.
    pub status: String,
    pub refund: f64,
    pub currency: String,
    pub message: String,
    pub took: Duration,
    /// `None` when no room was ever cancelled on its own.
    pub by_room: Option<CancelledRooms>,
    /// What the whole booking was sold for.
    pub total: f64,
    /// What the supplier gives us back. `None` when it did not say, and when this request cancelled nothing. It is
    /// never shown to a client.
    pub supplier_refund: Option<SupplierRefund>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SupplierRefund {
    pub amount: f64,
    pub currency: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CancelledRooms {
    pub penalty: f64,
    /// The rooms this request cancelled.
    pub newly: Vec<i64>,
    /// Every cancelled room the request covers.
    pub rooms: Vec<RoomLine>,
    pub active_rooms: i64,
    /// What the rooms that are still booked cost.
    pub active_total: f64,
}

/// What cancelling would cost now.
#[derive(Clone, Debug, PartialEq)]
pub struct CancelTerms {
    pub itinerary_id: String,
    pub currency: String,
    pub refund: f64,
    pub penalty: f64,
    /// Until when it is free. Empty when nobody stated it.
    pub deadline: String,
    pub message: String,
    pub took: Duration,
    /// Empty when the booking is meant as a whole.
    pub rooms: Vec<RoomLine>,
    /// What the whole booking was sold for.
    pub total: f64,
}

/// One room of an answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomLine {
    pub room_index: i64,
    pub refund: f64,
    pub penalty: f64,
    /// Until when cancelling it is free. Empty for a cancelled room.
    pub deadline: String,
    /// It was cancelled before this request.
    pub was_cancelled: bool,
    pub cancelled_at: String,
}

impl Cancelled {
    /// The part of the booking's price that came back, 0 to 1.
    #[must_use]
    pub fn share(&self) -> f64 {
        share_of(self.refund, self.total)
    }
}

impl CancelTerms {
    #[must_use]
    pub fn is_free(&self) -> bool {
        is_free(self.refund, self.penalty)
    }

    /// The part of the booking's price that would come back, 0 to 1.
    #[must_use]
    pub fn share(&self) -> f64 {
        share_of(self.refund, self.total)
    }
}

impl RoomLine {
    #[must_use]
    pub fn is_free(&self) -> bool {
        is_free(self.refund, self.penalty)
    }

    /// The part of the room's price that comes back, 0 to 1.
    #[must_use]
    pub fn share(&self) -> f64 {
        share_of(self.refund, self.refund + self.penalty)
    }
}

/// When nothing comes back either, "free" would be a promise that is not kept.
fn is_free(refund: f64, penalty: f64) -> bool {
    penalty == 0.0 && refund > 0.0
}

impl BookingService {
    /// Cancels the named rooms, or everything when none is named. Cancelling what is cancelled already is a
    /// success that repeats the figures of then.
    pub async fn cancel(
        self: &Arc<Self>,
        buyer: &Buyer,
        itinerary_id: &str,
        rooms: &[i64],
        reason: &str,
    ) -> Result<Cancelled, ApiError> {
        let started = Instant::now();
        log_rooms(buyer, rooms).await;
        if buyer.tests(itinerary_id) {
            return self.cancel_test(buyer, itinerary_id, rooms, reason, started);
        }
        let booking = self.find(buyer, itinerary_id).await?;
        check_made(&booking)?;
        let named = selection(rooms, &booking)?;
        if named.is_none() || takes_whole(&booking, named.as_deref()) {
            return self.cancel_whole(buyer, booking, reason, started).await;
        }
        check_retail(buyer, &booking)?;
        self.cancel_rooms(buyer, booking, named, reason, started).await
    }

    /// What [`cancel`](Self::cancel) would cost now. The supplier is asked too: whether the booking can
    /// still be cancelled there, and for a warning when its price leaves us with a loss.
    pub async fn cancel_terms(
        &self,
        buyer: &Buyer,
        itinerary_id: &str,
        rooms: &[i64],
    ) -> Result<CancelTerms, ApiError> {
        let started = Instant::now();
        log_rooms(buyer, rooms).await;
        if buyer.tests(itinerary_id) {
            return self.test_terms(buyer, itinerary_id, rooms, started);
        }
        let booking = self.find(buyer, itinerary_id).await?;
        check_made(&booking)?;
        let named = selection(rooms, &booking)?;
        if named.is_none() || takes_whole(&booking, named.as_deref()) {
            return self.terms_of_whole(buyer, &booking, started).await;
        }
        check_retail(buyer, &booking)?;
        self.terms_of_rooms(buyer, &booking, named.as_deref(), started).await
    }

    /// An amount in another currency, at our rates. An amount that is in it already needs none.
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        if normalize_currency(from) == normalize_currency(to) {
            return Some(amount);
        }
        self.search.setup().fx.convert(amount, from, to)
    }

    /// The sealed part of a reference. Some suppliers find a booking by its id alone, so one that cannot be
    /// read is left out and not a failure yet.
    pub(crate) fn open_state(&self, sealed: &[u8], booking_id: &str) -> Vec<u8> {
        self.sealer.open(sealed).unwrap_or_else(|error| {
            tracing::error!(%error, booking_id, "the sealed reference of a booking cannot be read");
            Vec::new()
        })
    }

    /// What the supplier knows a line by.
    pub(crate) fn reference(&self, line: &Line) -> Reference {
        let state = self.open_state(&line.sealed_state, &line.booking_id);
        Reference {
            id: Some(line.reference_id.clone()),
            state,
            ..Default::default()
        }
    }
}

/// Notes in the audit trail how a question or a cancellation ended. What the supplier did counts, so a note
/// that cannot be written is no failure.
async fn note(line: &Line, operation: Operation, status: &str, reference: &str) {
    let noted = db::transaction(async |tx| {
        attempts::record_cancel(tx, &line.booking_id, &line.supplier_code, operation, status, reference).await
    });
    if let Err(error) = noted.await {
        tracing::error!(%error, booking_id = line.booking_id, status, "a cancellation is missing in the audit trail");
    }
}

/// Warns when the client loses another share than we do: the difference is our loss or our gain. `sale` is
/// what `penalty` is a part of, the total of the booking or that of one room.
fn watch_margin(booking: &Booking, room: Option<i64>, sale: f64, penalty: f64, supplier: SupplierFigures<'_>) {
    let Some(kept) = supplier.penalty.filter(|_| sale > 0.0) else {
        return;
    };
    let ours = penalty / sale;
    let Booking {
        itinerary_id,
        supplier_code,
        currency,
        ..
    } = booking;
    match supplier.refund {
        None if kept > 0.0 => tracing::warn!(
            itinerary_id,
            room,
            supplier_code,
            penalty,
            currency,
            kept,
            supplier_currency = supplier.currency,
            "a supplier charges for a cancellation and does not say what it refunds; check the margin"
        ),
        Some(back) if back + kept > 0.0 && (ours - kept / (back + kept)).abs() > MARGIN_TOLERANCE => tracing::warn!(
            itinerary_id,
            room,
            supplier_code,
            penalty,
            currency,
            back,
            kept,
            supplier_currency = supplier.currency,
            "our terms and those of the supplier differ on a cancellation; the difference is margin"
        ),
        _ => {}
    }
}

/// Why a whole booking was not cancelled, as the client reads it.
fn not_cancelled(failure: Failure) -> ApiError {
    match failure {
        Failure::Ambiguous | Failure::Pending => may_be_cancelled(failure.into()),
        failure => failure.into(),
    }
}

fn is_retail(client_id: &str) -> bool {
    client_id.starts_with(RETAIL_CLIENT)
}

/// The rooms of an agency's booking are given back in the agency's own product, which refunds everybody
/// between the agency and us. An operator can do it here; somebody who may only look cannot.
fn check_retail(buyer: &Buyer, booking: &Booking) -> Result<(), ApiError> {
    let is_retail = booking.client_id.as_deref().is_some_and(is_retail);
    let may = match &buyer.portal_user {
        Some(user) => user.is_operator,
        None => true,
    };
    if !is_retail || may {
        return Ok(());
    }
    let message = "the rooms of a retail agency booking are cancelled by the agency in the retail product, which \
                   refunds every level of the agency chain";
    Err(refused(
        Code::NotSupported,
        message,
        "retail_booking_room_cancellation_not_supported",
    )
    .with_field("room_indexes"))
}

async fn log_rooms(buyer: &Buyer, rooms: &[i64]) {
    if let Some(recorder) = &buyer.recorder
        && !rooms.is_empty()
    {
        let fields = [("room_indexes".to_owned(), json!(rooms))];
        recorder.summarize(fields.into_iter().collect()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancellation_that_refunds_nothing_is_not_called_free() {
        assert!(is_free(100.0, 0.0));
        assert!(!is_free(100.0, 1.0));
        assert!(!is_free(0.0, 0.0));
    }
}
