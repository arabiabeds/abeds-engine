//! `own_portal.commerce_attempts`: what was asked of a supplier on the way to a booking.
//!
//! The table is an audit trail. It never holds a supplier's own words, only that something was asked,
//! how it ended and a digest that tells two answers apart.

use laravel::Result;
use laravel::db::{self, Transaction};
use sha2::{Digest as _, Sha256};

/// What was asked of the supplier for a create, and how it ended.
pub(crate) struct CreateAttempt<'a> {
    /// Neither the hold nor the key is known for every old attempt.
    pub hold_id: Option<i64>,
    pub booking_id: &'a str,
    pub supplier_code: &'a str,
    /// `create`, or `retrieve` for the question whether a failed create made a booking after all.
    pub operation: &'a str,
    pub status: &'a str,
    /// The supplier's booking id, of which only a digest is kept.
    pub reference: Option<&'a str>,
    pub idempotency_key: Option<&'a str>,
}

/// Notes a step of a create. The same step noted twice stays one.
pub(crate) async fn record(tx: &mut Transaction<'_>, attempt: &CreateAttempt<'_>) -> Result<()> {
    let CreateAttempt {
        hold_id,
        booking_id,
        supplier_code,
        operation,
        status,
        reference,
        idempotency_key,
    } = *attempt;
    let reference = digest(reference.unwrap_or(operation));
    db::query!(
        tx,
        "INSERT INTO own_portal.commerce_attempts
             (hold_id, booking_id, supplier_code, operation, status, response_reference, idempotency_key)
         VALUES ({hold_id}, {booking_id}, {supplier_code}, {operation}, {status}, {reference},
                 {idempotency_key})
         ON CONFLICT DO NOTHING"
    )
    .insert()
    .await?;
    Ok(())
}

/// Notes a confirmed price. The token is the key, so that a hold and its attempt can be matched by
/// whoever has the token.
pub async fn record_quote(tx: &mut Transaction<'_>, hold: i64, supplier_code: &str, token: &str) -> Result<()> {
    // A quote has no reference of the supplier; the digest of the operation's name stands for it.
    let reference = digest("quote");
    db::query!(
        tx,
        "INSERT INTO own_portal.commerce_attempts
             (hold_id, supplier_code, operation, status, response_reference, idempotency_key)
         VALUES ({hold}, {supplier_code}, 'quote', 'success', {reference}, {token})"
    )
    .insert()
    .await?;
    Ok(())
}

/// Notes what a cancellation, or the question what one would cost, led to. `reference` is the supplier's
/// booking id, with the rooms when only some are meant.
pub async fn record_cancel(
    tx: &mut Transaction<'_>,
    booking_id: &str,
    supplier_code: &str,
    operation: Operation,
    status: &str,
    reference: &str,
) -> Result<()> {
    let operation = operation.as_str();
    let reference = digest(reference);
    db::query!(
        tx,
        "INSERT INTO own_portal.commerce_attempts (booking_id, supplier_code, operation, status, response_reference)
         VALUES ({booking_id}, {supplier_code}, {operation}, {status}, {reference})"
    )
    .insert()
    .await?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Cancel,
    CancelPenalty,
}

impl Operation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Cancel => "cancel",
            Self::CancelPenalty => "cancel_penalty",
        }
    }
}

fn digest(reference: &str) -> Vec<u8> {
    Sha256::digest(reference).to_vec()
}
