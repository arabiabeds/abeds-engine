//! What a hotel tells a booking and what the partner writes to it.

use serde::{Deserialize, Serialize};

/// The notices of one booking.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct NoticeList {
    pub itinerary_id: String,
    pub execution_time_ms: i64,
    pub notifications: Vec<Notice>,
}

/// Practical information about the stay.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Notice {
    pub notification_id: String,
    /// `CHECKIN_INSTRUCTION`, `PARKING_INFO` or `KEY_CODE`.
    pub r#type: String,
    pub title: String,
    pub content: String,
    pub issued_at: String,
}

/// The conversation of one booking, oldest message first.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct MessageList {
    pub itinerary_id: String,
    pub total_messages: i64,
    pub execution_time_ms: i64,
    pub messages: Vec<Message>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Message {
    pub message_id: String,
    pub itinerary_id: String,
    /// `GUEST`, `PROPERTY` or `SYSTEM`. A partner can only write as `GUEST`; the other two are the
    /// hotel's and ours.
    pub sender_type: String,
    pub sender_name: String,
    pub message_text: String,
    /// `GENERAL`, `CHECKIN`, `ROOM_REQUEST`, `TRANSFER` or `SPECIAL_REQUEST`.
    pub category: String,
    pub created_at: String,
}

/// The answer to a message that was sent.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct MessageSent {
    pub success: bool,
    pub test_mode: bool,
    pub message_id: String,
    pub itinerary_id: String,
    pub execution_time_ms: i64,
    pub message: Option<Message>,
    /// The acknowledgement we write in the hotel's name, not an answer from the hotel. `null` when
    /// there is none.
    pub auto_reply: Option<Message>,
}
