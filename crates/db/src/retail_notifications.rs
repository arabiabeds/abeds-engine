//! `own_portal.retail_notifications`: every e-mail to an agency, and what became of it.

use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::change_requests::Delivery;

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Notification {
    pub id: i64,
    pub agency_id: i64,
    /// `None` for an e-mail about the credit or an offer.
    pub booking_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<i64>,
    pub kind: String,
    /// With commas between them.
    pub recipients: String,
    pub language: String,
    /// `sent`, `failed` or `skipped`.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: Timestamp,
}

/// Those about a booking, the oldest first.
pub async fn of_booking(booking_id: i64) -> Result<Vec<Notification>> {
    db::query!(
        "SELECT id, agency_id, booking_id, offer_id, kind, recipients, language, status, error, created_at
         FROM own_portal.retail_notifications WHERE booking_id = {booking_id} ORDER BY created_at, id"
    )
    .select_as()
    .await
}

/// Those with an offer, the oldest first.
pub async fn of_offer(offer_id: i64) -> Result<Vec<Notification>> {
    db::query!(
        "SELECT id, agency_id, booking_id, offer_id, kind, recipients, language, status, error, created_at
         FROM own_portal.retail_notifications WHERE offer_id = {offer_id} ORDER BY created_at, id"
    )
    .select_as()
    .await
}

/// What an e-mail was about, and to whom it went.
#[derive(Clone, Copy, Debug)]
pub struct Letter<'a> {
    pub agency_id: i64,
    pub booking_id: Option<i64>,
    pub offer_id: Option<i64>,
    /// One of those the table allows.
    pub kind: &'a str,
    pub language: &'a str,
    pub recipients: &'a [String],
}

pub async fn note(letter: Letter<'_>, delivery: &Delivery) -> Result<()> {
    let Letter {
        agency_id,
        booking_id,
        offer_id,
        kind,
        language,
        recipients,
    } = letter;
    let recipients = recipients.join(",");
    let (status, provider_id, error) = match delivery {
        Delivery::Sent(id) => ("sent", Some(id), None),
        Delivery::Failed(why) => ("failed", None, Some(why)),
        Delivery::Skipped(why) => ("skipped", None, Some(why).filter(|why| !why.is_empty())),
    };
    db::query!(
        "INSERT INTO own_portal.retail_notifications
             (agency_id, booking_id, offer_id, kind, recipients, language, status, provider_id, error)
         VALUES ({agency_id}, {booking_id}, {offer_id}, {kind}, {recipients}, {language}, {status}, {provider_id}, {error})"
    )
    .insert()
    .await?;
    Ok(())
}
