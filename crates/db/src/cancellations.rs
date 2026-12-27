//! Cancelling a booking as a whole: its lines in `own_portal.booking_lines`, and its header with the last
//! of them.
//!
//! A line is claimed before its supplier is told anything. The claim keeps every other cancellation away,
//! and it stays when nobody knows what the supplier did. An operator then settles the line. The rooms of a
//! line are claimed the same way, see [`room_cancellations`](crate::room_cancellations).

use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Transaction};

use crate::Money;

/// What a supplier delivers for a booking, with all that is needed to ask it about that.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Line {
    pub id: i64,
    pub booking_id: String,
    pub organization_id: i64,
    pub supplier_code: String,
    /// `None` for the supplier's main account.
    pub account_id: Option<i64>,
    pub status: String,
    /// The supplier's booking id. Empty when it gave none.
    pub reference_id: String,
    /// The rest of the reference, sealed.
    pub sealed_state: Vec<u8>,
}

/// What a supplier says it gives back and keeps, in its own currency. `None` means that it did not say,
/// which is stored as such and never as 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SupplierFigures<'a> {
    pub refund: Option<f64>,
    pub penalty: Option<f64>,
    pub currency: &'a str,
}

/// Columns of a [`Line`], from `l` and its supplier `s`.
macro_rules! columns {
    () => {
        "l.id, l.booking_id, s.organization_id, l.supplier_code, nullif(l.supplier_account_id, 0) AS account_id,
         l.status, coalesce(l.supplier_ref_id, '') AS reference_id, l.supplier_reference_context AS sealed_state"
    };
}

/// The lines a supplier still has, in their order. A line without a reference cannot be asked about and is
/// left out.
pub async fn active_lines(itinerary_id: &str, client_id: Option<&str>) -> Result<Vec<Line>> {
    db::default_connection()?
        .query(concat!(
            "SELECT ",
            columns!(),
            " FROM own_portal.bookings b
              JOIN own_portal.booking_lines l ON l.booking_id = b.booking_id
              JOIN own_portal.suppliers s ON s.id = l.supplier_id
              WHERE b.itinerary_id = $1 AND ($2::text IS NULL OR b.client_id = $2) AND l.is_active
                AND octet_length(l.supplier_reference_context) > 0
                AND l.supplier_reference_context_key_version > 0
              ORDER BY l.line_number"
        ))
        .bind(itinerary_id)
        .bind(client_id)
        .select_as()
        .await
}

/// Claims every line that can be cancelled. Empty when there is none, or when somebody else has the claim.
pub async fn claim(
    _: &mut Transaction<'_>,
    itinerary_id: &str,
    client_id: Option<&str>,
    claim_id: &str,
) -> Result<Vec<Line>> {
    let sql = concat!(
        "WITH l AS (
             UPDATE own_portal.booking_lines l
             SET cancellation_claim_id = $3, cancellation_claimed_at = now()
             FROM own_portal.bookings b
             WHERE b.booking_id = l.booking_id AND b.itinerary_id = $1 AND ($2::text IS NULL OR b.client_id = $2)
               AND l.is_active AND l.status <> 'CANCELLED' AND l.cancellation_claim_id IS NULL
               AND octet_length(l.supplier_reference_context) > 0 AND l.supplier_reference_context_key_version > 0
               AND l.supplier_id IS NOT NULL
             RETURNING l.*)
         SELECT ",
        columns!(),
        " FROM l JOIN own_portal.suppliers s ON s.id = l.supplier_id ORDER BY l.id"
    );
    db::default_connection()?
        .query(AssertSqlSafe(sql))
        .bind(itinerary_id)
        .bind(client_id)
        .bind(claim_id)
        .select_as()
        .await
}

/// Gives lines back that were not cancelled, so that a later request can try again.
pub async fn release(tx: &mut Transaction<'_>, lines: &[i64], claim_id: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET cancellation_claim_id = NULL, cancellation_claimed_at = NULL
         WHERE id IN ({...lines}) AND cancellation_claim_id = {claim_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Ends a claimed line. `false` when the claim is not held any more. The caller has locked the header, as
/// everybody does before a line.
pub async fn cancel_line(
    tx: &mut Transaction<'_>,
    line_id: i64,
    claim_id: &str,
    figures: SupplierFigures<'_>,
) -> Result<bool> {
    let SupplierFigures {
        refund,
        penalty,
        currency,
    } = figures;
    let (refund, penalty) = (refund.map(Money), penalty.map(Money));
    let updated = db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET status = 'CANCELLED', is_active = FALSE, cancellation_claim_id = NULL, cancellation_claimed_at = NULL,
             supplier_refund = {refund}, supplier_penalty = {penalty},
             supplier_refund_currency = nullif({currency}, ''), cancelled_at = now(),
             updated_at = now()
         WHERE id = {line_id} AND cancellation_claim_id = {claim_id}"
    )
    .update()
    .await?;
    Ok(updated > 0)
}

/// Cancels the header once no supplier has a line of it any more. A line without a reference does not keep
/// it open, because no cancellation could ever end that one.
pub async fn cancel_header(tx: &mut Transaction<'_>, booking_id: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.bookings b SET status = 'CANCELLED', updated_at = now()
         WHERE b.booking_id = {booking_id}
           AND NOT EXISTS (SELECT 1 FROM own_portal.booking_lines l
                           WHERE l.booking_id = b.booking_id AND l.is_active
                             AND l.supplier_reference_context IS NOT NULL)"
    )
    .update()
    .await?;
    Ok(())
}

/// Cancels the header with every line, because the supplier says that the booking is gone. Nobody is asked
/// and no claim is respected.
pub async fn cancel_all(tx: &mut Transaction<'_>, booking_id: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.bookings SET status = 'CANCELLED', updated_at = now()
         WHERE booking_id = {booking_id}"
    )
    .update()
    .await?;
    db::query!(
        tx,
        "UPDATE own_portal.booking_lines
         SET status = 'CANCELLED', is_active = FALSE, updated_at = now()
         WHERE booking_id = {booking_id} AND (status <> 'CANCELLED' OR is_active)"
    )
    .update()
    .await?;
    Ok(())
}

/// Keeps what the client gets back and what it is charged. The first who writes decides: a request that is
/// repeated later must not read another refund. Returns what is stored.
pub async fn record_refund(
    tx: &mut Transaction<'_>,
    booking_id: &str,
    refund: f64,
    penalty: f64,
) -> Result<Option<(f64, f64)>> {
    #[derive(db::FromRow)]
    struct Stored {
        refund: f64,
        penalty: f64,
    }
    let (refund, penalty) = (Money(refund), Money(penalty));
    let stored: Option<Stored> = db::query!(
        tx,
        "UPDATE own_portal.bookings
         SET cancel_refund_amount = coalesce(cancel_refund_amount, {refund}),
             cancel_penalty_amount = coalesce(cancel_penalty_amount, {penalty})
         WHERE booking_id = {booking_id}
         RETURNING cancel_refund_amount::float8 AS refund, cancel_penalty_amount::float8 AS penalty"
    )
    .select_one_as()
    .await?;
    Ok(stored.map(|stored| (stored.refund, stored.penalty)))
}
