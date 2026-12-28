//! Cancelling in test mode. There is no supplier and nothing is stored.
//!
//! A booking of several rooms is remembered as it was made, so its rooms really go, one after the other,
//! by the same terms as those of a live one. Every other itinerary is made up and gives everything back.

use std::time::Instant;

use abeds_db::bookings::Booking;
use abeds_db::cancellations::SupplierFigures;
use abeds_foundation::error::ApiError;
use abeds_foundation::json;
use jiff::ToSpan as _;
use jiff::tz::TimeZone;

use crate::cancel::plan::{self, Plan, check_breakdown, check_not_pending, mark, selection, takes_whole};
use crate::cancel::{CancelTerms, Cancelled, answer};
use crate::refund::{self, CANCELLED, RoomRefund, whole_booking};
use crate::{BookingService, Buyer};

impl BookingService {
    pub(super) fn cancel_test(
        &self,
        buyer: &Buyer,
        itinerary_id: &str,
        rooms: &[i64],
        reason: &str,
        started: Instant,
    ) -> Result<Cancelled, ApiError> {
        // Where it lies, so that of two requests at a time each knows what the other one left.
        let cancelled = self
            .test_bookings
            .change(itinerary_id, &buyer.tenant, (self.clock)(), |itinerary| {
                self.cancel_remembered(&mut itinerary.booking, rooms, reason, started)
            });
        let cancelled = match cancelled {
            Some(cancelled) => cancelled?,
            None => {
                let booking = self.test_booking(buyer, itinerary_id)?.booking;
                selection(rooms, &booking)?;
                Cancelled {
                    message: "Sandbox cancellation simulated successfully; nothing was written.".to_owned(),
                    ..answer::whole(&booking, booking.total, 0.0, reason, started)
                }
            }
        };
        Ok(Cancelled {
            is_test: true,
            ..cancelled
        })
    }

    fn cancel_remembered(
        &self,
        booking: &mut Booking,
        rooms: &[i64],
        reason: &str,
        started: Instant,
    ) -> Result<Cancelled, ApiError> {
        let now = (self.clock)();
        let named = selection(rooms, booking)?;
        if takes_whole(booking, named.as_deref()) {
            if booking.is_cancelled() {
                let refund = booking.cancel_refund.unwrap_or(0.0);
                return Ok(answer::whole_again(booking, refund, started));
            }
            let convert = |amount, from: &str, to: &str| self.convert(amount, from, to);
            let refund = whole_booking(&*booking, SupplierFigures::default(), now, &convert);
            CANCELLED.clone_into(&mut booking.status);
            booking.updated_at = now;
            (booking.cancel_refund, booking.cancel_penalty) = (Some(refund.refund), Some(refund.penalty));
            return Ok(answer::whole(booking, refund.refund, refund.penalty, reason, started));
        }

        let plan = Plan::new(booking, named)?;
        if !plan.live.is_empty() {
            let refunds = self.test_refunds(booking, &plan)?;
            mark(booking, &refunds, now);
        }
        Ok(answer::rooms(booking, &plan.covered, plan.live, reason, started))
    }

    pub(super) fn test_terms(
        &self,
        buyer: &Buyer,
        itinerary_id: &str,
        rooms: &[i64],
        started: Instant,
    ) -> Result<CancelTerms, ApiError> {
        let remembered = self.test_bookings.get(itinerary_id, &buyer.tenant, (self.clock)());
        let Some(itinerary) = remembered else {
            let booking = self.test_booking(buyer, itinerary_id)?.booking;
            selection(rooms, &booking)?;
            return Ok(made_up(&booking, started));
        };
        let booking = &itinerary.booking;
        let named = selection(rooms, booking)?;
        if takes_whole(booking, named.as_deref()) {
            return Ok(self.whole_terms(booking, None, started));
        }
        let plan = Plan::new(booking, named)?;
        let refunds = match plan.live.is_empty() {
            true => Vec::new(),
            false => self.test_refunds(booking, &plan)?,
        };
        Ok(answer::terms_of_rooms(booking, &plan.covered, &refunds, "", started))
    }

    /// The same questions as to a live booking, except whether its supplier can do it: it has none.
    fn test_refunds(&self, booking: &Booking, plan: &Plan) -> Result<Vec<RoomRefund>, ApiError> {
        if !plan.is_completing {
            check_not_pending(booking)?;
        }
        check_breakdown(booking)?;
        let gone = plan.is_last.then(|| plan::gone(booking));
        let convert = |amount, from: &str, to: &str| self.convert(amount, from, to);
        let refunds = refund::of_rooms(booking, &plan.live, gone, (self.clock)(), &convert);
        refunds.map_err(|error| {
            tracing::error!(%error, itinerary_id = booking.itinerary_id, "the rooms of a test booking have no refund");
            ApiError::internal()
        })
    }
}

/// A made-up booking is free until the evening two days before the stay, and says so at any time.
fn made_up(booking: &Booking, started: Instant) -> CancelTerms {
    let deadline = TimeZone::UTC.to_timestamp((booking.checkin - 2.days()).at(18, 0, 0, 0));
    CancelTerms {
        itinerary_id: booking.itinerary_id.clone(),
        currency: booking.currency.clone(),
        refund: booking.total,
        penalty: 0.0,
        deadline: deadline.map(json::rfc3339).unwrap_or_default(),
        message: "Free cancellation confirmed: 100% refund, no penalty.".to_owned(),
        took: started.elapsed(),
        rooms: Vec::new(),
        total: booking.total,
    }
}
