//! `own_portal.retail_payment_sessions` and `retail_payment_parts`: a booking that is paid by card, with one card or
//! split over several.
//!
//! ```text
//! open ──claim──> completing ──booking_id──> completed | capture_failed
//!   │ <──reopen─────┘   └──────> failed                nothing was charged
//!   └─────> aborted                                    nobody went on
//! ```
//!
//! A payment has its booking only once the money was asked for. So one that is `completing` without a booking still
//! waits for the supplier, and one with a booking waits for the provider of the cards.
//!
//! The provider tells of the same card in answers, in notices and when it is asked, in any order and more than once.
//! Every step here holds only from the state it starts in, so none of that is counted twice.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::{Deserialize, Serialize};

use crate::Money;
use crate::text_array::TextArray;

pub const OPEN: &str = "open";
pub const COMPLETING: &str = "completing";
pub const COMPLETED: &str = "completed";
/// It is booked, and a card was not charged.
pub const CAPTURE_FAILED: &str = "capture_failed";
pub const FAILED: &str = "failed";
pub const ABORTED: &str = "aborted";

/// The state of a card whose money was asked for. The others are the provider's words too.
const PROCESSING: &str = "processing";
const CANCELED: &str = "canceled";
const SUCCEEDED: &str = "succeeded";
const REFUNDED: &str = "refunded";

/// How many payments one pass looks at.
const BATCH: i64 = 100;

/// A payment as its agency sees it. What is not serialized is only for the way back to the quote and the provider.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Payment {
    pub id: String,
    pub agency_id: i64,
    pub user_id: i64,
    #[serde(skip)]
    pub quote_id: String,
    pub booking_id: Option<i64>,
    pub gateway: String,
    pub status: String,
    pub currency: String,
    pub total: f64,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[db(json)]
    pub parts: Vec<Part>,
}

/// One card of a payment.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Part {
    /// Counted from 1.
    pub seq: i64,
    /// The provider's id, or our own while the provider knows nothing of the card.
    #[serde(skip_serializing)]
    pub gateway_ref: String,
    pub amount: f64,
    pub currency: String,
    pub status: String,
    pub captured_amount: f64,
    pub refunded_amount: f64,
    pub card_brand: String,
    pub card_last4: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub decline_code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub decline_reason: String,
    /// The provider's risk checks warn of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub risk_flagged: bool,
}

impl Part {
    /// The money was asked for, and nobody knows yet whether it was taken.
    #[must_use]
    pub fn is_in_flight(&self) -> bool {
        self.status == PROCESSING && !self.is_captured()
    }

    #[must_use]
    pub fn is_captured(&self) -> bool {
        self.captured_amount > 0.0
    }
}

#[derive(Clone, Debug)]
pub struct NewPayment<'a> {
    pub id: &'a str,
    pub agency_id: i64,
    pub user_id: i64,
    pub quote_id: &'a str,
    pub gateway: &'a str,
    pub currency: &'a str,
    pub total: f64,
    /// Only the fields that are known before a card is given count.
    pub parts: &'a [Part],
}

pub async fn open(tx: &mut Transaction<'_>, new: &NewPayment<'_>) -> Result<()> {
    let NewPayment {
        id,
        agency_id,
        user_id,
        quote_id,
        gateway,
        currency,
        ..
    } = *new;
    let total = Money(new.total);
    db::query!(
        tx,
        "INSERT INTO own_portal.retail_payment_sessions
             (id, agency_id, user_id, quote_id, gateway, status, currency, total)
         VALUES ({id}, {agency_id}, {user_id}, {quote_id}, {gateway}, {OPEN}, {currency}, {total})"
    )
    .insert()
    .await?;
    for part in new.parts {
        let Part {
            seq,
            gateway_ref,
            currency,
            status,
            ..
        } = part;
        let amount = Money(part.amount);
        db::query!(
            tx,
            "INSERT INTO own_portal.retail_payment_parts (session_id, seq, gateway_ref, amount, currency, status)
             VALUES ({id}, {seq}, {gateway_ref}, {amount}, {currency}, {status})"
        )
        .insert()
        .await?;
    }
    Ok(())
}

pub async fn find(id: &str) -> Result<Option<Payment>> {
    db::query!(
        "SELECT s.id, s.agency_id, s.user_id, s.quote_id, s.booking_id, s.gateway, s.status, s.currency,
                s.total::float8 AS total, s.error, s.created_at, s.updated_at,
                (SELECT coalesce(jsonb_agg(to_jsonb(p) ORDER BY p.seq), '[]')
                 FROM own_portal.retail_payment_parts p WHERE p.session_id = s.id) AS parts
         FROM own_portal.retail_payment_sessions s WHERE s.id = {id}"
    )
    .select_one_as()
    .await
}

/// The payment one of whose cards has this id at the provider.
pub async fn of_card(gateway_ref: &str) -> Result<Option<Payment>> {
    let id = db::query!("SELECT session_id FROM own_portal.retail_payment_parts WHERE gateway_ref = {gateway_ref}");
    match id.scalar::<String>().await? {
        Some(id) => find(&id).await,
        None => Ok(None),
    }
}

/// Moves a payment on from one of the states `from`. `false` when it is in none of them: of two that want to complete
/// it only one may book. An error that is there stays when none is given.
pub async fn advance(id: &str, from: &[&str], to: &str, error: Option<&str>) -> Result<bool> {
    let from = TextArray(from);
    let updated = db::query!(
        "UPDATE own_portal.retail_payment_sessions
         SET status = {to}, error = coalesce({error}, error), updated_at = now()
         WHERE id = {id} AND status = ANY({from}::text[])"
    );
    Ok(updated.update().await? > 0)
}

/// Writes down for which booking the money was asked for. From here on whoever learns the last answer about its cards
/// ends the payment.
pub async fn set_booking(id: &str, booking_id: i64) -> Result<()> {
    db::query!(
        "UPDATE own_portal.retail_payment_sessions SET booking_id = {booking_id}, updated_at = now()
         WHERE id = {id} AND status = {COMPLETING}"
    )
    .update()
    .await?;
    Ok(())
}

/// Writes down where a card stands. An empty brand or number leaves the one that is there.
///
/// The state stays what it is once money was taken, and while it is being taken unless the hold is over: this may be an
/// old answer that arrives late, and only [`captured`] and [`not_captured`] end a capture.
pub async fn set_status(gateway_ref: &str, status: &str, brand: &str, last4: &str) -> Result<()> {
    db::query!(
        "UPDATE own_portal.retail_payment_parts AS p
         SET status = CASE WHEN p.captured_amount > 0
                             OR (p.status = {PROCESSING} AND {status}::text <> {CANCELED} AND EXISTS (
                                 SELECT 1 FROM own_portal.retail_payment_sessions s
                                 WHERE s.id = p.session_id AND s.status = {COMPLETING}))
                           THEN p.status ELSE {status}::text END,
             card_brand = coalesce(nullif({brand}, ''), card_brand),
             card_last4 = coalesce(nullif({last4}, ''), card_last4), updated_at = now()
         WHERE gateway_ref = {gateway_ref}"
    )
    .update()
    .await?;
    Ok(())
}

/// Writes down that the money of a card was taken. `true` when nobody had done so yet. It also counts after a refusal,
/// because an operator may have taken the money by hand.
pub async fn captured(gateway_ref: &str, amount: f64, brand: &str, last4: &str) -> Result<bool> {
    let amount = Money(amount);
    let updated = db::query!(
        "UPDATE own_portal.retail_payment_parts
         SET status = {SUCCEEDED}, captured_amount = {amount}, decline_code = '', decline_reason = '',
             card_brand = coalesce(nullif({brand}, ''), card_brand),
             card_last4 = coalesce(nullif({last4}, ''), card_last4), updated_at = now()
         WHERE gateway_ref = {gateway_ref} AND captured_amount = 0"
    );
    Ok(updated.update().await? > 0)
}

/// Ends a capture that took no money. `status` is that of the hold. `true` when the capture was still in flight.
pub async fn not_captured(gateway_ref: &str, status: &str, code: &str, reason: &str) -> Result<bool> {
    let updated = db::query!(
        "UPDATE own_portal.retail_payment_parts
         SET status = {status}, decline_code = {code}, decline_reason = {reason}, updated_at = now()
         WHERE gateway_ref = {gateway_ref} AND captured_amount = 0 AND status = {PROCESSING}"
    );
    Ok(updated.update().await? > 0)
}

/// Writes down how much of a card was given back by now.
pub async fn refunded(gateway_ref: &str, amount: f64) -> Result<()> {
    let amount = Money(amount);
    db::query!(
        "UPDATE own_portal.retail_payment_parts
         SET status = {REFUNDED}, refunded_amount = {amount}, updated_at = now() WHERE gateway_ref = {gateway_ref}"
    )
    .update()
    .await?;
    Ok(())
}

/// Gives a card the id its provider knows it by. `false` when there is no such card, and when its payment is not open
/// any more: whoever has ended that gave free what was held then, and nobody would find this card.
pub async fn rename(gateway_ref: &str, new_ref: &str) -> Result<bool> {
    // The lock lets nobody end the payment before the id is there for them to read.
    let updated = db::query!(
        "UPDATE own_portal.retail_payment_parts AS p SET gateway_ref = {new_ref}, updated_at = now()
         WHERE p.gateway_ref = {gateway_ref} AND EXISTS (
             SELECT 1 FROM own_portal.retail_payment_sessions s
             WHERE s.id = p.session_id AND s.status = {OPEN} FOR SHARE)"
    );
    Ok(updated.update().await? > 0)
}

/// Writes down why a card was refused. Empty texts take away what was there, for a card that was given again.
pub async fn set_refusal(gateway_ref: &str, code: &str, reason: &str, is_flagged: bool) -> Result<()> {
    db::query!(
        "UPDATE own_portal.retail_payment_parts
         SET decline_code = {code}, decline_reason = {reason}, risk_flagged = {is_flagged}, updated_at = now()
         WHERE gateway_ref = {gateway_ref}"
    )
    .update()
    .await?;
    Ok(())
}

/// The payments nobody completed that were opened before `before`, the oldest first.
pub async fn abandoned(before: Timestamp) -> Result<Vec<String>> {
    db::table("own_portal.retail_payment_sessions")
        .filter(db::raw!("status = {OPEN} AND created_at < {before}"))
        .oldest("created_at")
        .limit(BATCH.unsigned_abs())
        .pluck("id")
        .await
}

/// The payments whose money was asked for and that wait for an answer. The newest come first, so that some which never
/// get one do not hold up the others.
pub async fn awaiting_capture() -> Result<Vec<String>> {
    db::table("own_portal.retail_payment_sessions")
        .filter(db::raw!("status = {COMPLETING} AND booking_id IS NOT NULL"))
        .latest("created_at")
        .limit(BATCH.unsigned_abs())
        .pluck("id")
        .await
}

/// A payment that a crash left behind while it was completed.
#[derive(Clone, Debug, db::FromRow)]
pub struct Interrupted {
    pub id: String,
    /// `None` when it had not come to a booking yet.
    pub booking_id: Option<i64>,
    pub booking_status: Option<String>,
}

/// The payments that nobody has touched since `before` although somebody was completing them, and whose booking is not
/// pending any more. A pending one still waits for its supplier.
pub async fn interrupted(before: Timestamp) -> Result<Vec<Interrupted>> {
    db::query!(
        "SELECT s.id, b.id AS booking_id, b.status AS booking_status
         FROM own_portal.retail_payment_sessions s
         LEFT JOIN own_portal.retail_bookings b ON b.payment_session_id = s.id
         WHERE s.status = {COMPLETING} AND s.booking_id IS NULL AND s.updated_at < {before}
           AND b.status IS DISTINCT FROM 'pending'
         ORDER BY s.created_at LIMIT {BATCH}"
    )
    .select_as()
    .await
}
