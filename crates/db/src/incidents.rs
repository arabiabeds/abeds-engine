//! `own_portal.supplier_booking_incidents`: bookings that our operations have to settle by hand.
//!
//! A booking has one at most, so the first reason counts. An incident becomes a Case in Salesforce, and the rows are the
//! queue for that: one without a Case waits for it.

use jiff::civil::Date;
use laravel::Result;
use laravel::db::{self, Transaction};

use crate::creates::clipped;

/// Why somebody has to look at a booking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incident {
    /// The create failed for the client, and the supplier has the booking.
    ExistsAtSupplier,
    /// The create failed for the client, and nobody knows what the supplier has.
    OutcomeUnknown,
    /// Another booking replaced this one, which was not cancelled. The guest has two.
    ReplacedNotCancelled,
}

impl Incident {
    fn as_str(self) -> &'static str {
        match self {
            Self::ExistsAtSupplier => "exists_at_supplier",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::ReplacedNotCancelled => "change_old_not_cancelled",
        }
    }
}

/// An incident that our operations do not know yet.
#[derive(Clone, Debug, db::FromRow)]
pub struct Untold {
    pub id: i64,
    pub booking_id: String,
    pub itinerary_id: String,
    pub client_id: String,
    kind: String,
    pub organization_id: i64,
    pub supplier_code: String,
    /// As our operators have named it, or else its code.
    pub supplier_name: String,
    /// `None` for the supplier's main account.
    pub account_id: Option<i64>,
    pub supplier_ref_id: String,
    /// Our reference as the supplier has stored it. Empty when its answer never came.
    pub lookup_key: String,
    pub idempotency_key: String,
    /// The supplier's own word.
    pub supplier_status: String,
    pub hold_id: Option<i64>,
    pub guest_name: String,
    pub property_id: String,
    pub property_name: String,
    pub checkin: Option<Date>,
    pub checkout: Option<Date>,
    pub total_amount: f64,
    pub currency: String,
    pub reason: String,
}

impl Untold {
    #[must_use]
    pub fn incident(&self) -> Incident {
        match &*self.kind {
            "exists_at_supplier" => Incident::ExistsAtSupplier,
            "change_old_not_cancelled" => Incident::ReplacedNotCancelled,
            _ => Incident::OutcomeUnknown,
        }
    }
}

/// `reason` is for our operations. Without one it is the reason the booking failed for.
pub async fn open(tx: &mut Transaction<'_>, booking_id: &str, incident: Incident, reason: Option<&str>) -> Result<()> {
    let kind = incident.as_str();
    let reason = reason.map(|reason| clipped(reason, 2000));
    db::query!(
        tx,
        "INSERT INTO own_portal.supplier_booking_incidents (
             booking_id, itinerary_id, client_id, kind, supplier_code, supplier_ref_id, supplier_lookup_key,
             idempotency_key, supplier_status, hold_id, guest_name, property_id, property_name,
             checkin_date, checkout_date, total_amount, currency, failure_reason)
         SELECT b.booking_id, b.itinerary_id, coalesce(b.client_id, ''), {kind}, coalesce(b.supplier_code, ''),
             (SELECT l.supplier_ref_id FROM own_portal.booking_lines l
              WHERE l.booking_id = b.booking_id ORDER BY l.line_number LIMIT 1),
             b.supplier_lookup_key, b.create_idempotency_key, b.supplier_outcome_status, b.create_hold_id,
             nullif(btrim(concat(b.customer_first_name, ' ', b.customer_last_name)), ''), b.property_id,
             b.property_name, b.checkin_date, b.checkout_date, b.total_amount, b.currency,
             coalesce({reason}, b.failure_reason)
         FROM own_portal.bookings b
         WHERE b.booking_id = {booking_id}
         ON CONFLICT (booking_id) DO NOTHING"
    )
    .update()
    .await?;
    Ok(())
}

/// Takes the one that has waited for its Case the longest. Another server, and the Go service, skip it for ten minutes.
pub async fn claim_untold() -> Result<Option<Untold>> {
    db::query!(
        "WITH claimed AS (
             UPDATE own_portal.supplier_booking_incidents SET sf_claimed_until = now() + interval '10 minutes'
             WHERE id = (
                 SELECT id FROM own_portal.supplier_booking_incidents
                 WHERE sf_case_id IS NULL AND sf_next_attempt_at <= now()
                     AND (sf_claimed_until IS NULL OR sf_claimed_until < now())
                 ORDER BY sf_next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED)
             RETURNING *
         )
         SELECT i.id, i.booking_id, i.itinerary_id, i.client_id, i.kind,
             coalesce(s.organization_id, 0) AS organization_id, i.supplier_code,
             coalesce(s.name, i.supplier_code) AS supplier_name, nullif(l.supplier_account_id, 0) AS account_id,
             coalesce(i.supplier_ref_id, '') AS supplier_ref_id,
             coalesce(i.supplier_lookup_key, '') AS lookup_key,
             coalesce(i.idempotency_key, '') AS idempotency_key,
             coalesce(i.supplier_status, '') AS supplier_status, i.hold_id,
             coalesce(i.guest_name, '') AS guest_name, coalesce(i.property_id, '') AS property_id,
             coalesce(i.property_name, '') AS property_name, i.checkin_date AS checkin, i.checkout_date AS checkout,
             coalesce(i.total_amount, 0)::float8 AS total_amount, coalesce(i.currency, '') AS currency,
             coalesce(i.failure_reason, '') AS reason
         FROM claimed i
         JOIN own_portal.bookings b USING (booking_id)
         LEFT JOIN own_portal.suppliers s ON s.id = b.supplier_id
         LEFT JOIN own_portal.booking_lines l ON l.booking_id = b.booking_id AND l.line_number = 1"
    )
    .select_one_as()
    .await
}

/// Keeps which Case it became.
pub async fn told(id: i64, case_id: &str, number: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.supplier_booking_incidents
         SET sf_case_id = {case_id}, sf_case_number = nullif({number}, ''), synced_at = now(), sf_claimed_until = NULL,
             sf_attempts = sf_attempts + 1, sf_last_error = NULL
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Lets it wait: five minutes the first time, twice as long each time after that, and six hours at most.
pub async fn not_told(id: i64, why: &str) -> Result<()> {
    let why = clipped(why, 2000);
    db::query!(
        "UPDATE own_portal.supplier_booking_incidents
         SET sf_attempts = sf_attempts + 1, sf_last_error = {why}, sf_claimed_until = NULL,
             sf_next_attempt_at = now() + least(interval '5 minutes' * 2 ^ least(sf_attempts, 10), interval '6 hours')
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}
