//! `own_portal.booking_room_cancellations`: the rooms of a booking that were cancelled one by one, or are
//! about to be.
//!
//! ```text
//! claim    -> claimed      before the supplier is told anything
//! complete -> cancelled    the supplier cancelled the room
//!          -> unknown      nobody knows; the line stays claimed until an operator settles the room, in
//!                          [`room_settlements`](crate::room_settlements)
//! release  -> released     the supplier refused, the room can be tried again
//! ```
//!
//! Everything here locks the header first, then the rows of this table, then the line. A cancellation of
//! the whole booking locks header and line in the same order.
//!
//! A cancelled room is also marked in the rooms of the booking, which is where a client reads it. The rows
//! here say who asked for it, and what the supplier answered.

use std::collections::BTreeMap;

use abeds_foundation::json;
use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;
use crate::bookings::{self, Booking};
use crate::cancellations::{self, SupplierFigures};

/// A room that is cancelled or claimed. Nobody else can cancel it.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct TakenRoom {
    pub room_index: i64,
    /// `cancelled`. Otherwise its cancellation is under way, or nobody knows what became of it.
    pub status: String,
    /// The room's part of the total, 0 while it is not known.
    pub sale: f64,
}

impl TakenRoom {
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.status == "cancelled"
    }
}

/// Who cancels which rooms.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub itinerary_id: &'a str,
    /// `None` for an operator.
    pub client_id: Option<&'a str>,
    pub line_id: i64,
    /// In ascending order.
    pub rooms: &'a [i64],
    /// Names this claim, and only this one.
    pub claim_id: &'a str,
    /// `partner` for an API key, `backoffice` for the portal.
    pub channel: &'a str,
    pub requested_by: &'a str,
    pub reason: &'a str,
    pub session_id: Option<&'a str>,
}

/// Claimed rooms, with the booking as it was under the lock.
#[derive(Clone, Debug)]
pub struct Claim {
    pub booking: Booking,
    /// What the rooms that were cancelled before were sold for.
    pub gone: f64,
    /// No room stays live after these.
    pub is_last: bool,
}

/// Why nothing was claimed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Neither the booking nor a line that could be claimed.
    NotFound,
    /// The booking is cancelled, or it never came about.
    NotActive,
    NoSuchRoom,
    AlreadyCancelled(Vec<i64>),
    /// Another cancellation has the line or one of the rooms.
    InProgress,
}

/// What became of one claimed room.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub room_index: i64,
    pub is_unknown: bool,
    /// The room's part of the total. `refund` and `penalty` add up to it, in the currency of the booking.
    pub sale: f64,
    pub refund: f64,
    pub penalty: f64,
    pub supplier_refund: Option<f64>,
    pub supplier_penalty: Option<f64>,
    pub supplier_currency: String,
    /// For the operator who has to settle the room. Empty when there is nothing to say.
    pub note: String,
}

/// The rooms of a booking that are taken, by their index.
pub async fn taken(booking_id: &str) -> Result<Vec<TakenRoom>> {
    db::query!(
        "SELECT room_index::bigint AS room_index, status, coalesce(sale_amount, 0)::float8 AS sale
         FROM own_portal.booking_room_cancellations
         WHERE booking_id = {booking_id} AND status IN ('claimed', 'cancelled', 'unknown')
         ORDER BY room_index"
    )
    .select_as()
    .await
}

/// The last thing that was tried with a room. `status` is `cancelled`, `released` when nothing came of it, or else it is
/// not over: `claimed` or `unknown`.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct LastAttempt {
    pub room_index: i64,
    pub status: String,
    /// What the client gets back and is charged, in the currency of the booking.
    pub refund: Option<f64>,
    pub penalty: Option<f64>,
    pub supplier_refund: Option<f64>,
    pub supplier_currency: String,
    /// Whether one of our operators asked for it, and not the client.
    pub is_ours: bool,
    pub asked_at: Timestamp,
}

/// The last attempt for every room somebody ever tried to cancel, for a booking of the client. Empty for the booking of
/// another client.
pub async fn last_attempts(client_id: &str, itinerary_id: &str) -> Result<Vec<LastAttempt>> {
    db::query!(
        "SELECT DISTINCT ON (r.room_index) r.room_index::bigint AS room_index, r.status,
                r.partner_refund::float8 AS refund, r.partner_penalty::float8 AS penalty,
                r.supplier_refund::float8 AS supplier_refund, coalesce(r.supplier_currency, '') AS supplier_currency,
                r.channel = 'backoffice' AND r.requested_by <> '' AS is_ours, r.created_at AS asked_at
         FROM own_portal.booking_room_cancellations r
         JOIN own_portal.bookings b ON b.booking_id = r.booking_id
         WHERE b.itinerary_id = {itinerary_id} AND b.client_id = {client_id}
         ORDER BY r.room_index, r.created_at DESC, r.id DESC"
    )
    .select_as()
    .await
}

/// Takes the rooms and their line for one cancellation. After a refusal nothing is written.
pub async fn claim(tx: &mut Transaction<'_>, request: &Request<'_>) -> Result<std::result::Result<Claim, Refusal>> {
    let Request {
        itinerary_id,
        client_id,
        line_id,
        rooms,
        claim_id,
        channel,
        requested_by,
        reason,
        session_id,
    } = *request;
    let Some(booking) = bookings::lock(tx, itinerary_id, client_id).await? else {
        return Ok(Err(Refusal::NotFound));
    };
    if ["CANCELLED", "BOOKING", "FAILED"].contains(&&*booking.status.to_uppercase()) {
        return Ok(Err(Refusal::NotActive));
    }
    let has_room = |index: &i64| booking.rooms.iter().any(|room| room.room_index == *index);
    if rooms.is_empty() || !rooms.iter().all(has_room) {
        return Ok(Err(Refusal::NoSuchRoom));
    }

    // Under the lock of the header nobody adds a row, so this needs no lock of its own.
    let booking_id = &booking.booking_id;
    let taken = taken(booking_id).await?;
    let asked = |room: &&TakenRoom| rooms.contains(&room.room_index);
    let (cancelled, busy): (Vec<_>, Vec<_>) = taken.iter().partition(|room| room.is_cancelled());
    let already: Vec<i64> = cancelled
        .iter()
        .filter(|room| asked(room))
        .map(|room| room.room_index)
        .collect();
    if !already.is_empty() {
        return Ok(Err(Refusal::AlreadyCancelled(already)));
    }
    if busy.iter().any(asked) {
        return Ok(Err(Refusal::InProgress));
    }

    // Locked before it is judged. A cancellation of the whole booking takes and gives back a line without the
    // lock of the header, so a line that was held a moment ago can be free at the next look.
    let is_held = db::query!(
        tx,
        "SELECT cancellation_claim_id IS NOT NULL FROM own_portal.booking_lines
         WHERE id = {line_id} AND booking_id = {booking_id} AND is_active AND status <> 'CANCELLED'
           AND supplier_reference_context IS NOT NULL AND supplier_reference_context_key_version > 0
         FOR UPDATE"
    );
    match is_held.scalar::<bool>().await? {
        None => return Ok(Err(Refusal::NotFound)),
        Some(true) => return Ok(Err(Refusal::InProgress)),
        Some(false) => {}
    }
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET cancellation_claim_id = {claim_id}, cancellation_claimed_at = now()
         WHERE id = {line_id}"
    )
    .update()
    .await?;
    db::query!(
        tx,
        "INSERT INTO own_portal.booking_room_cancellations
             (booking_id, itinerary_id, line_id, room_index, status, claim_id, channel, requested_by, reason,
              session_id)
         SELECT {booking_id}, {itinerary_id}, {line_id}, room_index, 'claimed', {claim_id}, {channel},
             {requested_by}, nullif({reason}, ''), nullif({session_id}, '')
         FROM unnest(ARRAY[{...rooms}]::bigint[]) AS room_index"
    )
    .insert()
    .await?;

    let is_gone = |index: i64| rooms.contains(&index) || cancelled.iter().any(|room| room.room_index == index);
    let is_last = booking.rooms.iter().all(|room| is_gone(room.room_index));
    let gone = cancelled.iter().fold(0.0, |sum, room| sum + room.sale);
    Ok(Ok(Claim { booking, gone, is_last }))
}

/// Gives the rooms and the line back: nothing was cancelled. The rows stay as a record of the attempt.
pub async fn release(tx: &mut Transaction<'_>, booking: &Booking, claim_id: &str, note: &str) -> Result<()> {
    let (line_id, _) = lock_claim(tx, booking, claim_id).await?;
    let booking_id = &booking.booking_id;
    db::query!(
        tx,
        "UPDATE own_portal.booking_room_cancellations
         SET status = 'released', error_message = nullif({note}, ''), updated_at = now()
         WHERE booking_id = {booking_id} AND claim_id = {claim_id} AND status = 'claimed'"
    )
    .update()
    .await?;
    cancellations::release(tx, &[line_id], claim_id).await
}

/// Writes down what became of every room of a claim. It works once for a claim, so no room is refunded
/// twice.
///
/// With the last room the booking ends like one that was cancelled as a whole: the line, the header, and
/// what the client gets back for all rooms together. While a room is unknown the line stays claimed, and
/// nothing else of the booking can be cancelled.
///
/// Returns the booking as it was before.
pub async fn complete(
    tx: &mut Transaction<'_>,
    booking: &Booking,
    claim_id: &str,
    outcomes: &[Outcome],
    now: Timestamp,
) -> Result<Booking> {
    let (line_id, before) = lock_claim(tx, booking, claim_id).await?;
    for outcome in outcomes {
        write_outcome(tx, booking, claim_id, outcome).await?;
    }
    check_shares(tx, booking).await?;
    mark_rooms(tx, booking, outcomes, now).await?;
    if outcomes.iter().any(|outcome| outcome.is_unknown) {
        return Ok(before);
    }
    end_line(tx, booking, line_id, claim_id).await?;
    Ok(before)
}

/// Lets go of the line, once no room of the claim is open any more. With the last room gone, the whole booking ends, and
/// this gives `true`.
pub(crate) async fn end_line(
    tx: &mut Transaction<'_>,
    booking: &Booking,
    line_id: i64,
    claim_id: &str,
) -> Result<bool> {
    let taken = taken(&booking.booking_id).await?;
    let is_cancelled = |index| taken.iter().any(|room| room.is_cancelled() && room.room_index == index);
    if booking.rooms.iter().all(|room| is_cancelled(room.room_index)) {
        cancel_last(tx, booking, line_id, claim_id).await?;
        return Ok(true);
    }
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET cancellation_claim_id = NULL, cancellation_claimed_at = NULL, updated_at = now()
         WHERE id = {line_id} AND cancellation_claim_id = {claim_id}"
    )
    .update()
    .await?;
    Ok(false)
}

/// Locks what a claim holds. Returns its line and the booking. It fails when the claim has ended already.
async fn lock_claim(tx: &mut Transaction<'_>, booking: &Booking, claim_id: &str) -> Result<(i64, Booking)> {
    let gone = || laravel::Error::msg("the claim of a room cancellation is not held any more");
    let before = bookings::lock(tx, &booking.itinerary_id, None)
        .await?
        .ok_or_else(gone)?;
    let booking_id = &booking.booking_id;
    let line_id = db::query!(
        tx,
        "SELECT l.id FROM own_portal.booking_lines l
         WHERE l.booking_id = {booking_id} AND l.cancellation_claim_id = {claim_id}
           AND EXISTS (SELECT 1 FROM own_portal.booking_room_cancellations c
                       WHERE c.booking_id = {booking_id} AND c.claim_id = {claim_id} AND c.line_id = l.id
                         AND c.status = 'claimed')
         FOR UPDATE OF l"
    )
    .scalar::<i64>()
    .await?;
    Ok((line_id.ok_or_else(gone)?, before))
}

async fn write_outcome(tx: &mut Transaction<'_>, booking: &Booking, claim_id: &str, outcome: &Outcome) -> Result<()> {
    let Outcome {
        room_index,
        is_unknown,
        supplier_currency,
        note,
        ..
    } = outcome;
    let status = if *is_unknown { "unknown" } else { "cancelled" };
    let [sale, refund, penalty] = [outcome.sale, outcome.refund, outcome.penalty].map(Money);
    let [supplier_refund, supplier_penalty] =
        [outcome.supplier_refund, outcome.supplier_penalty].map(|amount| amount.map(Money));
    let (booking_id, currency) = (&booking.booking_id, &booking.currency);
    let updated = db::query!(
        tx,
        "UPDATE own_portal.booking_room_cancellations c
         SET status = {status}, sale_amount = {sale},
             sale_usd = CASE WHEN b.total_amount > 0
                             THEN {sale}::numeric * coalesce(b.sale_usd, b.total_amount) / b.total_amount
                             ELSE 0 END,
             partner_refund = {refund}, partner_penalty = {penalty}, currency = {currency},
             supplier_refund = {supplier_refund}, supplier_penalty = {supplier_penalty},
             supplier_currency = nullif({supplier_currency}, ''), error_message = nullif({note}, ''),
             updated_at = now()
         FROM own_portal.bookings b
         WHERE b.booking_id = c.booking_id AND c.booking_id = {booking_id} AND c.claim_id = {claim_id}
           AND c.room_index = {room_index} AND c.status = 'claimed'"
    )
    .update()
    .await?;
    if updated == 0 {
        return Err(laravel::Error::msg(format!(
            "room {room_index} is not claimed any more"
        )));
    }
    Ok(())
}

/// The rooms together must not be refunded or charged more than the booking cost. A room nobody knows
/// about counts, because it can still turn out to be cancelled.
pub(crate) async fn check_shares(tx: &mut Transaction<'_>, booking: &Booking) -> Result<()> {
    let booking_id = &booking.booking_id;
    let total = Money(booking.total);
    let is_over = db::query!(
        tx,
        "SELECT coalesce(sum(sale_amount), 0) > {total}::numeric + 0.005
         FROM own_portal.booking_room_cancellations
         WHERE booking_id = {booking_id} AND status IN ('cancelled', 'unknown')"
    )
    .scalar::<bool>()
    .await?;
    if is_over == Some(true) {
        return Err(laravel::Error::msg(
            "the cancelled rooms would exceed the total of their booking",
        ));
    }
    Ok(())
}

/// Marks the cancelled rooms where a client reads them. The document is changed in place, so that a field
/// this service does not know survives.
pub(crate) async fn mark_rooms(
    tx: &mut Transaction<'_>,
    booking: &Booking,
    outcomes: &[Outcome],
    now: Timestamp,
) -> Result<()> {
    #[derive(Serialize)]
    struct Mark {
        status: &'static str,
        cancelled_at: String,
        refund_amount: f64,
        penalty_amount: f64,
    }
    let cancelled = outcomes.iter().filter(|outcome| !outcome.is_unknown);
    let marks = cancelled.map(|outcome| {
        let mark = Mark {
            status: "CANCELLED",
            cancelled_at: json::rfc3339(now),
            refund_amount: outcome.refund,
            penalty_amount: outcome.penalty,
        };
        (outcome.room_index.to_string(), mark)
    });
    let marks: BTreeMap<_, _> = marks.collect();
    if marks.is_empty() {
        return Ok(());
    }
    let marks = json::to_raw(&marks)?.get().to_owned();
    let booking_id = &booking.booking_id;
    db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET rooms = (SELECT jsonb_agg(room || coalesce({marks}::text::jsonb -> (room->>'room_index'), '{{}}')
                                       ORDER BY place)
                      FROM jsonb_array_elements(rooms) WITH ORDINALITY AS r(room, place)),
             updated_at = now()
         WHERE booking_id = {booking_id}"
    )
    .update()
    .await?;
    Ok(())
}

async fn cancel_last(tx: &mut Transaction<'_>, booking: &Booking, line_id: i64, claim_id: &str) -> Result<()> {
    /// Sums that are `None` as soon as one room lacks the figure, or when the currencies differ.
    #[derive(db::FromRow)]
    struct Sums {
        refund: Option<f64>,
        penalty: Option<f64>,
        currency: String,
    }
    let booking_id = &booking.booking_id;
    let sums: Option<Sums> = db::query!(
        tx,
        "SELECT CASE WHEN is_one_currency AND count(supplier_refund) = count(*) THEN sum(supplier_refund) END
                    ::float8 AS refund,
                CASE WHEN is_one_currency AND count(supplier_penalty) = count(*) THEN sum(supplier_penalty) END
                    ::float8 AS penalty,
                coalesce(min(supplier_currency), '') AS currency
         FROM own_portal.booking_room_cancellations,
              LATERAL (SELECT count(o.supplier_currency) = count(*) AND count(DISTINCT o.supplier_currency) = 1
                           AS is_one_currency
                       FROM own_portal.booking_room_cancellations o
                       WHERE o.booking_id = {booking_id} AND o.line_id = {line_id} AND o.status = 'cancelled') c
         WHERE booking_id = {booking_id} AND line_id = {line_id} AND status = 'cancelled'
         GROUP BY is_one_currency"
    )
    .select_one_as()
    .await?;
    let figures = match &sums {
        Some(sums) if sums.refund.is_some() || sums.penalty.is_some() => SupplierFigures {
            refund: sums.refund,
            penalty: sums.penalty,
            currency: &sums.currency,
        },
        _ => SupplierFigures::default(),
    };
    if !cancellations::cancel_line(tx, line_id, claim_id, figures).await? {
        return Err(laravel::Error::msg(
            "the line of a room cancellation is not claimed any more",
        ));
    }
    db::query!(
        tx,
        "UPDATE own_portal.bookings b
         SET cancel_refund_amount = coalesce(cancel_refund_amount, round(rooms.refund, 2)),
             cancel_penalty_amount = coalesce(cancel_penalty_amount, round(rooms.penalty, 2))
         FROM (SELECT coalesce(sum(partner_refund), 0) AS refund, coalesce(sum(partner_penalty), 0) AS penalty
               FROM own_portal.booking_room_cancellations
               WHERE booking_id = {booking_id} AND status = 'cancelled') rooms
         WHERE b.booking_id = {booking_id}
           AND NOT EXISTS (SELECT 1 FROM own_portal.booking_lines l
                           WHERE l.booking_id = b.booking_id AND l.is_active
                             AND l.supplier_reference_context IS NOT NULL)"
    )
    .update()
    .await?;
    cancellations::cancel_header(tx, booking_id).await
}
