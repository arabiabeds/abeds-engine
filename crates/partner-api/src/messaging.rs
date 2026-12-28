//! The conversation about a booking in the words of v1.

use abeds_booking::{MessageSent, Messages};
use abeds_db::messages;
use abeds_foundation::json::rfc3339;

use crate::booking::milliseconds;
use crate::v1;
use crate::v1::messaging::{Message, MessageList};

pub(crate) fn conversation(messages: Messages, itinerary_id: String) -> MessageList {
    MessageList {
        itinerary_id,
        total_messages: messages.messages.len() as i64,
        execution_time_ms: milliseconds(messages.took),
        messages: messages.messages.into_iter().map(Into::into).collect(),
    }
}

impl From<MessageSent> for v1::messaging::MessageSent {
    fn from(sent: MessageSent) -> Self {
        Self {
            success: true,
            test_mode: sent.is_test,
            message_id: sent.message.message_id.clone(),
            itinerary_id: sent.message.itinerary_id.clone(),
            execution_time_ms: milliseconds(sent.took),
            message: Some(sent.message.into()),
            auto_reply: sent.acknowledgement.map(Into::into),
        }
    }
}

impl From<messages::Message> for Message {
    fn from(message: messages::Message) -> Self {
        Self {
            message_id: message.message_id,
            itinerary_id: message.itinerary_id,
            sender_type: message.sender_type,
            sender_name: message.sender_name,
            message_text: message.text,
            category: message.category,
            created_at: rfc3339(message.created_at),
        }
    }
}
