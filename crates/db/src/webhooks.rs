//! `own_portal.partner_webhook_subscriptions` and `partner_webhook_deliveries`: where a client wants to be
//! told about its bookings, and what became of telling it. [`partner_events`](crate::partner_events) queues
//! what has to be told.
//!
//! Every function takes the client whose rows it may touch, except for [`claim_due`] and [`record`], which
//! belong to the work of sending. Only our operators may leave a client open, with `None`.

use std::collections::BTreeMap;
use std::time::Duration;

use abeds_foundation::json;
use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Builder};

use crate::partner_events::{self, Event};
use crate::text_array::TextArray;

/// Sent when a client asks for a test. No subscription can leave it out.
pub const PING: &str = "ping";

/// Where one API key wants its events.
#[derive(Clone, Debug, db::FromRow)]
pub struct Subscription {
    pub url: String,
    /// Empty for every kind of event, also those that are added later.
    #[db(json)]
    pub events: Vec<String>,
    pub is_test: bool,
    pub secret_rotated_at: Timestamp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What signs the deliveries, sealed.
#[derive(Clone, Copy, Debug)]
pub struct SealedSecret<'a> {
    pub nonce: &'a [u8],
    pub ciphertext: &'a [u8],
}

pub async fn subscription(client_id: &str) -> Result<Option<Subscription>> {
    db::query!(
        "SELECT url, coalesce(array_to_json(events), '[]')::text AS events, test_mode AS is_test,
                secret_rotated_at, created_at, updated_at
         FROM own_portal.partner_webhook_subscriptions WHERE client_id = {client_id}"
    )
    .select_one_as()
    .await
}

/// Subscribes a client, or changes where and what it is sent. The secret is stored only for a new
/// subscription. Says whether it is one.
pub async fn subscribe(
    client_id: &str,
    url: &str,
    events: &[String],
    is_test: bool,
    secret: SealedSecret<'_>,
) -> Result<bool> {
    let events = TextArray(events);
    let SealedSecret { nonce, ciphertext } = secret;
    // Only a row that was there before has a transaction that replaced it.
    let is_new = db::query!(
        "INSERT INTO own_portal.partner_webhook_subscriptions
             (client_id, url, events, test_mode, secret_ciphertext, secret_nonce)
         VALUES ({client_id}, {url}, nullif({events}::text[], ARRAY[]::text[]), {is_test}, {ciphertext}, {nonce})
         ON CONFLICT (client_id) DO UPDATE
         SET url = EXCLUDED.url, events = EXCLUDED.events, test_mode = EXCLUDED.test_mode,
             updated_at = now()
         RETURNING xmax = 0"
    )
    .scalar::<bool>()
    .await?;
    Ok(is_new == Some(true))
}

/// `false` when the client has no subscription.
pub async fn change_secret(client_id: &str, secret: SealedSecret<'_>) -> Result<bool> {
    let SealedSecret { nonce, ciphertext } = secret;
    let changed = db::query!(
        "UPDATE own_portal.partner_webhook_subscriptions
         SET secret_ciphertext = {ciphertext}, secret_nonce = {nonce},
             secret_rotated_at = now(), updated_at = now()
         WHERE client_id = {client_id}"
    )
    .update()
    .await?;
    Ok(changed > 0)
}

/// Ends the subscription and gives up what is still to be sent, so that nothing arrives after it. `false`
/// when there was none.
pub async fn unsubscribe(client_id: &str) -> Result<bool> {
    db::transaction(async |tx| {
        let deleted = db::query!(
            tx,
            "DELETE FROM own_portal.partner_webhook_subscriptions WHERE client_id = {client_id}"
        )
        .delete()
        .await?;
        if deleted == 0 {
            return Ok(false);
        }
        db::query!(
            tx,
            "UPDATE own_portal.partner_webhook_deliveries
             SET status = 'failed', last_error = 'subscription removed'
             WHERE client_id = {client_id} AND status = 'pending'"
        )
        .update()
        .await?;
        Ok(true)
    })
    .await
}

/// One event on its way to a client, with all its attempts.
#[derive(Clone, Debug, db::FromRow)]
pub struct Delivery {
    pub id: i64,
    pub client_id: String,
    pub event_id: String,
    pub event_type: String,
    pub itinerary_id: String,
    pub booking_id: String,
    /// The body as it is sent.
    pub payload: String,
    /// `pending`, `delivered` or `failed`.
    pub status: String,
    pub attempts: i32,
    pub next_attempt_at: Timestamp,
    pub last_attempt_at: Option<Timestamp>,
    pub last_status_code: Option<i32>,
    pub last_error: String,
    pub delivered_at: Option<Timestamp>,
    /// The delivery this one repeats.
    pub redelivery_of: Option<i64>,
    pub created_at: Timestamp,
}

/// Which deliveries a list shows. An empty text leaves its field open.
#[derive(Clone, Copy, Debug)]
pub struct Filter<'a> {
    pub client_id: Option<&'a str>,
    pub status: &'a str,
    pub event_type: &'a str,
    pub itinerary_id: &'a str,
}

impl Filter<'_> {
    fn query(&self) -> Builder {
        let Self {
            client_id,
            status,
            event_type,
            itinerary_id,
        } = *self;
        let mut query = db::table("own_portal.partner_webhook_deliveries");
        if let Some(client_id) = client_id {
            query = query.filter(db::raw!("client_id = {client_id}"));
        }
        if !status.is_empty() {
            query = query.filter(db::raw!("status = {status}"));
        }
        if !event_type.is_empty() {
            query = query.filter(db::raw!("event_type = {event_type}"));
        }
        if !itinerary_id.is_empty() {
            query = query.filter(db::raw!("itinerary_id = {itinerary_id}"));
        }
        query
    }
}

fn read(query: Builder) -> Builder {
    query.select([db::raw!(
        "id, client_id, event_id, event_type, coalesce(itinerary_id, '') AS itinerary_id,
         coalesce(booking_id, '') AS booking_id, payload::text AS payload, status, attempts, next_attempt_at,
         last_attempt_at, last_status_code, coalesce(last_error, '') AS last_error, delivered_at,
         redelivery_of, created_at"
    )])
}

pub async fn count(filter: &Filter<'_>) -> Result<u64> {
    filter.query().count().await
}

/// The newest first.
pub async fn page(filter: &Filter<'_>, offset: u64, limit: u64) -> Result<Vec<Delivery>> {
    let query = read(filter.query()).latest("id");
    query.offset(offset).limit(limit).get().await
}

pub async fn delivery(client_id: Option<&str>, id: i64) -> Result<Option<Delivery>> {
    let filter = Filter {
        client_id,
        status: "",
        event_type: "",
        itinerary_id: "",
    };
    read(filter.query().filter(db::raw!("id = {id}"))).first().await
}

/// Queues a delivery once more, as a new one with the same event, whose number it gives. `None` when the
/// client has no such delivery, or no subscription it could go to.
pub async fn redeliver(client_id: Option<&str>, id: i64) -> Result<Option<i64>> {
    db::query!(
        "INSERT INTO own_portal.partner_webhook_deliveries
             (event_id, client_id, event_type, itinerary_id, booking_id, payload, redelivery_of)
         SELECT d.event_id, d.client_id, d.event_type, d.itinerary_id, d.booking_id, d.payload, d.id
         FROM own_portal.partner_webhook_deliveries d
         JOIN own_portal.partner_webhook_subscriptions s ON s.client_id = d.client_id
         WHERE d.id = {id} AND ({client_id}::text IS NULL OR d.client_id = {client_id})
         RETURNING id"
    )
    .scalar()
    .await
}

/// A delivery that this process sends now.
#[derive(Clone, Debug, db::FromRow)]
pub struct Job {
    pub id: i64,
    pub event_id: String,
    pub event_type: String,
    pub url: String,
    pub secret_ciphertext: Vec<u8>,
    pub secret_nonce: Vec<u8>,
    pub payload: String,
    /// With the one that comes now.
    pub attempts: i32,
    pub created_at: Timestamp,
}

/// Takes deliveries that are due, for as long as `lease`. Another process passes over them, so the Go
/// service and this one can send side by side. Nothing is locked while they are sent: when this process
/// dies in between, the lease runs out and they are sent again.
pub async fn claim_due(limit: i64, lease: Duration) -> Result<Vec<Job>> {
    let seconds = lease.as_secs_f64();
    db::query!(
        "WITH due AS (
             SELECT id FROM own_portal.partner_webhook_deliveries
             WHERE status = 'pending' AND next_attempt_at <= now()
             ORDER BY next_attempt_at, id LIMIT {limit} FOR UPDATE SKIP LOCKED
         )
         UPDATE own_portal.partner_webhook_deliveries d
         SET attempts = d.attempts + 1, last_attempt_at = now(),
             next_attempt_at = now() + make_interval(secs => {seconds})
         FROM due, own_portal.partner_webhook_subscriptions s
         WHERE d.id = due.id AND s.client_id = d.client_id
         RETURNING d.id, d.event_id, d.event_type, s.url, s.secret_ciphertext, s.secret_nonce,
                   d.payload::text AS payload, d.attempts, d.created_at"
    )
    .select_as()
    .await
}

/// Writes a ping that is taken already, so that only the caller sends it. `None` when the client has no
/// subscription.
pub async fn ping(client_id: &str, message: &str, lease: Duration) -> Result<Option<Job>> {
    let data = json::to_raw(&BTreeMap::from([("message", message)]))?;
    let event = Event {
        client_id,
        kind: PING,
        itinerary_id: "",
        booking_id: "",
    };
    let seconds = lease.as_secs_f64();
    db::transaction(async |tx| {
        if subscription(client_id).await?.is_none() {
            return Ok(None);
        }
        let id = partner_events::queue(tx, &event, &data).await?;
        db::query!(
            tx,
            "UPDATE own_portal.partner_webhook_deliveries d
             SET attempts = 1, last_attempt_at = now(),
                 next_attempt_at = now() + make_interval(secs => {seconds})
             FROM own_portal.partner_webhook_subscriptions s
             WHERE d.id = {id} AND s.client_id = d.client_id
             RETURNING d.id, d.event_id, d.event_type, s.url, s.secret_ciphertext, s.secret_nonce,
                       d.payload::text AS payload, d.attempts, d.created_at"
        )
        .select_one_as()
        .await
    })
    .await
}

/// What an attempt means for its delivery.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// `delivered`, `pending` for another attempt, or `failed`.
    pub status: &'static str,
    pub next_attempt_at: Timestamp,
    /// `None` when there was no answer.
    pub status_code: Option<u16>,
    pub error: String,
}

pub async fn record(id: i64, outcome: &Outcome) -> Result<()> {
    let (status, next_attempt_at) = (outcome.status, outcome.next_attempt_at);
    let status_code = outcome.status_code.map(i32::from);
    let error: String = outcome.error.chars().take(500).collect();
    db::query!(
        "UPDATE own_portal.partner_webhook_deliveries
         SET status = {status}, next_attempt_at = {next_attempt_at}, last_status_code = {status_code},
             last_error = nullif({error}, ''),
             delivered_at = CASE WHEN {status} = 'delivered' THEN now() ELSE delivered_at END
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}
