//! The attempts in `own_portal.bookings` that nobody finished, next to those that [`creates`](crate::creates)
//! writes from beginning to end.
//!
//! | `status` | `supplier_check` | |
//! | --- | --- | --- |
//! | `BOOKING` | `confirming` | The supplier's answer was unknown, and the client was told to ask again. It can still become the booking |
//! | `BOOKING` | | The process that made it is gone, once it is older than any create |
//! | `FAILED` | `pending` | The client was told that there is no booking. The supplier may have one, which is then left to our operations |
//!
//! The supplier is asked for the first and the last kind. `supplier_check_next_at` says when, and it is also
//! the lease: whoever claims an attempt moves it ahead, so that another server leaves the attempt alone. When
//! the claimant dies the attempt comes due again by itself.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::Money;
use crate::attempts::{self, CreateAttempt};
use crate::creates::{self, Dispute, Outcome, StoredReference, clipped};
use crate::incidents;

/// An attempt the supplier has to be asked about.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Unsettled {
    pub booking_id: String,
    pub itinerary_id: String,
    pub organization_id: i64,
    pub supplier_code: String,
    /// `None` for the supplier's main account.
    pub account_id: Option<i64>,
    /// These two only while the attempt is open: a failed one has spent its hold.
    pub hold_id: Option<i64>,
    pub idempotency_key: Option<String>,
    pub session_id: Option<String>,
    pub created_at: Timestamp,
    /// When the create came back without an answer. `None` when it never came back.
    pub unknown_since: Option<Timestamp>,
    /// The supplier's booking id, and what else it is found by.
    pub reference_id: Option<String>,
    pub lookup_key: Option<String>,
    /// Empty when the supplier never answered.
    pub sealed_state: Vec<u8>,
    /// How often the supplier was asked already.
    pub lookups: i64,
}

/// An open attempt as our operators see it.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Confirming {
    /// Always `confirming`.
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_unknown_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_retrieve_at: Option<Timestamp>,
    /// How often the supplier was asked already.
    pub retrieves_made: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lookup_key: String,
}

/// `None` when nobody has to be asked about the booking.
pub async fn confirming(booking_id: &str) -> Result<Option<Confirming>> {
    db::query!(
        "SELECT supplier_check AS state, create_unknown_at, supplier_check_next_at AS next_retrieve_at,
             supplier_check_attempts::int AS retrieves_made, coalesce(supplier_lookup_key, '') AS lookup_key
         FROM own_portal.bookings
         WHERE booking_id = {booking_id} AND status = 'BOOKING' AND supplier_check = 'confirming'"
    )
    .select_one_as()
    .await
}

/// Claims attempts of one kind, those that are due the longest first. The kind is written into the statement
/// and not bound, or the partial indexes would not be used.
macro_rules! claim {
    ($status:literal, $check:literal) => {
        concat!(
            "WITH due AS (
                 SELECT booking_id FROM own_portal.bookings
                 WHERE status = '",
            $status,
            "' AND supplier_check = '",
            $check,
            "' AND (supplier_check_next_at IS NULL OR supplier_check_next_at <= now())
                 ORDER BY supplier_check_next_at NULLS FIRST
                 LIMIT $1
                 FOR UPDATE SKIP LOCKED
             ), claimed AS (
                 UPDATE own_portal.bookings b
                 SET supplier_check_next_at = now() + make_interval(secs => $2)
                 FROM due WHERE b.booking_id = due.booking_id
                 RETURNING b.*
             )
             SELECT b.booking_id, b.itinerary_id, coalesce(s.organization_id, 0) AS organization_id,
                 coalesce(b.supplier_code, '') AS supplier_code, nullif(l.supplier_account_id, 0) AS account_id,
                 CASE WHEN b.status = 'BOOKING' THEN b.create_hold_id END AS hold_id,
                 CASE WHEN b.status = 'BOOKING' THEN nullif(b.create_idempotency_key, '') END AS idempotency_key,
                 nullif(b.request_session_id, '') AS session_id, b.created_at,
                 b.create_unknown_at AS unknown_since, nullif(l.supplier_ref_id, '') AS reference_id,
                 nullif(b.supplier_lookup_key, '') AS lookup_key,
                 CASE WHEN l.supplier_reference_context_key_version > 0
                      THEN coalesce(l.supplier_reference_context, '') ELSE '' END AS sealed_state,
                 b.supplier_check_attempts::bigint AS lookups
             FROM claimed b
             LEFT JOIN own_portal.suppliers s ON s.id = b.supplier_id
             LEFT JOIN own_portal.booking_lines l ON l.booking_id = b.booking_id AND l.line_number = 1
             ORDER BY b.created_at, b.booking_id"
        )
    };
}

/// Attempts whose outcome is unknown and can still be a booking.
pub async fn claim_open(most: i64, lease_seconds: f64) -> Result<Vec<Unsettled>> {
    let claimed = db::default_connection()?.query(claim!("BOOKING", "confirming"));
    claimed.bind(most).bind(lease_seconds).select_as().await
}

/// Failed attempts that the supplier may have booked.
pub async fn claim_failed(most: i64, lease_seconds: f64) -> Result<Vec<Unsettled>> {
    let claimed = db::default_connection()?.query(claim!("FAILED", "pending"));
    claimed.bind(most).bind(lease_seconds).select_as().await
}

/// Notes that the supplier was asked, and how it answered.
pub async fn note_lookup(tx: &mut Transaction<'_>, attempt: &Unsettled, answer: &str) -> Result<()> {
    let lookup = CreateAttempt {
        hold_id: attempt.hold_id,
        booking_id: &attempt.booking_id,
        supplier_code: &attempt.supplier_code,
        operation: "retrieve",
        status: answer,
        reference: attempt.reference_id.as_deref(),
        idempotency_key: attempt.idempotency_key.as_deref(),
    };
    attempts::record(tx, &lookup).await
}

/// The supplier could not say enough about an open attempt. `false` when it is not open any more.
pub async fn ask_again(tx: &mut Transaction<'_>, booking_id: &str, at: Timestamp) -> Result<bool> {
    let updated = db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET supplier_check_next_at = {at}, supplier_check_attempts = supplier_check_attempts + 1,
             updated_at = now()
         WHERE booking_id = {booking_id} AND status = 'BOOKING' AND supplier_check = 'confirming'"
    )
    .update()
    .await?;
    Ok(updated > 0)
}

/// The prices an open attempt was made with.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct HeldPrices {
    pub currency: String,
    pub total: f64,
    pub searched_total: Option<f64>,
    pub supplier_total: Option<f64>,
    /// The supplier's last price before it was told to book.
    pub confirmed: f64,
    /// The most it could have been, when that was more than `total`.
    pub most: Option<f64>,
}

/// `None` when the hold is gone.
pub async fn prices_of(booking_id: &str) -> Result<Option<HeldPrices>> {
    db::query!(
        "SELECT coalesce(b.currency, '') AS currency, h.total_amount::float8 AS total,
             h.searched_total_amount::float8 AS searched_total, h.supplier_total_amount::float8 AS supplier_total,
             coalesce(nullif((l.price_change->>'book_revalidated')::float8, 0), l.supplier_amount::float8, 0)
                 AS confirmed,
             (l.price_change->>'ceiling')::float8 AS most
         FROM own_portal.bookings b
         JOIN own_portal.live_offer_holds h ON h.id = b.create_hold_id
         JOIN own_portal.booking_lines l ON l.booking_id = b.booking_id AND l.line_number = 1
         WHERE b.booking_id = {booking_id}"
    )
    .select_one_as()
    .await
}

/// What the supplier has for an open attempt.
#[derive(Clone, Debug)]
pub struct Found<'a> {
    /// `CONFIRMED` or `PENDING`.
    pub status: &'a str,
    /// The supplier's own word for that.
    pub supplier_status: &'a str,
    pub reference: StoredReference<'a>,
    pub hotel_confirmation_number: &'a str,
    /// What the supplier charges us.
    pub supplier_amount: f64,
    /// How the price went from the search to the booking.
    pub price_change: &'a str,
    pub dispute: Option<Dispute>,
}

/// Turns an open attempt into the booking, spends the hold and frees the reserved credit, because the booking
/// counts by itself from now on. `false`, and nothing is written, when the attempt or its hold is not what it
/// was.
pub async fn book(tx: &mut Transaction<'_>, attempt: &Unsettled, found: &Found<'_>) -> Result<bool> {
    let (booking_id, hold_id) = (&attempt.booking_id, attempt.hold_id);
    // The hold first, like every other transaction that locks both.
    let is_held: Option<bool> = db::query!(
        tx,
        "SELECT claimed_at IS NOT NULL AND consumed_at IS NULL FROM own_portal.live_offer_holds
         WHERE id = {hold_id} FOR UPDATE"
    )
    .scalar()
    .await?;
    let is_open: Option<bool> = db::query!(
        tx,
        "SELECT b.status = 'BOOKING' AND b.supplier_check = 'confirming' AND l.status = 'BOOKING'
         FROM own_portal.bookings b
         JOIN own_portal.booking_lines l ON l.booking_id = b.booking_id AND l.line_number = 1
         WHERE b.booking_id = {booking_id} FOR UPDATE"
    )
    .scalar()
    .await?;
    if (is_held, is_open) != (Some(true), Some(true)) {
        return Ok(false);
    }

    let Found {
        status,
        hotel_confirmation_number,
        price_change,
        ..
    } = *found;
    let supplier_status = clipped(found.supplier_status, 64);
    let lookup_key = found.reference.lookup_key;
    db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET status = {status}, hcn = coalesce(nullif({hotel_confirmation_number}, ''), hcn),
             supplier_check = 'done', supplier_check_next_at = NULL,
             supplier_check_attempts = supplier_check_attempts + 1, supplier_outcome = 'exists',
             supplier_outcome_status = nullif({supplier_status}, ''),
             supplier_lookup_key = coalesce({lookup_key}, supplier_lookup_key), updated_at = now()
         WHERE booking_id = {booking_id}"
    )
    .update()
    .await?;
    creates::write_reference(tx, booking_id, &found.reference).await?;
    let supplier_amount = Money(found.supplier_amount);
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET status = {status}, is_active = TRUE, hcn = coalesce(nullif({hotel_confirmation_number}, ''), hcn),
             supplier_amount = {supplier_amount}, price_change = {price_change}::text::jsonb
         WHERE booking_id = {booking_id} AND line_number = 1"
    )
    .update()
    .await?;
    if let Some(dispute) = &found.dispute {
        creates::open_dispute(tx, booking_id, dispute).await?;
    }
    db::query!(
        tx,
        "UPDATE own_portal.live_offer_holds SET consumed_at = now() WHERE id = {hold_id}"
    )
    .update()
    .await?;
    let create = CreateAttempt {
        hold_id,
        booking_id,
        supplier_code: &attempt.supplier_code,
        operation: "create",
        status: "success",
        reference: found.reference.id,
        idempotency_key: attempt.idempotency_key.as_deref(),
    };
    attempts::record(tx, &create).await?;
    free_credit(tx, booking_id).await?;
    Ok(true)
}

/// Counts the lookup that is about to end an open attempt with [`creates::fail`].
pub async fn count_lookup(tx: &mut Transaction<'_>, booking_id: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.bookings SET supplier_check_attempts = supplier_check_attempts + 1
         WHERE booking_id = {booking_id} AND status = 'BOOKING'"
    )
    .update()
    .await?;
    Ok(())
}

/// Frees the credit that was reserved until the outcome is known. A reservation that ran out is gone already.
pub async fn free_credit(tx: &mut Transaction<'_>, booking_id: &str) -> Result<()> {
    db::query!(
        tx,
        "WITH freed AS (
             UPDATE own_portal.bookings b SET create_credit_reservation_id = NULL
             FROM (SELECT booking_id, create_credit_reservation_id AS id FROM own_portal.bookings
                   WHERE booking_id = {booking_id} FOR UPDATE) old
             WHERE b.booking_id = old.booking_id AND old.id IS NOT NULL
             RETURNING old.id
         )
         DELETE FROM own_portal.client_credit_reservations WHERE id IN (SELECT id FROM freed)"
    )
    .delete()
    .await?;
    Ok(())
}

/// Fails the attempts that never ended, and returns their bookings. The supplier is asked about them next. An
/// attempt whose outcome is [looked up](claim_open) ends that way, however old it is.
pub async fn fail_abandoned(tx: &mut Transaction<'_>, after_seconds: f64) -> Result<Vec<String>> {
    #[derive(db::FromRow)]
    struct Abandoned {
        booking_id: String,
        hold_id: Option<i64>,
        supplier_code: String,
        idempotency_key: Option<String>,
    }
    let abandoned: Vec<Abandoned> = db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET status = 'FAILED', failed_at = now(),
             failure_reason = 'the create outcome was never recorded (the service stopped or the database failed '
                 || 'during the supplier call)',
             attempted_client_reference = client_reference, client_reference = NULL, supplier_check = 'pending',
             supplier_check_next_at = now(), updated_at = now()
         WHERE status = 'BOOKING' AND created_at < now() - make_interval(secs => {after_seconds})
           AND supplier_check IS DISTINCT FROM 'confirming'
         RETURNING booking_id, create_hold_id AS hold_id, coalesce(supplier_code, '') AS supplier_code,
             nullif(create_idempotency_key, '') AS idempotency_key"
    )
    .select_as()
    .await?;
    for attempt in &abandoned {
        let booking_id = &attempt.booking_id;
        db::query!(
            tx,
            "UPDATE own_portal.booking_lines
             SET status = 'FAILED', is_active = FALSE, updated_at = now()
             WHERE booking_id = {booking_id} AND status = 'BOOKING'"
        )
        .update()
        .await?;
        let create = CreateAttempt {
            hold_id: attempt.hold_id,
            booking_id,
            supplier_code: &attempt.supplier_code,
            operation: "create",
            status: "failed",
            reference: None,
            idempotency_key: attempt.idempotency_key.as_deref(),
        };
        attempts::record(tx, &create).await?;
    }
    Ok(abandoned.into_iter().map(|attempt| attempt.booking_id).collect())
}

/// What asking about a failed attempt led to.
#[derive(Clone, Debug, PartialEq)]
pub enum Checked {
    AskAgain {
        at: Timestamp,
    },
    /// With the supplier's own word for it.
    Known(Outcome, String),
}

/// Writes down what the supplier has for a failed attempt. When that can be a booking, our operations get an
/// incident. `false` when somebody else has written it down.
pub async fn record_check(tx: &mut Transaction<'_>, booking_id: &str, checked: &Checked) -> Result<bool> {
    let (check, at, outcome, supplier_status) = match checked {
        Checked::AskAgain { at } => ("pending", Some(*at), None, ""),
        Checked::Known(outcome, supplier_status) => ("done", None, Some(*outcome), clipped(supplier_status, 64)),
    };
    let outcome_word = outcome.map(Outcome::as_str);
    let updated = db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET supplier_check = {check}, supplier_check_next_at = {at},
             supplier_check_attempts = supplier_check_attempts + 1,
             supplier_outcome = coalesce({outcome_word}, supplier_outcome),
             supplier_outcome_status = coalesce(nullif({supplier_status}, ''), supplier_outcome_status),
             updated_at = now()
         WHERE booking_id = {booking_id} AND status = 'FAILED' AND supplier_check = 'pending'"
    )
    .update()
    .await?;
    if updated == 0 {
        return Ok(false);
    }
    if let Some(incident) = outcome.and_then(Outcome::incident) {
        incidents::open(tx, booking_id, incident, None).await?;
    }
    Ok(true)
}
