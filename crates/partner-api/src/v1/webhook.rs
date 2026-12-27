//! The notification journal, and the push subscription with its deliveries: `/webhooks`.
//!
//! They point in opposite directions. A [`Notification`] is what a supplier sent us. A [`Delivery`]
//! is an [`Event`] that we send to the partner's [`Subscription`].

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct NotificationList {
    pub total: i64,
    pub returned: i64,
    pub limit: i64,
    pub offset: i64,
    pub notifications: Vec<Notification>,
}

/// One supplier notification about a booking.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Notification {
    pub notification_id: String,
    pub itinerary_id: String,
    pub event_type: String,
    pub endpoint: String,
    /// `PROCESSED` or `REJECTED`.
    pub status: String,
    pub property_hcn: String,
    /// The document as it came in.
    pub raw_payload: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<Box<RawValue>>,
    pub created_at: String,
}

/// The answer to a simulated supplier notification, which takes the path of a real one.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct NotificationSimulated {
    pub success: bool,
    pub notification_id: String,
    pub itinerary_id: String,
    pub event_type: String,
    pub endpoint: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier_code: String,
    pub property_hcn: String,
    /// What it really did: `hcn_written`, `booking_cancelled`, `message_appended` or `logged_only`.
    pub effects: Vec<String>,
    pub execution_time_ms: i64,
    pub message: String,
    /// See `BookingCancelled`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub retail_settlement: String,
}

/// Where the partner wants its events; one per API key. The secret is sent only when it was just
/// made, so a partner that loses it has to make a new one.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Subscription {
    pub url: String,
    /// Empty means every event type, also those added later. `all_events` says the same.
    pub events: Vec<String>,
    pub all_events: bool,
    pub test_mode: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub secret: String,
    pub secret_rotated_at: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Unsubscribed {
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DeliveryList {
    pub total: i64,
    pub deliveries: Vec<Delivery>,
}

/// One event on its way to a partner, with all its attempts.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Delivery {
    pub delivery_id: i64,
    pub event_id: String,
    pub event_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub itinerary_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub booking_id: String,
    /// `pending`, `delivered` or `failed`.
    pub status: String,
    pub attempts: i64,
    /// Sent only while the delivery is pending.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub next_attempt_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last_attempt_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status_code: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub delivered_at: String,
    /// The delivery this one repeats. The `event_id` stays the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redelivery_of: Option<i64>,
    pub created_at: String,
    pub payload: Option<Box<RawValue>>,
}

/// The body we push to a partner. Its signature covers these bytes, so it is written with
/// `json::to_vec`, without the newline of an answer.
///
/// An event can arrive more than once; a partner recognises it by `event_id`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Event {
    pub event_id: String,
    pub event_type: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub itinerary_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub booking_id: String,
    pub data: Box<RawValue>,
}
