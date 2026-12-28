//! Cancels a whole booking, which can have several lines at several suppliers.
//!
//! ```text
//! lines     claimed, all at once
//! supplier  told to cancel, one line after the other
//! line      ended, and the booking with the last one
//! refund    by our terms, written down once
//! ```
//!
//! A line that cannot be cancelled stops the rest. When others were cancelled before it, the booking is
//! neither one thing nor the other, and the client is told that nobody knows.

use std::sync::Arc;
use std::time::Instant;

use abeds_db::attempts::Operation;
use abeds_db::bookings::{self, Booking};
use abeds_db::cancellations::{self, Line, SupplierFigures};
use abeds_db::room_cancellations;
use abeds_foundation::error::ApiError;
use abeds_foundation::json;
use abeds_supplier::{self as supplier, CancelQuote, CancelResult, Supplier};
use laravel::db;
use uuid::Uuid;

use crate::cancel::plan::has_cancelled_room;
use crate::cancel::{CancelTerms, Cancelled, SupplierRefund, answer, not_cancelled, note, watch_margin};
use crate::failure::Failure;
use crate::refund::{CANCELLED, whole_booking};
use crate::{BookingService, Buyer, to_the_end};

/// Why the lines were not all cancelled.
pub(super) enum Stopped {
    /// Another request was faster: a room is gone already, or everything is. Nothing was sent.
    Overtaken,
    Failed(Failure),
}

impl From<Failure> for Stopped {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl BookingService {
    pub(super) async fn cancel_whole(
        self: &Arc<Self>,
        buyer: &Buyer,
        booking: Booking,
        reason: &str,
        started: Instant,
    ) -> Result<Cancelled, ApiError> {
        if booking.is_cancelled() {
            return Ok(self.cancelled_before(&booking, started).await);
        }
        if has_cancelled_room(&booking) {
            return self.cancel_rooms(buyer, booking, None, reason, started).await;
        }
        let (service, buyer, reason) = (Arc::clone(self), buyer.clone(), reason.to_owned());
        to_the_end(async move {
            match service.cancel_lines(&buyer, &booking.itinerary_id, &reason).await {
                Ok(returned) => Ok(service.refunded(&booking, &returned, &reason, started).await),
                Err(Stopped::Failed(failure)) => Err(not_cancelled(failure)),
                Err(Stopped::Overtaken) => {
                    let booking = service.find(&buyer, &booking.itinerary_id).await?;
                    if booking.is_cancelled() {
                        return Ok(service.cancelled_before(&booking, started).await);
                    }
                    if !has_cancelled_room(&booking) {
                        tracing::error!(
                            itinerary_id = booking.itinerary_id,
                            "a booking has nothing that could be cancelled"
                        );
                        return Err(ApiError::internal());
                    }
                    service.cancel_rooms(&buyer, booking, None, &reason, started).await
                }
            }
        })
        .await
    }

    async fn cancelled_before(&self, booking: &Booking, started: Instant) -> Cancelled {
        let refund = self.recorded_refund(booking).await;
        answer::whole_again(booking, refund, started)
    }

    /// The client's side of a booking its suppliers have cancelled.
    pub(super) async fn refunded(
        &self,
        booking: &Booking,
        returned: &CancelResult,
        reason: &str,
        started: Instant,
    ) -> Cancelled {
        let figures = figures(returned);
        let refund = whole_booking(booking, figures, (self.clock)(), &|amount, from, to| {
            self.convert(amount, from, to)
        });
        let (refund, penalty) = self.record_refund(booking, refund.refund, refund.penalty).await;
        watch_margin(booking, None, booking.total, penalty, figures);
        let supplier_refund = returned.refund_amount.map(|amount| SupplierRefund {
            amount,
            currency: returned.currency.clone(),
        });
        Cancelled {
            supplier_refund,
            ..answer::whole(booking, refund, penalty, reason, started)
        }
    }

    /// What the client got back when the booking was cancelled. A booking from before this was kept gets it
    /// worked out for the moment of its last change, which was its cancellation.
    async fn recorded_refund(&self, booking: &Booking) -> f64 {
        if let Some(refund) = booking.cancel_refund {
            return refund;
        }
        let refund = whole_booking(
            booking,
            SupplierFigures::default(),
            booking.updated_at,
            &|amount, from, to| self.convert(amount, from, to),
        );
        self.record_refund(booking, refund.refund, refund.penalty).await.0
    }

    /// Returns what is stored now. When it cannot be stored, the client still gets the figures: the
    /// supplier has cancelled, and a later request works them out again.
    async fn record_refund(&self, booking: &Booking, refund: f64, penalty: f64) -> (f64, f64) {
        let recorded =
            db::transaction(async |tx| cancellations::record_refund(tx, &booking.booking_id, refund, penalty).await);
        match recorded.await {
            Ok(stored) => stored.unwrap_or((refund, penalty)),
            Err(error) => {
                let itinerary_id = &booking.itinerary_id;
                tracing::error!(%error, itinerary_id, refund, penalty, "the refund of a cancelled booking is not stored");
                (refund, penalty)
            }
        }
    }

    /// Cancels every line at its supplier and returns what the suppliers gave back together.
    pub(super) async fn cancel_lines(
        &self,
        buyer: &Buyer,
        itinerary_id: &str,
        reason: &str,
    ) -> Result<CancelResult, Stopped> {
        let client_id = buyer.client_id.as_deref();
        let active = cancellations::active_lines(itinerary_id, client_id).await;
        let active = active.map_err(Failure::from)?;
        if active.is_empty() {
            return Err(Stopped::Overtaken);
        }
        if active.iter().all(|line| line.status == CANCELLED) {
            return Ok(CancelResult {
                cancelled: true,
                refund_amount: Some(0.0),
                penalty_amount: None,
                currency: String::new(),
            });
        }

        let claim_id = Uuid::new_v4().to_string();
        let claimed =
            db::transaction(async |tx| cancellations::claim(tx, itinerary_id, client_id, &claim_id).await).await;
        // Without a claim another request is cancelling these lines, and its supplier has not answered yet.
        let lines = claimed.map_err(|error| {
            tracing::error!(%error, itinerary_id, "a booking could not be claimed for its cancellation");
            Failure::Pending
        })?;
        if lines.is_empty() {
            return Err(Failure::Pending.into());
        }

        let setup = self.search.setup();
        let supplier_of = |line: &Line| {
            let connections = &setup.connections;
            connections.for_booking(line.organization_id, &line.supplier_code, line.account_id)
        };
        let suppliers: Vec<_> = lines.iter().map(supplier_of).collect();
        // Only now nobody can cancel a room any more. A supplier that cannot do that never did, and is
        // spared the question. One we cannot reach may have.
        let can_have_lost_rooms =
            |supplier: &Option<&Arc<dyn Supplier>>| supplier.is_none_or(|supplier| supplier.room_canceller().is_some());
        if suppliers.iter().any(can_have_lost_rooms) {
            let taken = room_cancellations::taken(&lines[0].booking_id).await;
            let has_lost = taken.map(|rooms| rooms.iter().any(|room| room.is_cancelled()));
            if !matches!(has_lost, Ok(false)) {
                release(&lines, &claim_id).await;
                has_lost.map_err(Failure::from)?;
                return Err(Stopped::Overtaken);
            }
        }

        let mut total: Option<CancelResult> = None;
        for (at, (line, supplier)) in lines.iter().zip(suppliers).enumerate() {
            let supplier = supplier.map(|supplier| &**supplier);
            let cancelled = self.cancel_line(itinerary_id, line, supplier, &claim_id, reason).await;
            let returned = match cancelled {
                Ok(returned) => returned,
                Err(failure) => {
                    release(&lines[at + 1..], &claim_id).await;
                    if at == 0 || failure == Failure::Ambiguous {
                        return Err(failure.into());
                    }
                    tracing::error!(itinerary_id, ?failure, done = at, "a booking is cancelled in part");
                    return Err(Failure::Ambiguous.into());
                }
            };
            total = Some(match total {
                None => returned,
                Some(total) => CancelResult {
                    refund_amount: both(total.refund_amount, returned.refund_amount),
                    penalty_amount: both(total.penalty_amount, returned.penalty_amount),
                    ..total
                },
            });
        }
        Ok(total.expect("at least one line was claimed"))
    }

    /// Cancels one claimed line. After a failure its claim is given back, except when the supplier may have
    /// cancelled.
    async fn cancel_line(
        &self,
        itinerary_id: &str,
        line: &Line,
        supplier: Option<&dyn Supplier>,
        claim_id: &str,
        reason: &str,
    ) -> Result<CancelResult, Failure> {
        let only = std::slice::from_ref(line);
        let Some(supplier) = supplier.filter(|_| !line.reference_id.is_empty()) else {
            tracing::error!(
                itinerary_id,
                line = line.id,
                "a line of a booking cannot be cancelled at its supplier"
            );
            release(only, claim_id).await;
            return Err(Failure::Unavailable);
        };
        let reference = self.reference(line);
        let (status, failure) = match supplier.cancel(&reference, reason).await {
            Ok(returned) if returned.cancelled => {
                let ended = self.end_line(itinerary_id, line, claim_id, figures(&returned)).await;
                note(line, Operation::Cancel, "success", &line.reference_id).await;
                return match ended {
                    Ok(()) => Ok(returned),
                    Err(error) => {
                        tracing::error!(%error, itinerary_id, line = line.id, "a supplier cancelled a line, but that is not stored");
                        Err(Failure::Ambiguous)
                    }
                };
            }
            Ok(_) => ("rejected", Failure::Rejected),
            Err(error) => ("failed", Failure::from(error)),
        };
        note(line, Operation::Cancel, status, &line.reference_id).await;
        if failure != Failure::Ambiguous {
            release(only, claim_id).await;
        }
        Err(failure)
    }

    /// Writes down that the supplier cancelled, together with the event about it.
    async fn end_line(
        &self,
        itinerary_id: &str,
        line: &Line,
        claim_id: &str,
        figures: SupplierFigures<'_>,
    ) -> laravel::Result<()> {
        db::transaction(async |tx| {
            let before = bookings::lock(tx, itinerary_id, None).await?;
            let before = before.ok_or_else(|| laravel::Error::msg("the booking is not there"))?;
            if !cancellations::cancel_line(tx, line.id, claim_id, figures).await? {
                return Err(laravel::Error::msg("the line is not claimed any more"));
            }
            cancellations::cancel_header(tx, &line.booking_id).await?;
            self.tell_cancelled(tx, &before, None).await
        })
        .await
    }

    pub(super) async fn terms_of_whole(
        &self,
        buyer: &Buyer,
        booking: &Booking,
        started: Instant,
    ) -> Result<CancelTerms, ApiError> {
        if has_cancelled_room(booking) && !booking.is_cancelled() {
            return self.terms_of_rooms(buyer, booking, None, started).await;
        }
        let quote = self.quote_lines(buyer, &booking.itinerary_id).await?;
        Ok(self.whole_terms(booking, Some(&quote), started))
    }

    /// Our terms for the whole booking, next to what the supplier would do. Test mode has no supplier.
    pub(super) fn whole_terms(&self, booking: &Booking, quote: Option<&CancelQuote>, started: Instant) -> CancelTerms {
        let figures = quote.map(quoted).unwrap_or_default();
        let refund = whole_booking(booking, figures, (self.clock)(), &|amount, from, to| {
            self.convert(amount, from, to)
        });
        watch_margin(booking, None, booking.total, refund.penalty, figures);
        let deadline = quote.and_then(|quote| quote.deadline).map(json::rfc3339);
        answer::terms_of_whole(booking, refund, &deadline.unwrap_or_default(), started)
    }

    /// Asks the supplier of every line what cancelling costs now, and adds it up.
    pub(super) async fn quote_lines(&self, buyer: &Buyer, itinerary_id: &str) -> Result<CancelQuote, Failure> {
        let lines = cancellations::active_lines(itinerary_id, buyer.client_id.as_deref()).await?;
        if lines.is_empty() {
            tracing::error!(itinerary_id, "a booking has no line whose cancellation could be priced");
            return Err(Failure::Unavailable);
        }
        let setup = self.search.setup();
        let mut total: Option<CancelQuote> = None;
        for line in lines.iter().filter(|line| line.status != CANCELLED) {
            let connections = &setup.connections;
            let supplier = connections.for_booking(line.organization_id, &line.supplier_code, line.account_id);
            let supplier = supplier.filter(|_| !line.reference_id.is_empty());
            let supplier = supplier.ok_or(Failure::OfferUnavailable)?;
            let quote = supplier.cancellation_quote(&self.reference(line)).await;
            let status = if quote.is_ok() { "success" } else { "failed" };
            note(line, Operation::CancelPenalty, status, &line.reference_id).await;
            let quote = quote?;
            total = Some(match total {
                None => quote,
                Some(total) => CancelQuote {
                    penalty_amount: total.penalty_amount + quote.penalty_amount,
                    refund_amount: both(total.refund_amount, quote.refund_amount),
                    deadline: [total.deadline, quote.deadline].into_iter().flatten().min(),
                    currency: total.currency,
                },
            });
        }
        total.ok_or(Failure::OfferUnavailable)
    }
}

/// An unknown amount makes the sum unknown.
fn both(one: Option<f64>, other: Option<f64>) -> Option<f64> {
    Some(one? + other?)
}

/// The supplier's figures as we store and compare them.
pub(super) fn figures(result: &supplier::CancelResult) -> SupplierFigures<'_> {
    SupplierFigures {
        refund: result.refund_amount,
        penalty: result.penalty_amount,
        currency: &result.currency,
    }
}

/// A quote without any amount did not state a penalty of 0, it stated nothing.
pub(super) fn quoted(quote: &CancelQuote) -> SupplierFigures<'_> {
    let is_stated = quote.refund_amount.unwrap_or(0.0) + quote.penalty_amount > 0.0;
    SupplierFigures {
        refund: quote.refund_amount,
        penalty: is_stated.then_some(quote.penalty_amount),
        currency: &quote.currency,
    }
}

/// Gives claimed lines back. One that stays claimed by mistake waits for an operator.
async fn release(lines: &[Line], claim_id: &str) {
    if lines.is_empty() {
        return;
    }
    let ids: Vec<i64> = lines.iter().map(|line| line.id).collect();
    if let Err(error) = db::transaction(async |tx| cancellations::release(tx, &ids, claim_id).await).await {
        let booking_id = &lines[0].booking_id;
        tracing::error!(%error, booking_id, ?ids, "lines were not given back; nobody can cancel them");
    }
}
