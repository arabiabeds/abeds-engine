//! Cancels some rooms of a booking and keeps the rest.
//!
//! ```text
//! plan      which rooms, and whether the booking lets them go
//! rooms     claimed, together with the one line that holds them
//! refund    worked out from the booking under the lock, before the supplier is told
//! supplier  told to cancel
//! outcome   cancelled, unknown or given back             each is written down, room by room
//! ```
//!
//! With the last room the booking ends like one that was cancelled as a whole.

use std::sync::Arc;
use std::time::Instant;

use abeds_db::attempts::Operation;
use abeds_db::bookings::{self, Booking};
use abeds_db::cancellations::{self, Line, SupplierFigures};
use abeds_db::room_cancellations::{self, Claim, Outcome, Refusal, Request, TakenRoom};
use abeds_db::suppliers::{self, Capability};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json;
use abeds_search::round2;
use abeds_supplier::{CancelRoomsError, ErrorKind, PartialCancel, RoomsCancelResult, Supplier};
use jiff::Timestamp;
use laravel::db;
use uuid::Uuid;

use crate::booked::not_found;
use crate::cancel::plan::{self, Plan, check_breakdown, check_not_pending, mark, not_active};
use crate::cancel::refusal::{already_cancelled, may_be_cancelled, not_by_room, overtaken, refused};
use crate::cancel::whole::{Stopped, quoted};
use crate::cancel::{CancelTerms, Cancelled, SupplierRefund, answer, is_retail, note, watch_margin};
use crate::change::changing;
use crate::events::RoomsGone;
use crate::failure::Failure;
use crate::refund::{self, CANCELLED, RoomRefund};
use crate::stay::invalid;
use crate::{BookingService, Buyer, to_the_end};

/// How a supplier answered to a cancellation of claimed rooms.
enum Answered {
    /// It knows the rooms, or it may have changed them. What became of each is written down.
    Settled(Vec<Outcome>),
    /// Nothing changed, for the reason in the note. The rooms are given back.
    Refused { note: String, error: ApiError },
}

impl BookingService {
    /// `named` is `None` for everything that is left of a booking.
    pub(super) async fn cancel_rooms(
        self: &Arc<Self>,
        buyer: &Buyer,
        booking: Booking,
        named: Option<Vec<i64>>,
        reason: &str,
        started: Instant,
    ) -> Result<Cancelled, ApiError> {
        let plan = Plan::new(&booking, named.clone())?;
        if plan.live.is_empty() {
            return Ok(answer::rooms(&booking, &plan.covered, Vec::new(), reason, started));
        }
        self.check_rooms(buyer, &booking, &plan).await?;
        let (service, buyer, reason) = (Arc::clone(self), buyer.clone(), reason.to_owned());
        to_the_end(async move {
            let taken = room_cancellations::taken(&booking.booking_id)
                .await
                .map_err(Failure::from)?;
            let Some(rooms) = left(&booking, named, &taken)? else {
                return service.cancel_unmarked(&buyer, &booking, &reason, started).await;
            };
            let is_completing = completes(&booking, &rooms, &taken);
            let (line, supplier) = service.room_line(&buyer, &booking, is_completing).await?;
            let claim_id = Uuid::new_v4().to_string();
            let claim = service
                .claim_rooms(&buyer, &booking, &line, &rooms, &claim_id, &reason)
                .await?;
            let (booking, supplier_refund) = service
                .cancel_claimed(claim, &line, &*supplier, &rooms, &claim_id, &reason)
                .await?;
            Ok(Cancelled {
                supplier_refund,
                ..answer::rooms(&booking, &plan.covered, rooms, &reason, started)
            })
        })
        .await
    }

    /// A booking whose rooms say that some are cancelled while nothing was ever written down about it. It
    /// is cancelled as a whole.
    async fn cancel_unmarked(
        &self,
        buyer: &Buyer,
        booking: &Booking,
        reason: &str,
        started: Instant,
    ) -> Result<Cancelled, ApiError> {
        match self.cancel_lines(buyer, &booking.itinerary_id, reason).await {
            Ok(returned) => Ok(self.refunded(booking, &returned, reason, started).await),
            Err(Stopped::Overtaken) => Err(self.without_line(buyer, &booking.itinerary_id).await),
            Err(Stopped::Failed(failure @ (Failure::Ambiguous | Failure::Pending))) => {
                tracing::error!(
                    ?failure,
                    itinerary_id = booking.itinerary_id,
                    "it is unknown whether a booking is cancelled"
                );
                Err(may_be_cancelled(ApiError::internal()))
            }
            Err(Stopped::Failed(failure)) => Err(failure.into()),
        }
    }

    /// What can keep a client from giving a single room back. Finishing what was begun is always allowed.
    async fn check_rooms(&self, buyer: &Buyer, booking: &Booking, plan: &Plan) -> Result<(), ApiError> {
        if !plan.is_completing {
            if let Some(reason) = changing(buyer, &booking.itinerary_id).await? {
                return Err(refused(Code::Conflict, reason, "change_in_progress"));
            }
            check_not_pending(booking)?;
        }
        check_breakdown(booking)
    }

    /// The line that holds the rooms, and a supplier that can take single rooms out of it. An operator can
    /// switch this off for a supplier, but not for a booking that has lost a room already.
    async fn room_line(
        &self,
        buyer: &Buyer,
        booking: &Booking,
        is_completing: bool,
    ) -> Result<(Line, Arc<dyn Supplier>), ApiError> {
        let itinerary_id = &booking.itinerary_id;
        let lines = cancellations::active_lines(itinerary_id, buyer.client_id.as_deref()).await;
        let mut lines = lines.map_err(Failure::from)?;
        if lines.is_empty() {
            return Err(self.without_line(buyer, itinerary_id).await);
        }
        lines.retain(|line| line.status != CANCELLED);
        if lines.len() > 1 {
            let message = "this booking spans several supplier reservations; its rooms cannot be cancelled one by one";
            return Err(refused(Code::Conflict, message, "multiple_supplier_lines"));
        }
        let line = lines.pop().ok_or_else(|| not_active(itinerary_id))?;
        let setup = self.search.setup();
        let supplier = setup
            .connections
            .for_booking(line.organization_id, &line.supplier_code, line.account_id);
        let supplier = supplier.filter(|supplier| !line.reference_id.is_empty() && supplier.room_canceller().is_some());
        let supplier = Arc::clone(supplier.ok_or_else(not_by_room)?);
        if !is_completing {
            let is_capable = suppliers::is_capable(&line.supplier_code, Capability::PartialCancellation).await;
            if !is_capable.map_err(Failure::from)? {
                return Err(not_by_room());
            }
        }
        Ok((line, supplier))
    }

    /// Why no line is active: another request has cancelled the booking since we read it, or its rows do
    /// not fit together.
    async fn without_line(&self, buyer: &Buyer, itinerary_id: &str) -> ApiError {
        match self.find(buyer, itinerary_id).await {
            Ok(booking) if booking.is_cancelled() => not_active(itinerary_id),
            _ => {
                tracing::error!(itinerary_id, "a booking has nothing that could be cancelled");
                Failure::Unavailable.into()
            }
        }
    }

    async fn claim_rooms(
        &self,
        buyer: &Buyer,
        booking: &Booking,
        line: &Line,
        rooms: &[i64],
        claim_id: &str,
        reason: &str,
    ) -> Result<Claim, ApiError> {
        let client_id = buyer.client_id.as_deref().unwrap_or_default();
        let (channel, requested_by) = match (&buyer.portal_user, &buyer.stand_in) {
            (Some(user), _) => ("backoffice", user.name.as_str()),
            (None, Some(person)) => ("retail", person.as_str()),
            (None, None) if is_retail(client_id) => ("retail", client_id),
            (None, None) => ("partner", client_id),
        };
        let session_id = match &buyer.recorder {
            Some(recorder) => Some(recorder.id().await.to_string()),
            None => None,
        };
        let request = Request {
            itinerary_id: &booking.itinerary_id,
            client_id: buyer.client_id.as_deref(),
            line_id: line.id,
            rooms,
            claim_id,
            channel,
            requested_by,
            reason,
            session_id: session_id.as_deref(),
        };
        let claimed = db::transaction(async |tx| room_cancellations::claim(tx, &request).await).await;
        claimed.map_err(Failure::from)?.map_err(|refusal| match refusal {
            Refusal::NotFound => not_found(&booking.itinerary_id),
            Refusal::NotActive => not_active(&booking.itinerary_id),
            Refusal::NoSuchRoom => no_such_room(),
            Refusal::AlreadyCancelled(rooms) => already_cancelled(&rooms),
            Refusal::InProgress => in_progress(),
        })
    }

    /// Tells the supplier to cancel the claimed rooms and writes down what comes of it. Returns the booking
    /// without them, and what the supplier gives back for them.
    async fn cancel_claimed(
        &self,
        claim: Claim,
        line: &Line,
        supplier: &dyn Supplier,
        rooms: &[i64],
        claim_id: &str,
        reason: &str,
    ) -> Result<(Booking, Option<SupplierRefund>), ApiError> {
        let booking = &claim.booking;
        let itinerary_id = &booking.itinerary_id;
        // First, because a supplier's cancellation cannot be taken back when there is no refund for it.
        let refunds = match self.refunds(&claim, rooms) {
            Ok(refunds) => refunds,
            Err(problem) => {
                tracing::error!(
                    itinerary_id,
                    ?rooms,
                    problem,
                    "rooms have no refund; they are not cancelled"
                );
                give_back(booking, claim_id, "refund figures unavailable").await;
                return Err(ApiError::internal());
            }
        };
        let canceller = supplier.room_canceller().ok_or_else(not_by_room)?;
        let indexes: Vec<usize> = rooms.iter().map(|room| *room as usize).collect();
        let answer = canceller.cancel_rooms(&self.reference(line), &indexes, reason).await;
        let (status, answered) = read_answer(answer, &claim, &refunds);
        note(line, Operation::Cancel, status, &reference_of(line, rooms)).await;

        let mut outcomes = match answered {
            Answered::Settled(outcomes) => outcomes,
            Answered::Refused { note, error } => {
                give_back(booking, claim_id, &note).await;
                return Err(error);
            }
        };
        let now = (self.clock)();
        if let Err(error) = self.settle(booking, claim_id, &outcomes, now).await {
            tracing::error!(%error, itinerary_id, ?rooms, "what a supplier did to rooms is not stored");
            // The supplier is not told again. The rooms wait for an operator, with what the client would
            // have got back. The supplier's figures are left out, because they can be the reason.
            for outcome in &mut outcomes {
                outcome.is_unknown = true;
                (outcome.supplier_refund, outcome.supplier_penalty) = (None, None);
                outcome.supplier_currency.clear();
                if outcome.note.is_empty() {
                    outcome.note = format!("supplier cancelled but recording failed: {error}");
                }
            }
            if let Err(error) = self.settle(booking, claim_id, &outcomes, now).await {
                tracing::error!(%error, itinerary_id, ?rooms, "rooms stay claimed; an operator has to settle them");
            }
        }
        if outcomes.iter().any(|outcome| outcome.is_unknown) {
            return Err(unknown(&outcomes));
        }
        for outcome in &outcomes {
            let figures = SupplierFigures {
                refund: outcome.supplier_refund,
                penalty: outcome.supplier_penalty,
                currency: &outcome.supplier_currency,
            };
            watch_margin(
                booking,
                Some(outcome.room_index),
                outcome.sale,
                outcome.penalty,
                figures,
            );
        }
        let supplier_refund = supplier_refund(&outcomes);
        if let Ok(Some(booking)) = bookings::find(itinerary_id, None).await {
            return Ok((booking, supplier_refund));
        }
        // The rooms are gone, so the client is not told of an error.
        let mut booking = claim.booking;
        mark(&mut booking, &refunds, now);
        Ok((booking, supplier_refund))
    }

    /// The refund of the claimed rooms. The database refuses parts that exceed the total, and it must not
    /// do so after the supplier has cancelled.
    fn refunds(&self, claim: &Claim, rooms: &[i64]) -> Result<Vec<RoomRefund>, String> {
        let Claim { booking, gone, is_last } = claim;
        let convert = |amount, from: &str, to: &str| self.convert(amount, from, to);
        let refunds = refund::of_rooms(booking, rooms, is_last.then_some(*gone), (self.clock)(), &convert);
        let refunds = refunds.map_err(|error| error.to_string())?;
        let sales = refunds.iter().fold(*gone, |sum, refund| sum + refund.sale);
        if sales > booking.total + 0.005 || refunds.iter().any(|refund| refund.sale < 0.0) {
            return Err(format!(
                "the rooms' shares {sales:.4} exceed the booking total {:.4}",
                booking.total
            ));
        }
        Ok(refunds)
    }

    /// Writes the outcomes down, together with the event about the rooms that are gone.
    async fn settle(
        &self,
        booking: &Booking,
        claim_id: &str,
        outcomes: &[Outcome],
        now: Timestamp,
    ) -> laravel::Result<()> {
        let cancelled: Vec<_> = outcomes.iter().filter(|outcome| !outcome.is_unknown).collect();
        let sum = |amount: fn(&Outcome) -> f64| round2(cancelled.iter().fold(0.0, |sum, room| sum + amount(room)));
        let gone = RoomsGone {
            room_indexes: cancelled.iter().map(|room| room.room_index).collect(),
            refund_amount: sum(|room| room.refund),
            penalty_amount: sum(|room| room.penalty),
            currency: booking.currency.clone(),
        };
        let gone = (!cancelled.is_empty()).then_some(&gone);
        db::transaction(async |tx| {
            let before = room_cancellations::complete(tx, booking, claim_id, outcomes, now).await?;
            self.tell_cancelled(tx, &before, gone).await
        })
        .await
    }

    pub(super) async fn terms_of_rooms(
        &self,
        buyer: &Buyer,
        booking: &Booking,
        named: Option<&[i64]>,
        started: Instant,
    ) -> Result<CancelTerms, ApiError> {
        let named = named.map(<[i64]>::to_vec);
        let wanted = Plan::new(booking, named.clone())?;
        if wanted.live.is_empty() {
            return Ok(answer::terms_of_rooms(booking, &wanted.covered, &[], "", started));
        }
        self.check_rooms(buyer, booking, &wanted).await?;
        let taken = room_cancellations::taken(&booking.booking_id)
            .await
            .map_err(Failure::from)?;
        let Some(rooms) = left(booking, named, &taken)? else {
            let quote = self.quote_lines(buyer, &booking.itinerary_id).await?;
            return Ok(self.whole_terms(booking, Some(&quote), started));
        };
        if let Some(room) = taken.iter().find(|room| rooms.contains(&room.room_index)) {
            return Err(match room.is_cancelled() {
                true => already_cancelled(&[room.room_index]),
                false => in_progress(),
            });
        }
        let is_completing = completes(booking, &rooms, &taken);
        let (line, supplier) = self.room_line(buyer, booking, is_completing).await?;
        let canceller = supplier.room_canceller().ok_or_else(not_by_room)?;
        let indexes: Vec<usize> = rooms.iter().map(|room| *room as usize).collect();
        let quote = canceller
            .cancellation_quote_rooms(&self.reference(&line), &indexes)
            .await;
        let status = if quote.is_ok() { "rooms_success" } else { "rooms_failed" };
        note(&line, Operation::CancelPenalty, status, &reference_of(&line, &rooms)).await;
        let quote = quote.map_err(Failure::from)?;

        let convert = |amount, from: &str, to: &str| self.convert(amount, from, to);
        let gone = wanted.is_last.then(|| plan::gone(booking));
        let refunds = refund::of_rooms(booking, &wanted.live, gone, (self.clock)(), &convert);
        let refunds = refunds.map_err(|error| {
            tracing::error!(%error, itinerary_id = booking.itinerary_id, "rooms have no refund");
            ApiError::internal()
        })?;
        for refund in &refunds {
            let of_room = quote
                .rooms
                .iter()
                .find(|room| room.room_index as i64 == refund.room_index);
            if let Some(room) = of_room {
                let index = Some(refund.room_index);
                watch_margin(booking, index, refund.sale, refund.penalty, quoted(&room.quote));
            }
        }
        let deadline = quote.rooms.iter().filter_map(|room| room.quote.deadline).min();
        let deadline = deadline.map(json::rfc3339).unwrap_or_default();
        Ok(answer::terms_of_rooms(
            booking,
            &wanted.covered,
            &refunds,
            &deadline,
            started,
        ))
    }
}

/// The rooms to cancel, or `None` when none was ever cancelled and all are meant.
fn left(booking: &Booking, named: Option<Vec<i64>>, taken: &[TakenRoom]) -> Result<Option<Vec<i64>>, ApiError> {
    let all = indexes(booking);
    let is_all = named.as_ref().is_none_or(|named| *named == all);
    if taken.is_empty() && is_all {
        return Ok(None);
    }
    let rooms = named.unwrap_or_else(|| free(booking, taken));
    if rooms.is_empty() {
        return Err(not_active(&booking.itinerary_id));
    }
    if !rooms.iter().all(|room| all.contains(room)) {
        return Err(no_such_room());
    }
    Ok(Some(rooms))
}

/// Whether these are the last rooms of a booking that has lost others before.
fn completes(booking: &Booking, rooms: &[i64], taken: &[TakenRoom]) -> bool {
    !taken.is_empty() && rooms == free(booking, taken)
}

fn free(booking: &Booking, taken: &[TakenRoom]) -> Vec<i64> {
    let mut free = indexes(booking);
    free.retain(|index| !taken.iter().any(|room| room.room_index == *index));
    free
}

fn indexes(booking: &Booking) -> Vec<i64> {
    let mut indexes: Vec<i64> = booking.rooms.iter().map(|room| room.room_index).collect();
    indexes.sort_unstable();
    indexes.dedup();
    indexes
}

/// What the supplier's answer means for the claimed rooms, and the word for it in the audit trail.
fn read_answer(
    answer: Result<RoomsCancelResult, CancelRoomsError>,
    claim: &Claim,
    refunds: &[RoomRefund],
) -> (&'static str, Answered) {
    let unknown = |note: String| Answered::Settled(outcomes(refunds, |_| Some(note.clone())));
    let error = match answer {
        Ok(result) => {
            return match broken_promise(&result, refunds, claim.is_last) {
                None => ("rooms_success", Answered::Settled(cancelled(&result, refunds))),
                Some(problem) => {
                    let itinerary_id = &claim.booking.itinerary_id;
                    tracing::error!(
                        itinerary_id,
                        problem,
                        "a supplier's answer to a cancellation makes no sense"
                    );
                    (
                        "rooms_unknown",
                        unknown(format!("supplier answer out of contract: {problem}")),
                    )
                }
            };
        }
        Err(CancelRoomsError::Incomplete(partial)) => {
            tracing::error!(error = %partial, itinerary_id = claim.booking.itinerary_id, "rooms were cancelled in part");
            return ("rooms_unknown", Answered::Settled(incomplete(&partial, refunds)));
        }
        Err(CancelRoomsError::Failed(error)) => error,
    };
    let refused = |note: String, error: ApiError| Answered::Refused { note, error };
    match error.kind() {
        ErrorKind::PartialCancelNotAllowed => {
            let note = "the supplier does not allow cancelling only some rooms".to_owned();
            ("rooms_not_allowed", refused(note, not_allowed()))
        }
        ErrorKind::Rejected => {
            let note = format!("the supplier refused: {error}");
            ("rooms_rejected", refused(note, Failure::from(error).into()))
        }
        ErrorKind::Unavailable | ErrorKind::NotSupported => {
            let note = format!("nothing was sent: {error}");
            ("rooms_failed", refused(note, Failure::from(error).into()))
        }
        // Whatever else it is, nobody has said that nothing happened.
        kind => {
            tracing::error!(%error, itinerary_id = claim.booking.itinerary_id, "it is unknown whether rooms are cancelled");
            let word = if kind == ErrorKind::Ambiguous {
                "ambiguous"
            } else {
                "unknown"
            };
            ("rooms_unknown", unknown(format!("supplier outcome {word}: {error}")))
        }
    }
}

/// Why a success cannot be believed. A supplier has to answer for every claimed room and for no other.
fn broken_promise(result: &RoomsCancelResult, refunds: &[RoomRefund], is_last: bool) -> Option<String> {
    if !result.total.cancelled {
        return Some("the supplier did not report the rooms cancelled".to_owned());
    }
    for (at, room) in result.rooms.iter().enumerate() {
        let index = room.room_index;
        if !refunds.iter().any(|refund| refund.room_index == index as i64) {
            return Some(format!("the supplier answered for unclaimed room {index}"));
        }
        if result.rooms[..at].iter().any(|earlier| earlier.room_index == index) {
            return Some(format!("the supplier answered room {index} twice"));
        }
        if !room.result.cancelled {
            return Some(format!("room {index} is not cancelled"));
        }
    }
    let is_answered = |index: i64| result.rooms.iter().any(|room| room.room_index as i64 == index);
    if let Some(missing) = refunds.iter().find(|refund| !is_answered(refund.room_index)) {
        return Some(format!("the supplier gave no outcome for room {}", missing.room_index));
    }
    if result.booking_cancelled && !is_last {
        return Some("the supplier shows the booking cancelled while live rooms remain".to_owned());
    }
    None
}

fn cancelled(result: &RoomsCancelResult, refunds: &[RoomRefund]) -> Vec<Outcome> {
    let mut outcomes = outcomes(refunds, |_| None);
    for outcome in &mut outcomes {
        let room = result
            .rooms
            .iter()
            .find(|room| room.room_index as i64 == outcome.room_index);
        let room = room.expect("the answer names every claimed room");
        outcome.supplier_currency.clone_from(&room.result.currency);
        if room.already_cancelled {
            // Its money belongs to the cancellation of then, which we never heard of.
            outcome.note = "already cancelled at the supplier before this request".to_owned();
            tracing::warn!(
                room_index = outcome.room_index,
                "a room was cancelled at its supplier before"
            );
        } else {
            outcome.supplier_refund = room.result.refund_amount;
            outcome.supplier_penalty = room.result.penalty_amount;
        }
    }
    outcomes
}

/// Only the rooms the supplier shows as cancelled count as that. One that was read back live can still go:
/// its cancellation was perhaps sent and is on its way. And when a room is gone that nobody named, or the
/// lists do not fit the claim, no part of the answer is believed.
fn incomplete(partial: &PartialCancel, refunds: &[RoomRefund]) -> Vec<Outcome> {
    let detail = partial.rooms();
    let has = |rooms: &[usize], index: i64| rooms.iter().any(|room| *room as i64 == index);
    let is_claimed = |room: &&usize| refunds.iter().any(|refund| refund.room_index == **room as i64);
    let mut listed = partial
        .cancelled
        .iter()
        .chain(&partial.not_cancelled)
        .chain(&partial.unknown);
    let fits = listed.all(|room| is_claimed(&room));
    let is_mixed = !refunds.iter().all(|refund| has(&partial.cancelled, refund.room_index));
    outcomes(refunds, |index| {
        if !partial.unexpected.is_empty() {
            let rooms: Vec<String> = partial.unexpected.iter().map(usize::to_string).collect();
            let rooms = rooms.join(" ");
            return Some(format!(
                "unexpected rooms [{rooms}] cancelled at the supplier ({detail})"
            ));
        }
        if has(&partial.cancelled, index) {
            let is_believed = fits && is_mixed;
            return (!is_believed).then(|| format!("partial cancellation answer cannot be classified ({detail})"));
        }
        if has(&partial.not_cancelled, index) {
            return Some(format!("supplier read back live: not cancelled ({detail})"));
        }
        Some(format!("outcome unknown ({detail})"))
    })
}

/// One outcome for every claimed room. A room with a problem is unknown.
fn outcomes(refunds: &[RoomRefund], problem: impl Fn(i64) -> Option<String>) -> Vec<Outcome> {
    let outcomes = refunds.iter().map(|room| {
        let problem = problem(room.room_index);
        Outcome {
            room_index: room.room_index,
            is_unknown: problem.is_some(),
            sale: room.sale,
            refund: room.refund,
            penalty: room.penalty,
            supplier_refund: None,
            supplier_penalty: None,
            supplier_currency: String::new(),
            note: problem.unwrap_or_default(),
        }
    });
    outcomes.collect()
}

/// What the supplier gives back for all rooms together. One room without an amount makes the sum unknown.
fn supplier_refund(outcomes: &[Outcome]) -> Option<SupplierRefund> {
    let amount = outcomes
        .iter()
        .map(|outcome| outcome.supplier_refund)
        .sum::<Option<f64>>()?;
    let currency = outcomes.iter().map(|outcome| &outcome.supplier_currency);
    let currency = currency.into_iter().find(|currency| !currency.is_empty());
    Some(SupplierRefund {
        amount,
        currency: currency.cloned().unwrap_or_default(),
    })
}

/// Gives claimed rooms back. Rooms that stay claimed by mistake wait for an operator.
async fn give_back(booking: &Booking, claim_id: &str, note: &str) {
    let released = db::transaction(async |tx| room_cancellations::release(tx, booking, claim_id, note).await);
    if let Err(error) = released.await {
        tracing::error!(%error, itinerary_id = booking.itinerary_id, "rooms were not given back; nobody can cancel them");
    }
}

/// Names the rooms in the audit trail next to the supplier's booking id.
fn reference_of(line: &Line, rooms: &[i64]) -> String {
    let rooms: Vec<String> = rooms.iter().map(i64::to_string).collect();
    format!("{}#rooms={}", line.reference_id, rooms.join(","))
}

fn no_such_room() -> ApiError {
    invalid(
        "room_indexes",
        "room_indexes does not name rooms of this booking that can be cancelled",
    )
}

fn in_progress() -> ApiError {
    overtaken("a cancellation of this booking is already in progress; it will be settled before another can start")
}

fn not_allowed() -> ApiError {
    let message = "the hotel does not allow cancelling only some rooms of this booking; nothing was changed. The whole \
                   booking can still be cancelled.";
    refused(Code::RuleViolation, message, "partial_cancellation_not_allowed")
}

/// Tells the client room by room what is known.
fn unknown(outcomes: &[Outcome]) -> ApiError {
    let rooms = outcomes.iter().map(|outcome| {
        let word = if outcome.is_unknown { "unknown" } else { "cancelled" };
        serde_json::json!({ "outcome": word, "room_index": outcome.room_index })
    });
    let rooms: Vec<_> = rooms.collect();
    may_be_cancelled(ApiError::internal()).with_detail("rooms", &rooms)
}

#[cfg(test)]
mod tests {
    use abeds_db::booking_room::BookingRoom;
    use abeds_supplier::{CancelResult, RoomCancelOutcome};

    use super::*;

    fn taken(room_index: i64, status: &str) -> TakenRoom {
        TakenRoom {
            room_index,
            status: status.to_owned(),
            sale: 100.0,
        }
    }

    fn refunds() -> Vec<RoomRefund> {
        let refund = |room_index| RoomRefund {
            room_index,
            sale: 100.0,
            refund: 100.0,
            penalty: 0.0,
            deadline: String::new(),
        };
        vec![refund(0), refund(2)]
    }

    fn result(is_cancelled: bool) -> CancelResult {
        CancelResult {
            cancelled: is_cancelled,
            refund_amount: Some(80.0),
            penalty_amount: Some(0.0),
            currency: "USD".to_owned(),
        }
    }

    fn answer(rooms: &[(usize, bool)]) -> RoomsCancelResult {
        let outcome = |&(room_index, is_cancelled): &(usize, bool)| RoomCancelOutcome {
            room_index,
            already_cancelled: false,
            result: result(is_cancelled),
        };
        RoomsCancelResult {
            total: result(true),
            booking_cancelled: false,
            rooms: rooms.iter().map(outcome).collect(),
        }
    }

    #[test]
    fn the_order_in_which_rooms_are_stored_does_not_matter() {
        let room = |room_index| BookingRoom {
            room_index,
            ..Default::default()
        };
        let booking = Booking {
            rooms: vec![room(2), room(0), room(1)],
            ..Default::default()
        };

        assert_eq!(left(&booking, Some(vec![0, 1, 2]), &[]).unwrap(), None);
        let taken = [taken(1, "cancelled")];
        assert!(completes(&booking, &[0, 2], &taken));
        assert_eq!(left(&booking, None, &taken).unwrap(), Some(vec![0, 2]));
    }

    #[test]
    fn a_supplier_is_believed_when_it_answers_for_exactly_the_claimed_rooms() {
        let problem = |rooms: &[(usize, bool)]| broken_promise(&answer(rooms), &refunds(), false);

        assert_eq!(problem(&[(2, true), (0, true)]), None);
        for (rooms, expected) in [
            (
                &[(0, true), (1, true), (2, true)][..],
                "the supplier answered for unclaimed room 1",
            ),
            (&[(0, true), (0, true)], "the supplier answered room 0 twice"),
            (&[(0, true), (2, false)], "room 2 is not cancelled"),
            (&[(0, true)], "the supplier gave no outcome for room 2"),
        ] {
            assert_eq!(problem(rooms).as_deref(), Some(expected));
        }
    }

    /// A supplier that failed and yet lists every room as cancelled contradicts itself.
    #[test]
    fn an_incomplete_answer_with_every_room_cancelled_is_not_believed() {
        let unknown = |cancelled: &[usize], not_cancelled: &[usize]| {
            let partial = PartialCancel {
                cancelled: cancelled.to_vec(),
                not_cancelled: not_cancelled.to_vec(),
                ..Default::default()
            };
            let outcomes = incomplete(&partial, &refunds());
            outcomes.iter().map(|outcome| outcome.is_unknown).collect::<Vec<_>>()
        };

        assert_eq!(unknown(&[0], &[2]), [false, true]);
        assert_eq!(unknown(&[0, 2], &[]), [true, true]);
        assert_eq!(unknown(&[0], &[1]), [true, true]);
    }
}
