//! The conversation about a booking, as its client reads and writes it.
//!
//! No message leaves us. It is stored, and an acknowledgement is written in the name of the property, which
//! knows nothing of it.

use std::time::{Duration, Instant};

use abeds_db::bookings::Booking;
use abeds_db::messages::{self, Message};
use abeds_db::suppliers::Capability;
use abeds_foundation::error::ApiError;
use jiff::{SignedDuration, Timestamp, ToSpan as _};
use serde::Deserialize;

use crate::failure::failed;
use crate::quote::random_hex;
use crate::stay::invalid;
use crate::{BookingService, Buyer};

const MAX_TEXT: usize = 2000;
/// The most characters its column takes.
pub(crate) const MAX_SENDER_NAME: usize = 128;

pub(crate) const GENERAL: &str = "GENERAL";
pub(crate) const CHECKIN: &str = "CHECKIN";
const CATEGORIES: [&str; 5] = [GENERAL, CHECKIN, "ROOM_REQUEST", "TRANSFER", "SPECIAL_REQUEST"];

const GUEST: &str = "GUEST";
pub(crate) const PROPERTY: &str = "PROPERTY";
pub(crate) const SYSTEM: &str = "SYSTEM";

/// The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewMessage {
    pub message_text: String,
    /// One of the categories, or empty for a general message.
    pub category: String,
    /// `GUEST` when it is empty. Only the portal may write as somebody else.
    pub sender_type: String,
    /// The lead guest when it is empty.
    pub sender_name: String,
}

#[derive(Clone, Debug)]
pub struct Messages {
    pub messages: Vec<Message>,
    pub took: Duration,
}

#[derive(Clone, Debug)]
pub struct MessageSent {
    pub message: Message,
    /// What we answer in the name of the property. `None` for a message that is not the guest's.
    pub acknowledgement: Option<Message>,
    /// Nothing was stored.
    pub is_test: bool,
    pub took: Duration,
}

impl BookingService {
    pub async fn messages(&self, buyer: &Buyer, itinerary_id: &str) -> Result<Messages, ApiError> {
        let started = Instant::now();
        let messages = if buyer.tests(itinerary_id) {
            made_up(itinerary_id, (self.clock)())
        } else {
            let booking = self.get(buyer, itinerary_id).await?.booking;
            self.require(buyer, &booking, Capability::HotelMessaging).await?;
            let messages = messages::of_booking(itinerary_id).await;
            messages.map_err(|error| failed("message lookup failed", &error))?
        };
        Ok(Messages {
            messages,
            took: started.elapsed(),
        })
    }

    pub async fn send_message(
        &self,
        buyer: &Buyer,
        itinerary_id: &str,
        message: &NewMessage,
    ) -> Result<MessageSent, ApiError> {
        let started = Instant::now();
        let wanted = message.checked(buyer)?;
        let booking = self.get(buyer, itinerary_id).await?.booking;
        self.require(buyer, &booking, Capability::HotelMessaging).await?;

        let now = (self.clock)();
        let message_id = || match buyer.is_test {
            true => format!("TEST-msg-{}", random_hex::<4>()),
            false => format!("msg_{}", random_hex::<5>()),
        };
        let message = Message {
            message_id: message_id(),
            itinerary_id: itinerary_id.to_owned(),
            sender_name: match wanted.sender_name {
                name if name.is_empty() => guest_of(&booking),
                name => name,
            },
            created_at: now,
            ..wanted
        };
        let mut acknowledgement = (message.sender_type == GUEST).then(|| Message {
            message_id: message_id(),
            ..acknowledgement(&message, &booking.property_name)
        });
        if !buyer.is_test {
            let written = messages::write(&message).await;
            written.map_err(|error| failed("failed to store the message", &error))?;
            if let Some(answer) = &acknowledgement
                && let Err(error) = messages::write(answer).await
            {
                tracing::warn!(%error, itinerary_id, "a message has no acknowledgement");
                acknowledgement = None;
            }
        }
        Ok(MessageSent {
            message,
            acknowledgement,
            is_test: buyer.is_test,
            took: started.elapsed(),
        })
    }
}

impl NewMessage {
    /// The message as far as it does not depend on its booking.
    fn checked(&self, buyer: &Buyer) -> Result<Message, ApiError> {
        let text = self.message_text.trim();
        if text.is_empty() {
            return Err(invalid("message_text", "message_text is required"));
        }
        if text.chars().count() > MAX_TEXT {
            let message = format!("message_text must be 1-{MAX_TEXT} characters");
            return Err(invalid("message_text", message));
        }
        let category = stated(&self.category, GENERAL);
        if !CATEGORIES.contains(&&*category) {
            let message = format!("category must be one of {}", CATEGORIES.join(", "));
            return Err(invalid("category", message));
        }
        let sender_type = stated(&self.sender_type, GUEST);
        if ![GUEST, PROPERTY, SYSTEM].contains(&&*sender_type) {
            let message = "sender_type must be GUEST, PROPERTY or SYSTEM";
            return Err(invalid("sender_type", message));
        }
        // A client that writes as the property would put words in its mouth.
        if buyer.client_id.is_some() && sender_type != GUEST {
            let message = "a partner credential may only send sender_type GUEST";
            return Err(invalid("sender_type", message));
        }
        let sender_name = self.sender_name.trim();
        if sender_name.chars().count() > MAX_SENDER_NAME {
            let message = format!("sender_name is limited to {MAX_SENDER_NAME} characters");
            return Err(invalid("sender_name", message));
        }
        Ok(Message {
            message_id: String::new(),
            itinerary_id: String::new(),
            sender_type,
            sender_name: sender_name.to_owned(),
            text: text.to_owned(),
            category,
            created_at: Timestamp::UNIX_EPOCH,
        })
    }
}

fn stated(word: &str, instead: &str) -> String {
    match word.trim() {
        "" => instead.to_owned(),
        word => word.to_uppercase(),
    }
}

fn guest_of(booking: &Booking) -> String {
    let name = format!("{} {}", booking.guest_first_name, booking.guest_last_name);
    match name.trim() {
        "" => "Guest".to_owned(),
        name => name.to_owned(),
    }
}

fn acknowledgement(message: &Message, property_name: &str) -> Message {
    let property = match property_name {
        "" => "The property",
        name => name,
    };
    let first_name = message.sender_name.split(' ').next().unwrap_or_default();
    Message {
        sender_type: PROPERTY.to_owned(),
        sender_name: format!("{property} Front Desk"),
        text: format!(
            "Thank you, {first_name}. {property} has received your request and noted it on itinerary {}.",
            message.itinerary_id
        ),
        created_at: message.created_at + 1.second(),
        ..message.clone()
    }
}

/// The same conversation for every test booking.
fn made_up(itinerary_id: &str, now: Timestamp) -> Vec<Message> {
    let begin = now - SignedDuration::from_hours(20);
    let message = |number, minutes, sender_type: &str, sender_name: &str, category: &str, text: &str| Message {
        message_id: format!("TEST-msg-{number:04}"),
        itinerary_id: itinerary_id.to_owned(),
        sender_type: sender_type.to_owned(),
        sender_name: sender_name.to_owned(),
        text: text.to_owned(),
        category: category.to_owned(),
        created_at: begin + SignedDuration::from_mins(minutes),
    };
    let desk = "ArabiaBeds Sandbox Hotel Front Desk";
    let question = "We will arrive around 22:00, is late check-in possible?";
    let answer = "Certainly. Reception is staffed 24 hours; your room will be held for a late arrival.";
    let note = "Check-in instructions were sent to the guest email.";
    vec![
        message(1, 0, GUEST, "Test Test", CHECKIN, question),
        message(2, 11, PROPERTY, desk, CHECKIN, answer),
        message(3, 35, SYSTEM, "abeds", GENERAL, note),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn the_acknowledgement_comes_after_what_it_answers() {
        let request = Message {
            message_id: "msg_1".to_owned(),
            itinerary_id: "1088".to_owned(),
            sender_type: GUEST.to_owned(),
            sender_name: "Ann Doe".to_owned(),
            text: "A cot, please.".to_owned(),
            category: CHECKIN.to_owned(),
            created_at: moment("2027-01-01T23:59:59Z"),
        };
        let answer = acknowledgement(&request, "");
        assert_eq!(answer.created_at, moment("2027-01-02T00:00:00Z"));
        assert_eq!(answer.sender_name, "The property Front Desk");
        let text = "Thank you, Ann. The property has received your request and noted it on itinerary 1088.";
        assert_eq!(answer.text, text);
    }

    #[test]
    fn the_made_up_conversation_is_of_yesterday() {
        let messages = made_up("TEST-1", moment("2027-01-02T10:00:00Z"));
        let times: Vec<Timestamp> = messages.iter().map(|message| message.created_at).collect();
        let expected = ["2027-01-01T14:00:00Z", "2027-01-01T14:11:00Z", "2027-01-01T14:35:00Z"];
        assert_eq!(times, expected.map(moment));
    }
}
