//! An agency gives a booking back, all of it or some of its rooms, or asks what that would cost.
//!
//! ```text
//! request ──> align       rooms our operators cancelled at the platform are refunded first
//!         ──> plan        the whole booking, or some of its rooms
//!         ──> claim       nobody else touches the money of this booking
//!         ──> platform ─┬─> refund      every level of the chain, by the terms the agency was sold
//!                       ├─> release     the platform says no
//!                       └─> review      nobody knows what the supplier did (see `review`)
//! ```
//!
//! What was read before the claim can have changed until then. So the booking is read again under the claim and planned
//! once more, and only that is acted on.
//!
//! A refund that cannot be written leaves the booking claimed. It is cancelled at the supplier, and another try would
//! cancel there again, so an operator puts it right. The cards of a booking are refunded before that is written, for the
//! same reason: what did not reach them must not be in the ledger.
//!
//! An operator can also cancel at the platform without the agency: `follow` brings that here.

mod align;
mod follow;
mod money;
mod page;
mod plan;
mod review;

use std::sync::Arc;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::cancel_refusal::{is_outcome_unknown, overtaken};
use abeds_booking::{Buyer, Cancelled, SupplierRefund};
use abeds_db::retail_bookings::{CANCELLED, CONFIRMED, ON_REQUEST, RetailBooking};
use abeds_db::retail_cancellations::{self, EndedRooms};
use abeds_db::{Error, Result, retail_ledger};
use abeds_foundation::error::{ApiError, Code};
use abeds_search::round2;
use abeds_sessionlog::{Recorder, Relation};
use jiff::Timestamp;
use laravel::db;
use serde::Deserialize;

use self::money::{BookedTerms, Part, RoomRefund, buffer, paid_by_card, without};
use self::plan::Plan;
use super::page::platform_booking;
use super::{reach_booking, tenant_of};
use crate::letters::{News, tell};
use crate::payments::{CardRefund, INVOICE_REFUND};
use crate::wording::itinerary_of;
use crate::{RetailService, refused, require};

pub use self::follow::Settlement;
pub use self::page::{CancelPage, CancelledByRoom, Remaining, RoomLine};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CancelRequest {
    pub reason: String,
    /// Counted from 0. None cancels everything that is left.
    pub room_indexes: Vec<i64>,
}

impl RetailService {
    /// What [`cancel`](Self::cancel) would give back now. Nothing is written.
    pub async fn cancel_terms(
        &self,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        id: i64,
        rooms: &[i64],
    ) -> Result<CancelPage> {
        let mut booking = cancellable(who, id).await?;
        let now = (self.clock)();
        if let Some(alignment) = self.unfollowed(&booking).await? {
            booking = without(booking, &alignment.refunds, &[], now);
        }
        let plan = Plan::of(&booking, rooms).map_err(refused)?;
        if let Some(plan) = &plan
            && plan.live.is_empty()
        {
            return Ok(CancelPage::of_rooms(&booking, plan.clone(), &[]).with_remaining(who, &booking));
        }
        let itinerary_id = itinerary_of(&booking);
        let buyer = agency(&booking, recorder).await;
        let asked = plan.as_ref().map_or(&[][..], Plan::asked);
        let quote = self.bookings.cancel_terms(&buyer, itinerary_id, asked).await;
        let quote = quote.map_err(refused)?;

        let terms = self.booked_terms(&booking).await;
        let Some(plan) = plan else {
            let part = terms.part(None, quote.share(), now);
            return Ok(CancelPage::of_whole(&booking, part, part.share, &booking.status));
        };
        let mut refunds = Vec::with_capacity(plan.live.len());
        for index in &plan.live {
            let line = quote.rooms.iter().find(|line| line.room_index == *index);
            let share = match line {
                Some(line) => line.share(),
                // It was asked about the whole booking, which has one share for every room.
                None if quote.rooms.is_empty() => quote.share(),
                None => {
                    let message = format!("the platform has no terms for room {index} of booking {id}");
                    return Err(Error::msg(message));
                }
            };
            refunds.push(terms.room(*index, share, now));
        }
        let after = without(booking.clone(), &refunds, &[], now);
        Ok(CancelPage::of_rooms(&booking, plan, &refunds).with_remaining(who, &after))
    }

    /// Cancels the named rooms, or everything that is left when none is named. It runs to its end, also when the agent
    /// closes the page: the supplier may have cancelled by then.
    pub async fn cancel(
        self: &Arc<Self>,
        who: &RetailPrincipal,
        recorder: Option<Recorder>,
        id: i64,
        request: CancelRequest,
    ) -> Result<CancelPage> {
        let booking = cancellable(who, id).await?;
        // Asked before anything is cancelled: without the provider the customer would not get the money back.
        if !self.handles_money_of(&booking) {
            let message = "a booking that was paid by card cannot be cancelled while card payments are not available";
            return Err(refused(ApiError::new(Code::NotSupported, message)));
        }
        let (service, actor) = (Arc::clone(self), who.actor());
        let work = async move {
            let (page, news) = service.cancel_now(booking, &actor, recorder, request).await?;
            if let Some(news) = news {
                tell(id, news);
            }
            Ok(page)
        };
        abeds_db::to_the_end(work).await?
    }

    /// Returns what there is to tell the agency too. That is nothing when all of it was cancelled before.
    pub(super) async fn cancel_now(
        &self,
        booking: RetailBooking,
        actor: &str,
        recorder: Option<Recorder>,
        request: CancelRequest,
    ) -> Result<(CancelPage, Option<News>)> {
        let named = &request.room_indexes;
        let booking = self.align(booking).await?;
        let planned = Plan::of(&booking, named).map_err(refused)?;
        if let Some(plan) = &planned
            && plan.live.is_empty()
        {
            return Ok((CancelPage::of_rooms(&booking, plan.clone(), &[]), None));
        }

        let booking = self.claim(booking.id).await?;
        let plan = match (planned, Plan::of(&booking, named)) {
            (None, Ok(None)) if booking.rooms.iter().all(|room| room.status.is_empty()) => None,
            (Some(_), Ok(Some(plan))) if !plan.live.is_empty() => Some(plan),
            _ => {
                release(&booking).await;
                let message = "the booking changed while the cancellation started; try again";
                return Err(refused(overtaken(message)));
            }
        };
        let buyer = agency(&booking, recorder).await;
        let reason = match request.reason.trim() {
            "" => format!("cancelled by {actor}"),
            reason => reason.to_owned(),
        };
        let asked_at = (self.clock)();
        let asked = plan.as_ref().map_or(&[][..], Plan::asked);
        let cancelled = self
            .bookings
            .cancel(&buyer, itinerary_of(&booking), asked, &reason)
            .await;
        let cancelled = match cancelled {
            Ok(cancelled) => cancelled,
            Err(refusal) => {
                let rooms = plan.map(|plan| plan.live).unwrap_or_default();
                return Err(not_cancelled(&booking, &rooms, refusal, asked_at).await);
            }
        };
        match plan {
            None => {
                let page = self.end_whole(&booking, cancelled, actor).await?;
                let refunded_to_cards = Some(page.card_refund);
                Ok((page, Some(News::Cancelled { refunded_to_cards })))
            }
            Some(plan) => {
                let (page, news) = self.end_rooms(booking, plan, cancelled, actor).await?;
                Ok((page, Some(news)))
            }
        }
    }

    async fn end_whole(&self, booking: &RetailBooking, cancelled: Cancelled, actor: &str) -> Result<CancelPage> {
        let share = cancelled.share();
        let refunded = self
            .refund_whole(booking, share, (self.clock)(), cancelled.supplier_refund, None, actor)
            .await;
        let (part, card_share) = refunded.map_err(|unwritten| not_refunded(booking, &unwritten.error))?;
        Ok(CancelPage::of_whole(booking, part, card_share, CANCELLED))
    }

    async fn end_rooms(
        &self,
        booking: RetailBooking,
        mut plan: Plan,
        cancelled: Cancelled,
        actor: &str,
    ) -> Result<(CancelPage, News)> {
        let id = booking.id;
        let share = cancelled.share();
        let lines = cancelled.by_room.map(|by_room| by_room.rooms);
        if lines.is_none() {
            tracing::warn!(
                id,
                "the platform cancelled a whole booking for some of its rooms; all are refunded"
            );
            plan.extend(&booking);
        }
        let now = (self.clock)();
        let terms = self.booked_terms(&booking).await;
        let mut refunds = Vec::with_capacity(plan.live.len());
        for index in &plan.live {
            let share = match &lines {
                None => share,
                Some(lines) => match lines
                    .iter()
                    .find(|line| line.room_index == *index && !line.was_cancelled)
                {
                    Some(line) => line.share(),
                    None => {
                        tracing::error!(id, index, "the platform did not cancel a room it was asked for");
                        continue;
                    }
                },
            };
            refunds.push(terms.room(*index, share, now));
        }
        if refunds.is_empty() {
            release(&booking).await;
            return Err(failed("the cancellation could not be recorded; nothing was refunded"));
        }
        let supplier_refund = cancelled
            .supplier_refund
            .and_then(|refund| self.for_our_books(&booking, refund));
        let ended = self
            .refund_rooms(booking.clone(), &mut refunds, &[], supplier_refund, actor)
            .await;
        let after = ended.map_err(|unwritten| not_refunded(&booking, &unwritten.error))?;
        let news = news_of(&after, &refunds);
        Ok((CancelPage::of_rooms(&after, plan, &refunds), news))
    }

    /// Refunds every level of a claimed booking whose platform booking is cancelled, and its cards. `share` is what the
    /// platform gave back, and the agency's terms are those of `at`. `earlier` is what the cards have back already of
    /// this same refund, `None` when it is a new one.
    ///
    /// Returns the agency's part, and which part of their payment the cards got back.
    async fn refund_whole(
        &self,
        booking: &RetailBooking,
        share: f64,
        at: Timestamp,
        supplier_refund: Option<SupplierRefund>,
        earlier: Option<f64>,
        actor: &str,
    ) -> Result<(Part, f64), Unwritten> {
        let part = self.booked_terms(booking).await.part(None, share, at);
        let refund = round2(booking.net_total * part.share);
        let supplier_refund = supplier_refund.and_then(|refund| self.for_our_books(booking, refund));
        let (card_share, card_share_in_all) = self.refund_whole_card(booking, part, earlier).await;
        let refunds = money::of_whole(booking, part, card_share);
        let commission = (card_share > 0.0 && owes_commission(booking)).then_some(card_share_in_all);
        let ended = db::transaction(async |tx| {
            let is_ended = retail_cancellations::end(tx, booking.id, actor, supplier_refund, refund, &refunds).await?;
            if let Some(share) = commission.filter(|_| is_ended) {
                retail_ledger::reverse_commission(tx, booking.id, share).await?;
            }
            Ok(is_ended)
        });
        written(ended.await, card_share > 0.0)?;
        Ok((part, card_share))
    }

    /// Returns which part of their payment the cards got back, for this refund and with all before it.
    async fn refund_whole_card(&self, booking: &RetailBooking, part: Part, earlier: Option<f64>) -> (f64, f64) {
        let paid = paid_by_card(booking);
        let wanted = round2(paid * part.share);
        if wanted <= 0.0 {
            return (0.0, 0.0);
        }
        // Of a refund that was begun before only the rest is left. Both amounts are whole cents.
        let rest = round2(wanted - earlier.unwrap_or_default());
        let CardRefund { before, now } = if rest > 0.005 {
            self.refund_cards(booking, rest).await
        } else {
            CardRefund::default()
        };
        match earlier {
            Some(earlier) => {
                let share = (earlier + now).min(wanted) / paid;
                (share, share)
            }
            None => (now / paid, (before + now) / paid),
        }
    }

    /// Refunds rooms of a claimed booking, which goes back to the status it has here unless no room is left. `released`
    /// are booked again. Returns the booking as it is now, and `cancelled` has what the cards really got back.
    async fn refund_rooms(
        &self,
        booking: RetailBooking,
        cancelled: &mut [RoomRefund],
        released: &[i64],
        supplier_refund: Option<f64>,
        actor: &str,
    ) -> Result<RetailBooking, Unwritten> {
        let wanted = round2(cancelled.iter().fold(0.0, |sum, room| sum + room.card));
        let mut card = CardRefund::default();
        let mut reached = 1.0;
        if wanted > 0.0 {
            card = self.refund_cards(&booking, wanted).await;
            // A sum of cents can be a trace below what was asked for, and then half a cent would round down.
            card.now = round2(card.now);
            reached = card.now / wanted;
            for room in &mut *cancelled {
                room.scale_card(reached);
            }
        }
        let commission_share = (card.before + card.now) / paid_by_card(&booking);
        let commission = (card.now > 0.0 && owes_commission(&booking)).then_some(commission_share);
        let refunds = money::of_rooms(&booking, cancelled, reached);
        let refund = cancelled.iter().fold(0.0, |sum, room| sum + room.refund);
        let indexes: Vec<i64> = cancelled.iter().map(|room| room.index).collect();
        let after = without(booking, cancelled, released, (self.clock)());
        let ended = EndedRooms {
            id: after.id,
            actor,
            status: &after.status,
            rooms: &after.rooms,
            cancelled: &indexes,
            agency_refund: round2(refund),
            supplier_refund,
            refunds: &refunds,
        };
        let ended = db::transaction(async |tx| {
            let is_ended = retail_cancellations::end_rooms(tx, &ended).await?;
            if let Some(share) = commission.filter(|_| is_ended) {
                retail_ledger::reverse_commission(tx, after.id, share).await?;
            }
            Ok(is_ended)
        });
        written(ended.await, wanted > 0.0)?;
        Ok(after)
    }

    /// The terms need the platform's booking only when the agency's free time ends earlier than ours.
    async fn booked_terms<'a>(&'a self, booking: &'a RetailBooking) -> BookedTerms<'a> {
        let platform = if buffer(booking).is_zero() {
            None
        } else {
            let platform = platform_booking(booking).await;
            if platform.as_ref().is_none_or(|platform| platform.rooms.is_empty()) {
                let id = booking.id;
                tracing::warn!(
                    id,
                    "a booking has no terms at the platform; its deadlines decide what comes back"
                );
            }
            platform
        };
        BookedTerms::new(&self.bookings, booking, platform)
    }

    /// The supplier's refund in the currency we owe the supplier. One that cannot be converted counts as unknown, or it
    /// would stand there in the wrong currency.
    fn for_our_books(&self, booking: &RetailBooking, refund: SupplierRefund) -> Option<f64> {
        let ours = &booking.supplier_currency;
        if refund.currency.is_empty() || ours.is_empty() || refund.currency.eq_ignore_ascii_case(ours) {
            return Some(refund.amount);
        }
        let converted = self.bookings.convert(refund.amount, &refund.currency, ours);
        if converted.is_none() {
            tracing::warn!(
                id = booking.id,
                ?refund,
                ours,
                "a supplier's refund cannot be converted"
            );
        }
        converted
    }

    /// Holds a booking for its cancellation.
    async fn claim(&self, id: i64) -> Result<RetailBooking> {
        let claimed = claim(id, &[CONFIRMED, ON_REQUEST]).await;
        let claimed = claimed.map_err(|error| not_started(id, &error))?;
        claimed.ok_or_else(|| {
            let message = "this booking is already being cancelled or is no longer active";
            refused(ApiError::conflict(message))
        })
    }
}

/// A booking the user may cancel, with an itinerary.
pub(super) async fn cancellable(who: &RetailPrincipal, id: i64) -> Result<RetailBooking> {
    require(who, Permission::Cancel)?;
    let booking = reach_booking(who, id).await?;
    if booking.itinerary_id.is_none() || !booking.is_live() {
        let message = "this booking cannot be cancelled in its current state";
        return Err(refused(ApiError::conflict(message)));
    }
    Ok(booking)
}

/// What to tell the agency of rooms that were just refunded. With the last one gone the whole booking is.
fn news_of(after: &RetailBooking, refunds: &[RoomRefund]) -> News {
    if after.status == CANCELLED {
        return News::Cancelled {
            refunded_to_cards: None,
        };
    }
    let sum = |part: fn(&RoomRefund) -> f64| round2(refunds.iter().fold(0.0, |sum, room| sum + part(room)));
    News::RoomsCancelled {
        rooms: refunds.iter().map(|room| room.index).collect(),
        refund: sum(|room| room.refund),
        refunded_to_cards: sum(|room| room.card),
    }
}

/// The agency gets back its own markup of a card payment, and less of it when the cards get something back.
fn owes_commission(booking: &RetailBooking) -> bool {
    booking.card_commission_mode == INVOICE_REFUND
}

/// A refund of a claimed booking that is not written down.
struct Unwritten {
    error: Error,
    /// The cards may have their money back. Another try would refund them once more, so the booking stays claimed.
    is_card_refunded: bool,
}

impl From<Error> for Unwritten {
    fn from(error: Error) -> Self {
        Self {
            error,
            is_card_refunded: false,
        }
    }
}

/// `is_ended` is whether the booking was still claimed.
fn written(is_ended: Result<bool>, is_card_refunded: bool) -> Result<(), Unwritten> {
    let error = match is_ended {
        Ok(true) => return Ok(()),
        Ok(false) => Error::msg("the booking is not claimed any more"),
        Err(error) => error,
    };
    Err(Unwritten {
        error,
        is_card_refunded,
    })
}

/// Gives a booking back whose refund is not written, unless its cards may be refunded.
async fn release_unwritten(booking: &RetailBooking, unwritten: Unwritten) -> Error {
    if unwritten.is_card_refunded {
        let (id, error) = (booking.id, &unwritten.error);
        tracing::error!(%error, id, "cards may be refunded and that is not written; the booking stays claimed, correct it by hand");
    } else {
        release(booking).await;
    }
    unwritten.error
}

async fn claim(id: i64, from: &[&str]) -> Result<Option<RetailBooking>> {
    db::transaction(async |tx| retail_cancellations::claim(tx, id, from).await).await
}

/// Gives a claimed booking back the status it had.
async fn release(booking: &RetailBooking) {
    if let Err(error) = retail_cancellations::release(booking.id, &booking.status).await {
        tracing::error!(%error, id = booking.id, "a booking was not cancelled and is still claimed; nobody can cancel it");
    }
}

/// The platform did not cancel a claimed booking, or nobody knows whether it did. `rooms` are those it was asked for.
async fn not_cancelled(booking: &RetailBooking, rooms: &[i64], refusal: ApiError, asked_at: Timestamp) -> Error {
    if !is_outcome_unknown(&refusal) {
        release(booking).await;
        return refused(refusal);
    }
    let id = booking.id;
    tracing::error!(id, ?rooms, %refusal, "nobody knows whether a supplier cancelled; the booking is under review");
    let reason = format!("supplier cancellation outcome unknown: {refusal}");
    let parked = db::transaction(async |tx| retail_cancellations::park(tx, id, &reason, rooms, asked_at).await);
    match parked.await {
        Ok(true) => {}
        Ok(false) => tracing::error!(id, "a booking that needs a review is not claimed any more"),
        Err(error) => tracing::error!(%error, id, "a booking needs a review and is still claimed"),
    }
    failed("the cancellation outcome is not confirmed yet; the booking is under review and ArabiaBeds will confirm it")
}

fn not_started(id: i64, error: &Error) -> Error {
    tracing::error!(%error, id, "a cancellation could not start");
    failed("the cancellation could not start; nothing was cancelled")
}

fn not_refunded(booking: &RetailBooking, error: &Error) -> Error {
    let (id, itinerary_id) = (booking.id, itinerary_of(booking));
    tracing::error!(%error, id, itinerary_id, "a supplier cancelled and the refund is not written; correct it by hand");
    failed("the booking was cancelled but the refund could not be recorded; ArabiaBeds will correct it")
}

/// An error of ours whose message the agent has to read.
fn failed(message: &str) -> Error {
    refused(ApiError::new(Code::Internal, message))
}

/// The agency as the platform knows it. The session of the request shows up among those of the booking.
async fn agency(booking: &RetailBooking, recorder: Option<Recorder>) -> Buyer {
    if let Some(recorder) = &recorder {
        recorder.link(itinerary_of(booking), Relation::Touched).await;
    }
    Buyer::agency(tenant_of(booking), recorder)
}
