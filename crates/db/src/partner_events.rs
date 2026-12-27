//! `own_portal.partner_webhook_deliveries`: what still has to be told to the clients that asked for it.
//!
//! An event is written in the transaction of the change it is about. So there is no change without its
//! event and no event for a change that was rolled back. Sending it is somebody else's work.

use abeds_foundation::json;
use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;
use serde_json::value::RawValue;

/// Something that happened to a booking of a client.
#[derive(Clone, Copy, Debug)]
pub struct Event<'a> {
    pub client_id: &'a str,
    /// `booking.created`, for example.
    pub kind: &'a str,
    pub itinerary_id: &'a str,
    pub booking_id: &'a str,
}

/// Whether the client wants to hear about this kind. Without this question the booking would be written
/// out for nobody.
pub async fn is_wanted(tx: &mut Transaction<'_>, event: &Event<'_>) -> Result<bool> {
    let Event { client_id, kind, .. } = *event;
    let is_wanted = db::query!(
        tx,
        "SELECT EXISTS (SELECT 1 FROM own_portal.partner_webhook_subscriptions
                        WHERE client_id = {client_id} AND (events IS NULL OR {kind} = ANY (events)))"
    )
    .scalar::<bool>()
    .await?;
    Ok(is_wanted == Some(true))
}

/// `data` is the booking as the client reads it. Gives the number of the delivery.
pub async fn queue(tx: &mut Transaction<'_>, event: &Event<'_>, data: &RawValue) -> Result<Option<i64>> {
    #[derive(Serialize)]
    struct Envelope<'a> {
        event_id: &'a str,
        event_type: &'a str,
        created_at: String,
        #[serde(skip_serializing_if = "str::is_empty")]
        itinerary_id: &'a str,
        #[serde(skip_serializing_if = "str::is_empty")]
        booking_id: &'a str,
        data: &'a RawValue,
    }
    let Event {
        client_id,
        kind,
        itinerary_id,
        booking_id,
    } = *event;
    let mut random = [0; 16];
    getrandom::fill(&mut random).expect("the system has random numbers");
    let event_id = format!("evt_{}", hex::encode(random));
    let envelope = Envelope {
        event_id: &event_id,
        event_type: kind,
        created_at: json::rfc3339(Timestamp::now()),
        itinerary_id,
        booking_id,
        data,
    };
    let payload = json::to_raw(&envelope)?.get().to_owned();
    db::query!(
        tx,
        "INSERT INTO own_portal.partner_webhook_deliveries
             (event_id, client_id, event_type, itinerary_id, booking_id, payload)
         VALUES ({event_id}, {client_id}, {kind}, nullif({itinerary_id}, ''), nullif({booking_id}, ''),
                 {payload}::text::jsonb)
         RETURNING id"
    )
    .scalar()
    .await
}
