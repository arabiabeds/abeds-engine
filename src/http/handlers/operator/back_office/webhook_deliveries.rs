//! What the servers of our clients were told, and whether they took it.

use abeds_db::webhooks::{Delivery, Filter};
use abeds_foundation::json::whole_seconds;
use abeds_webhooks::Webhooks;
use jiff::Timestamp;
use laravel::prelude::*;
use serde::Serialize;

use super::Wanted;
use crate::http::answers::{ok, refused};

const MOST: i64 = 250;

#[laravel::query]
pub struct About {
    #[default]
    event_type: String,
    #[default]
    itinerary_id: String,
}

#[derive(Serialize)]
struct Deliveries {
    total: u64,
    limit: i64,
    offset: i64,
    deliveries: Vec<Shown>,
}

/// A delivery without its body, which is the booking as its client reads it.
#[derive(Serialize)]
pub(super) struct Shown {
    id: i64,
    event_id: String,
    /// The key of the client, masked: it opens the client's account.
    client: String,
    event_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    itinerary_id: String,
    status: String,
    attempts: i32,
    /// Only while it is still to be sent.
    #[serde(serialize_with = "whole_seconds", skip_serializing_if = "Option::is_none")]
    next_attempt_at: Option<Timestamp>,
    #[serde(serialize_with = "whole_seconds", skip_serializing_if = "Option::is_none")]
    last_attempt_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_status_code: Option<i32>,
    #[serde(skip_serializing_if = "String::is_empty")]
    last_error: String,
    #[serde(serialize_with = "whole_seconds", skip_serializing_if = "Option::is_none")]
    delivered_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    redelivery_of: Option<i64>,
    #[serde(serialize_with = "whole_seconds")]
    created_at: Timestamp,
}

pub async fn index(
    webhooks: Inject<Webhooks>,
    Query(wanted): Query<Wanted>,
    Query(about): Query<About>,
) -> laravel::Result<Response> {
    let (offset, limit) = (wanted.offset(), wanted.limit(MOST));
    let filter = Filter {
        client_id: None,
        status: wanted.status(),
        event_type: about.event_type.trim(),
        itinerary_id: about.itinerary_id.trim(),
    };
    let deliveries = webhooks.deliveries(&filter, offset, limit).await.map_err(refused)?;
    ok(&Deliveries {
        total: deliveries.total,
        limit,
        offset,
        deliveries: deliveries.deliveries.into_iter().map(Shown::from).collect(),
    })
}

impl From<Delivery> for Shown {
    fn from(delivery: Delivery) -> Self {
        Self {
            id: delivery.id,
            event_id: delivery.event_id,
            client: masked(&delivery.client_id),
            event_type: delivery.event_type,
            itinerary_id: delivery.itinerary_id,
            next_attempt_at: (delivery.status == "pending").then_some(delivery.next_attempt_at),
            status: delivery.status,
            attempts: delivery.attempts,
            last_attempt_at: delivery.last_attempt_at,
            last_status_code: delivery.last_status_code,
            last_error: delivery.last_error,
            delivered_at: delivery.delivered_at,
            redelivery_of: delivery.redelivery_of,
            created_at: delivery.created_at,
        }
    }
}

/// Enough of a key to tell two clients apart.
fn masked(key: &str) -> String {
    let key: Vec<char> = key.chars().collect();
    match key.len() {
        length @ ..=8 => "*".repeat(length),
        length => key[..4].iter().chain(&['.'; 3]).chain(&key[length - 4..]).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::masked;

    #[test]
    fn a_short_key_is_not_shown_at_all() {
        assert_eq!(masked("12345678"), "********");
        assert_eq!(masked("123456789"), "1234...6789");
    }
}
