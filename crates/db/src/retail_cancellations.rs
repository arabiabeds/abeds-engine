//! Cancelling what an agency booked: who holds the booking meanwhile, and what is written when it is over.
//!
//! ```text
//! confirmed | on_request ──claim──> cancelling ──end──> cancelled | the status it had, while rooms are left
//!            <──release──────────────┘      │
//!                                         park            nobody knows whether the supplier did it
//!                                           └─────────> cancel_review ──claim──> cancelling
//! ```
//!
//! The claim keeps everybody else from the booking's money. So a booking is read under its claim, and only what was
//! read there is written. A booking that stays `cancelling` was cancelled at the supplier and its refund could not be
//! written: it is never refunded a second time by itself.
//!
//! What comes back is a negative amount in the ledger, one row for every level of the chain. What the cards got back is a
//! positive one: that much of the booking is not paid any more.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};

use abeds_foundation::json;

use crate::Money;
use crate::retail_bookings::{self, CANCELLED, RetailBooking, Room};

pub const CANCELLING: &str = "cancelling";
/// Also the status of a room while nobody knows what became of it.
pub const CANCEL_REVIEW: &str = "cancel_review";

/// What one level of the chain gets back, in its credit currency.
#[derive(Clone, Debug, PartialEq)]
pub struct Refund {
    pub agency_id: i64,
    pub amount: f64,
    /// The part of the card payment that went back to the cards.
    pub card: f64,
    pub currency: String,
}

/// Takes a booking that has one of the statuses `from`. `None` when it has none of them, because somebody else was
/// faster. The booking comes as it was the moment before, with the status that [`release`] puts back.
pub async fn claim(tx: &mut Transaction<'_>, id: i64, from: &[&str]) -> Result<Option<RetailBooking>> {
    let status = db::query!(
        tx,
        "SELECT status FROM own_portal.retail_bookings WHERE id = {id} FOR UPDATE"
    );
    let status = status.scalar::<String>().await?;
    if !status.is_some_and(|status| from.contains(&&*status)) {
        return Ok(None);
    }
    let booking = retail_bookings::find(id).await?;
    db::query!(
        tx,
        "UPDATE own_portal.retail_bookings SET status = {CANCELLING}, updated_at = now() WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(booking)
}

/// Takes a booking over whose cancellation nobody has touched for three minutes, because the process that did it is gone.
/// `None` while it is still at it. Only whoever can tell what the cards got back already may go on with such a booking.
pub async fn take_over(id: i64) -> Result<Option<RetailBooking>> {
    let taken = db::query!(
        "UPDATE own_portal.retail_bookings SET updated_at = now()
         WHERE id = {id} AND status = {CANCELLING} AND updated_at < now() - interval '3 minutes'"
    );
    match taken.update().await? {
        0 => Ok(None),
        _ => retail_bookings::find(id).await,
    }
}

/// Gives a claimed booking back: nothing of it was cancelled.
pub async fn release(id: i64, status: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.retail_bookings SET status = {status}, updated_at = now()
         WHERE id = {id} AND status = {CANCELLING}"
    )
    .update()
    .await?;
    Ok(())
}

/// Leaves a claimed booking to our operators. `rooms` are those whose cancellation was asked for at `asked_at`, none
/// when the whole booking was meant. A room that is cancelled already stays so.
pub async fn park(tx: &mut Transaction<'_>, id: i64, reason: &str, rooms: &[i64], asked_at: Timestamp) -> Result<bool> {
    let updated = db::query!(
        tx,
        "UPDATE own_portal.retail_bookings SET status = {CANCEL_REVIEW}, review_reason = {reason}, updated_at = now()
         WHERE id = {id} AND status = {CANCELLING}"
    );
    if updated.update().await? == 0 {
        return Ok(false);
    }
    if rooms.is_empty() {
        return Ok(true);
    }
    let booking = retail_bookings::find(id).await?;
    let mut all = booking.map(|booking| booking.rooms).unwrap_or_default();
    for room in &mut all {
        if room.status.is_empty() && rooms.contains(&room.room_index) {
            CANCEL_REVIEW.clone_into(&mut room.status);
            room.review_requested_at = Some(asked_at);
        }
    }
    let all = json::to_raw(&all)?.get().to_owned();
    db::query!(
        tx,
        "UPDATE own_portal.retail_bookings SET rooms = {all}::text::jsonb WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(true)
}

/// Ends a claimed booking that was cancelled as a whole. `supplier_refund` is what the supplier gives us back, `None`
/// when it did not say. `false` when the booking is not claimed any more, and then nothing is written.
pub async fn end(
    tx: &mut Transaction<'_>,
    id: i64,
    actor: &str,
    supplier_refund: Option<f64>,
    agency_refund: f64,
    refunds: &[Refund],
) -> Result<bool> {
    let (supplier_refund, agency_refund) = (supplier_refund.map(Money), Money(agency_refund));
    let updated = db::query!(
        tx,
        "UPDATE own_portal.retail_bookings
         SET status = {CANCELLED}, cancelled_at = now(), cancelled_by = {actor},
             supplier_refund = {supplier_refund}::numeric, agency_refund = {agency_refund}::numeric, updated_at = now()
         WHERE id = {id} AND status = {CANCELLING}"
    );
    if updated.update().await? == 0 {
        return Ok(false);
    }
    write_refunds(tx, id, actor, refunds, "").await?;
    Ok(true)
}

/// Rooms that were cancelled, or whose review is over.
#[derive(Clone, Copy, Debug)]
pub struct EndedRooms<'a> {
    pub id: i64,
    pub actor: &'a str,
    /// Where the booking goes: `cancelled` once no room is left.
    pub status: &'a str,
    /// All rooms of the booking as they are now.
    pub rooms: &'a [Room],
    /// Those that were cancelled this time. Without any no amount changes.
    pub cancelled: &'a [i64],
    /// For these rooms only. The amounts of a booking add up over its cancellations.
    pub agency_refund: f64,
    pub supplier_refund: Option<f64>,
    pub refunds: &'a [Refund],
}

/// Writes down what became of some rooms of a claimed booking. `false` when it is not claimed any more, and then nothing
/// is written.
///
/// Once the supplier's refund of a room is unknown, that of the booking stays unknown: a part of it would read as all.
pub async fn end_rooms(tx: &mut Transaction<'_>, ended: &EndedRooms<'_>) -> Result<bool> {
    let EndedRooms { id, actor, status, .. } = *ended;
    let rooms = json::to_raw(&ended.rooms)?.get().to_owned();
    let updated = db::query!(
        tx,
        "UPDATE own_portal.retail_bookings
         SET status = {status}, rooms = {rooms}::text::jsonb, review_reason = NULL, updated_at = now()
         WHERE id = {id} AND status = {CANCELLING}"
    );
    if updated.update().await? == 0 {
        return Ok(false);
    }
    if ended.cancelled.is_empty() {
        return Ok(true);
    }
    let (agency, supplier) = (Money(ended.agency_refund), ended.supplier_refund.map(Money));
    let is_over = status == CANCELLED;
    // Every right-hand side is the row as it was before this statement.
    db::query!(
        tx,
        "UPDATE own_portal.retail_bookings
         SET cancelled_at = CASE WHEN {is_over} THEN now() ELSE cancelled_at END,
             cancelled_by = CASE WHEN {is_over} THEN {actor} ELSE cancelled_by END,
             agency_refund = coalesce(agency_refund, 0) + {agency}::numeric,
             supplier_refund = CASE WHEN agency_refund IS NOT NULL AND supplier_refund IS NULL THEN NULL
                                    ELSE coalesce(supplier_refund, 0) + {supplier}::numeric END
         WHERE id = {id}"
    )
    .update()
    .await?;
    write_refunds(tx, id, actor, ended.refunds, &named(ended.cancelled)).await?;
    Ok(true)
}

async fn write_refunds(tx: &mut Transaction<'_>, id: i64, actor: &str, refunds: &[Refund], rooms: &str) -> Result<()> {
    let given_back = refunds
        .iter()
        .map(|refund| (refund, "cancel_refund", -refund.amount, "cancellation refund"));
    let to_the_cards = refunds
        .iter()
        .map(|refund| (refund, "card_refund", refund.card, "refunded to the card"));
    for (refund, kind, amount, note) in given_back.chain(to_the_cards) {
        if amount == 0.0 {
            continue;
        }
        let Refund {
            agency_id, currency, ..
        } = refund;
        let (amount, note) = (Money(amount), format!("{note}{rooms}"));
        db::query!(
            tx,
            "INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by)
             VALUES ({agency_id}, {id}, {kind}, {amount}, {currency}, {note}, {actor})"
        )
        .insert()
        .await?;
    }
    Ok(())
}

/// Rooms the way people count them, for a note: `, room 2` or `, rooms 1, 3`.
fn named(rooms: &[i64]) -> String {
    let numbers: Vec<String> = rooms.iter().map(|room| (room + 1).to_string()).collect();
    match numbers.as_slice() {
        [one] => format!(", room {one}"),
        many => format!(", rooms {}", many.join(", ")),
    }
}

/// The bookings with a room under review. A booking that is under review as a whole has none: an operator settles it by
/// hand.
pub async fn with_rooms_in_review() -> Result<Vec<i64>> {
    db::table("own_portal.retail_bookings")
        .filter(db::raw!(
            r#"status = {CANCEL_REVIEW} AND rooms @> '[{{"status": "cancel_review"}}]'"#
        ))
        .oldest("id")
        .pluck("id")
        .await
}

/// An agency's booking next to what became of it at the platform, where our operators can cancel without the agency.
#[derive(Clone, Debug, db::FromRow)]
pub struct PlatformSide {
    pub id: i64,
    pub agency_id: i64,
    /// Of the agency's booking.
    pub status: String,
    /// Of the platform's.
    pub platform_status: String,
    /// A line is being cancelled, so the end of the platform's booking is not known yet.
    pub is_claimed: bool,
    pub cancelled_at: Timestamp,
    /// `None` when a cancelled line has no amount, or when the amounts are in several currencies.
    pub supplier_refund: Option<f64>,
    pub supplier_currency: String,
}

/// The agency's booking behind an itinerary, or `None` when it belongs to no agency. The platform's booking has to be the
/// one its own agency made.
pub async fn platform_side(itinerary_id: &str) -> Result<Option<PlatformSide>> {
    db::query!(
        "SELECT ours.id, ours.agency_id, ours.status, p.status AS platform_status,
                coalesce(lines.is_claimed, FALSE) AS is_claimed,
                coalesce(lines.cancelled_at, p.updated_at, ours.updated_at) AS cancelled_at,
                CASE WHEN lines.is_complete THEN lines.refund END AS supplier_refund,
                coalesce(lines.currency, '') AS supplier_currency
         FROM own_portal.bookings p
         JOIN own_portal.retail_bookings ours
           ON ours.itinerary_id = p.itinerary_id AND p.client_id = 'retail:agency:' || ours.agency_id::text
         LEFT JOIN LATERAL (
             SELECT max(line.cancelled_at) AS cancelled_at, bool_or(line.cancellation_claim_id IS NOT NULL) AS is_claimed,
                    count(*) FILTER (WHERE line.status = 'CANCELLED' AND line.supplier_reference_context IS NOT NULL
                                       AND line.supplier_refund IS NULL) = 0
                        AND count(DISTINCT line.supplier_refund_currency)
                            FILTER (WHERE line.supplier_refund IS NOT NULL) = 1 AS is_complete,
                    (sum(line.supplier_refund) FILTER (WHERE line.status = 'CANCELLED'))::float8 AS refund,
                    max(line.supplier_refund_currency) FILTER (WHERE line.supplier_refund IS NOT NULL) AS currency
             FROM own_portal.booking_lines line WHERE line.booking_id = p.booking_id
         ) lines ON TRUE
         WHERE p.itinerary_id = {itinerary_id}
         ORDER BY ours.id DESC LIMIT 1"
    )
    .select_one_as()
    .await
}
