//! `own_portal.price_disputes`: a supplier confirmed a booking for more than we booked it at.
//!
//! The booking stands and the client pays what it was told. The dispute is opened with the booking
//! ([`creates`](crate::creates)), and our operators settle it with the supplier, once: `resolved` when the supplier gave
//! way or we accepted its price, `rejected` when it stands by it and we pay the difference.
//!
//! They work with it in Salesforce, where it becomes a Case and a `Dispute__c`. The rows are the queue for that:
//!
//! | `sf_state` | In Salesforce |
//! | --- | --- |
//! | `pending` | nothing yet |
//! | `case_open` | the Case; the `Dispute__c` waits for the booking to get there |
//! | `disputed` | both |
//! | `case_only` | the Case alone, because the booking never got there |

use jiff::Timestamp;
use jiff::civil::Date;
use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::creates::clipped;

macro_rules! columns {
    () => {
        "id, itinerary_id, booking_id, coalesce(booking_line_id, 0) AS booking_line_id, supplier_code,
         coalesce(supplier_ref_id, '') AS supplier_ref_id, expected_amount::float8 AS expected_amount,
         booked_amount::float8 AS booked_amount, currency, status, coalesce(notes, '') AS notes, created_at,
         resolved_at, coalesce(resolved_by, '') AS resolved_by, sf_state, coalesce(sf_case_id, '') AS sf_case_id,
         coalesce(sf_case_number, '') AS sf_case_number, coalesce(sf_dispute_id, '') AS sf_dispute_id, sf_attempts,
         coalesce(sf_last_error, '') AS sf_last_error"
    };
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct PriceDispute {
    pub id: i64,
    pub itinerary_id: String,
    pub booking_id: String,
    /// 0 when the line is gone.
    #[serde(skip_serializing_if = "is_zero")]
    pub booking_line_id: i64,
    pub supplier_code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier_ref_id: String,
    pub expected_amount: f64,
    pub booked_amount: f64,
    /// That of the booking.
    pub currency: String,
    /// `open`, `resolved` or `rejected`.
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    pub created_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resolved_by: String,
    /// How far its Case in Salesforce is.
    pub sf_state: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sf_case_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sf_case_number: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sf_dispute_id: String,
    pub sf_attempts: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sf_last_error: String,
}

// `skip_serializing_if` hands over a reference.
#[expect(clippy::trivially_copy_pass_by_ref)]
fn is_zero(id: &i64) -> bool {
    *id == 0
}

/// How many have this status, or all of them for an empty one.
pub async fn count(status: &str) -> Result<i64> {
    let count = db::query!("SELECT count(*) FROM own_portal.price_disputes WHERE {status} IN ('', status)");
    Ok(count.scalar().await?.unwrap_or_default())
}

/// The newest first.
pub async fn page(status: &str, offset: i64, limit: i64) -> Result<Vec<PriceDispute>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.price_disputes WHERE $1 IN ('', status)
              ORDER BY created_at DESC, id DESC OFFSET $2 LIMIT $3"
        ))
        .bind(status)
        .bind(offset)
        .bind(limit)
        .select_as()
        .await
}

pub async fn exists(id: i64) -> Result<bool> {
    let exists = db::query!("SELECT EXISTS (SELECT 1 FROM own_portal.price_disputes WHERE id = {id})");
    Ok(exists.scalar::<bool>().await? == Some(true))
}

/// Settles an open dispute. `None` when it is not open any more or never was there. Empty notes leave what was noted
/// when it was opened.
pub async fn settle(id: i64, status: &str, notes: &str, by: &str) -> Result<Option<PriceDispute>> {
    db::default_connection()?
        .query(concat!(
            "UPDATE own_portal.price_disputes
             SET status = $2, notes = coalesce(nullif($3, ''), notes), resolved_at = now(), resolved_by = nullif($4, '')
             WHERE id = $1 AND status = 'open'
             RETURNING ",
            columns!()
        ))
        .bind(id)
        .bind(status)
        .bind(notes)
        .bind(by)
        .select_one_as()
        .await
}

/// A dispute that Salesforce does not have, or not all of it.
#[derive(Clone, Debug, db::FromRow)]
pub struct Untold {
    pub id: i64,
    pub itinerary_id: String,
    pub booking_id: String,
    pub supplier_code: String,
    /// As our operators have named it, or else its code.
    pub supplier_name: String,
    pub supplier_ref_id: String,
    pub expected_amount: f64,
    pub booked_amount: f64,
    pub currency: String,
    /// The Case, once there is one.
    pub case_id: Option<String>,
    /// Older than three days. A booking that is not in Salesforce by then does not come any more.
    pub is_old: bool,
    pub guest_name: String,
    pub property_id: String,
    pub property_name: String,
    pub checkin: Option<Date>,
    pub checkout: Option<Date>,
    /// What the client pays, in its own currency.
    pub client_total: f64,
    pub client_currency: String,
}

/// Takes the one that is due the longest. Another server, and the Go service, skip it for ten minutes.
pub async fn claim_untold() -> Result<Option<Untold>> {
    db::query!(
        "WITH claimed AS (
             UPDATE own_portal.price_disputes SET sf_claimed_until = now() + interval '10 minutes'
             WHERE id = (
                 SELECT id FROM own_portal.price_disputes
                 WHERE sf_state IN ('pending', 'case_open') AND sf_next_attempt_at <= now()
                     AND (sf_claimed_until IS NULL OR sf_claimed_until < now())
                 ORDER BY sf_next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED)
             RETURNING *
         )
         SELECT d.id, d.itinerary_id, d.booking_id, d.supplier_code,
             coalesce(s.name, d.supplier_code) AS supplier_name, coalesce(d.supplier_ref_id, '') AS supplier_ref_id,
             d.expected_amount::float8 AS expected_amount, d.booked_amount::float8 AS booked_amount, d.currency,
             d.sf_case_id AS case_id, d.created_at <= now() - interval '72 hours' AS is_old,
             btrim(concat(b.customer_first_name, ' ', b.customer_last_name)) AS guest_name,
             coalesce(b.property_id, '') AS property_id, coalesce(b.property_name, '') AS property_name,
             b.checkin_date AS checkin, b.checkout_date AS checkout,
             coalesce(b.total_amount, 0)::float8 AS client_total, coalesce(b.currency, '') AS client_currency
         FROM claimed d
         LEFT JOIN own_portal.bookings b USING (booking_id)
         LEFT JOIN own_portal.suppliers s ON s.id = b.supplier_id"
    )
    .select_one_as()
    .await
}

/// Keeps which Case it became. The rest follows.
pub async fn case_opened(id: i64, case_id: &str, number: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.price_disputes
         SET sf_state = 'case_open', sf_case_id = {case_id}, sf_case_number = nullif({number}, ''),
             sf_attempts = sf_attempts + 1, sf_last_error = NULL
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Salesforce has all of it.
pub async fn told(id: i64, dispute_id: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.price_disputes
         SET sf_state = 'disputed', sf_dispute_id = {dispute_id}, sf_synced_at = now(), sf_claimed_until = NULL,
             sf_last_error = NULL
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Leaves it at the Case. `why` is shown to our operators.
pub async fn left_at_the_case(id: i64, why: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.price_disputes
         SET sf_state = 'case_only', sf_synced_at = now(), sf_claimed_until = NULL, sf_last_error = {why}
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Looks again in half an hour. `why` is shown to our operators.
pub async fn wait(id: i64, why: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.price_disputes
         SET sf_attempts = sf_attempts + 1, sf_last_error = {why}, sf_claimed_until = NULL,
             sf_next_attempt_at = now() + interval '30 minutes'
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Lets it wait after a failure: five minutes the first time, twice as long each time after that, and six hours at most.
pub async fn not_told(id: i64, why: &str) -> Result<()> {
    let why = clipped(why, 2000);
    db::query!(
        "UPDATE own_portal.price_disputes
         SET sf_attempts = sf_attempts + 1, sf_last_error = {why}, sf_claimed_until = NULL,
             sf_next_attempt_at = now() + least(interval '5 minutes' * 2 ^ least(sf_attempts, 10), interval '6 hours')
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}
