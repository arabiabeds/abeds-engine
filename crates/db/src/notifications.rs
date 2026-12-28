//! `own_portal.push_notifications`: what suppliers told us about bookings, as it came in. It is a journal:
//! every notification is written, also one that is not trusted or changes nothing.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Builder};

#[derive(Clone, Debug, db::FromRow)]
pub struct Notification {
    pub notification_id: String,
    pub itinerary_id: String,
    pub event_type: String,
    /// `prod` or `test`.
    pub endpoint: String,
    /// `PROCESSED` or `REJECTED`.
    pub status: String,
    pub hotel_confirmation_number: String,
    /// The document that came in.
    pub payload: String,
    /// The headers it came with, as an object of lists.
    pub headers: Option<String>,
    pub created_at: Timestamp,
}

/// Its time is the moment it is written, whatever the notification says.
pub async fn write(notification: &Notification) -> Result<()> {
    let Notification {
        notification_id,
        itinerary_id,
        event_type,
        endpoint,
        status,
        hotel_confirmation_number,
        payload,
        headers,
        ..
    } = notification;
    db::query!(
        "INSERT INTO own_portal.push_notifications
             (notification_id, itinerary_id, event_type, endpoint, status, property_hcn, raw_payload, headers, created_at)
         VALUES ({notification_id}, {itinerary_id}, {event_type}, {endpoint}, {status},
                 {hotel_confirmation_number}, {payload}::text::jsonb, {headers}::text::jsonb, now())"
    )
    .insert()
    .await?;
    Ok(())
}

/// Which notifications a list shows. An empty text leaves its field open.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    /// `None` for an operator. A client sees only what is about its own bookings, because the documents
    /// name guests.
    pub client_id: Option<&'a str>,
    pub event_type: &'a str,
    pub itinerary_id: &'a str,
    pub endpoint: &'a str,
    pub status: &'a str,
}

impl Filter<'_> {
    fn query(&self) -> Builder {
        let Self {
            event_type,
            itinerary_id,
            endpoint,
            status,
            ..
        } = *self;
        let mut query = db::table("own_portal.push_notifications");
        if let Some(client_id) = self.client_id {
            query = query.filter(db::raw!(
                "itinerary_id IN (SELECT itinerary_id FROM own_portal.bookings WHERE client_id = {client_id})"
            ));
        }
        if !event_type.is_empty() {
            query = query.filter(db::raw!("event_type = {event_type}"));
        }
        if !itinerary_id.is_empty() {
            query = query.filter(db::raw!("itinerary_id = {itinerary_id}"));
        }
        if !endpoint.is_empty() {
            query = query.filter(db::raw!("lower(endpoint) = lower({endpoint})"));
        }
        if !status.is_empty() {
            query = query.filter(db::raw!("upper(status) = upper({status})"));
        }
        query
    }
}

pub async fn count(filter: &Filter<'_>) -> Result<u64> {
    filter.query().count().await
}

/// The newest first.
pub async fn page(filter: &Filter<'_>, offset: u64, limit: u64) -> Result<Vec<Notification>> {
    let columns = db::raw!(
        "notification_id, coalesce(itinerary_id, '') AS itinerary_id, event_type,
         coalesce(endpoint, 'prod') AS endpoint, coalesce(status, 'PROCESSED') AS status,
         coalesce(property_hcn, '') AS hotel_confirmation_number, raw_payload::text AS payload,
         headers::text AS headers, coalesce(created_at, to_timestamp(0)) AS created_at"
    );
    let query = filter.query().select([columns]);
    let query = query.latest("created_at").latest("notification_id");
    query.offset(offset).limit(limit).get().await
}
