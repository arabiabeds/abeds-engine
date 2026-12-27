//! What a supplier tells us about a booking of its own accord, and what follows from it.
//!
//! Every notice is written to a journal first, whatever comes of it. Then it does one thing at most: the
//! hotel's confirmation number is stored, the booking is cancelled, or a message is added to the conversation
//! about it.
//!
//! So far the notices come from clients that try out what they do about one. The path is the one a real
//! notice takes, with real effects. So a client can only name a booking of its own, and a test credential,
//! whose bookings are made up, cannot do it at all.

use std::time::{Duration, Instant};

use abeds_db::bookings::{self, Booking};
use abeds_db::cancellations;
use abeds_db::messages::{self, Message};
use abeds_db::notifications::{self, Notification};
use abeds_db::suppliers::Capability;
use abeds_foundation::error::ApiError;
use abeds_foundation::json::rfc3339;
use jiff::Timestamp;
use laravel::db;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::failure::failed;
use crate::messages::{CHECKIN, GENERAL, MAX_SENDER_NAME, PROPERTY, SYSTEM};
use crate::quote::random_hex;
use crate::stay::invalid;
use crate::{BookingService, Buyer};

const CONFIRMED_BY_SUPPLIER: &str = "itinerary.supplier.confirm";
const STATUS_CHANGED: &str = "itinerary.booking.status_change";
const MESSAGE: &str = "itinerary.property.message";
const CANCELLED: &str = "itinerary.cancel";
const CHECKIN_INSTRUCTIONS: &str = "itinerary.checkin.instructions";

/// In the order of the documentation.
const KINDS: [&str; 7] = [
    CONFIRMED_BY_SUPPLIER,
    STATUS_CHANGED,
    MESSAGE,
    "itinerary.agent.confirm",
    "itinerary.change",
    CANCELLED,
    CHECKIN_INSTRUCTIONS,
];

/// As long as the column.
const MAX_CONFIRMATION_NUMBER: usize = 255;

/// A notice as a client makes it up. Its fields are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Simulation {
    /// A confirmation of the supplier when it is empty.
    pub event_type: String,
    pub itinerary_id: String,
    /// For a change of the status: `CONFIRMED` when it is empty, `CANCELLED` or `PENDING`.
    pub status: String,
    /// For a confirmation; one is made up when it is empty.
    pub property_hcn: String,
    pub sender_name: String,
    pub message_text: String,
    /// `test` when it is empty, or `prod`. It only marks the entry of the journal.
    pub endpoint: String,
}

#[derive(Clone, Debug)]
pub struct Received {
    pub notification: Notification,
    pub supplier_code: String,
    pub effect: Effect,
    pub took: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    ConfirmationNumberWritten,
    BookingCancelled,
    MessageAdded,
    /// It is in the journal and changed nothing else.
    None,
}

impl Effect {
    /// Its name in the answer.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ConfirmationNumberWritten => "hcn_written",
            Self::BookingCancelled => "booking_cancelled",
            Self::MessageAdded => "message_appended",
            Self::None => "logged_only",
        }
    }
}

/// A notice that was read, as far as something follows from it.
enum Notice {
    Confirmed { number: String },
    Status(String),
    Message { sender_name: String, text: String },
    Cancelled,
    CheckinInstructions { text: String },
    Other,
}

impl BookingService {
    pub async fn simulate(&self, buyer: &Buyer, simulation: &Simulation) -> Result<Received, ApiError> {
        if buyer.is_test {
            let message = "webhook simulation is not available to sandbox (mode=test) credentials";
            return Err(ApiError::forbidden(message));
        }
        let kind = match simulation.event_type.trim() {
            "" => CONFIRMED_BY_SUPPLIER,
            kind => kind,
        };
        if !KINDS.contains(&kind) {
            let message = format!("unknown event_type {kind}; allowed: {}", KINDS.join(", "));
            return Err(invalid("event_type", message));
        }
        let itinerary_id = simulation.itinerary_id.trim();
        if itinerary_id.is_empty() {
            return Err(invalid("itinerary_id", "itinerary_id is required"));
        }
        let booking = self.get(buyer, itinerary_id).await?.booking;
        self.require(buyer, &booking, Capability::WebhookSimulation).await?;
        if kind == CONFIRMED_BY_SUPPLIER {
            self.require(buyer, &booking, Capability::ConfirmationNumbers).await?;
        }
        let endpoint = match &*simulation.endpoint.trim().to_lowercase() {
            "" | "test" => "test",
            "prod" => "prod",
            _ => return Err(invalid("endpoint", "endpoint must be prod or test")),
        };
        let notice = simulation.notice(kind)?;
        self.receive(&booking, kind, endpoint, &notice).await
    }

    async fn receive(
        &self,
        booking: &Booking,
        kind: &str,
        endpoint: &str,
        notice: &Notice,
    ) -> Result<Received, ApiError> {
        let started = Instant::now();
        let notification = Notification {
            notification_id: format!("sim_{}", random_hex::<5>()),
            itinerary_id: booking.itinerary_id.clone(),
            event_type: kind.to_owned(),
            endpoint: endpoint.to_owned(),
            status: "PROCESSED".to_owned(),
            hotel_confirmation_number: match notice {
                Notice::Confirmed { number } => number.clone(),
                _ => String::new(),
            },
            payload: document(kind, &booking.itinerary_id, notice, (self.clock)()).to_string(),
            headers: Some(headers()),
            created_at: (self.clock)(),
        };
        let effect = async {
            notifications::write(&notification).await?;
            self.act_on(booking, notice).await
        };
        let effect = effect.await;
        Ok(Received {
            notification,
            supplier_code: booking.supplier_code.clone(),
            effect: effect.map_err(|error| failed("simulated webhook delivery failed", &error))?,
            took: started.elapsed(),
        })
    }

    async fn act_on(&self, booking: &Booking, notice: &Notice) -> laravel::Result<Effect> {
        let itinerary_id = &*booking.itinerary_id;
        match notice {
            Notice::Confirmed { number } => {
                self.write_confirmation_number(itinerary_id, number).await?;
                Ok(Effect::ConfirmationNumberWritten)
            }
            Notice::Cancelled => {
                self.end(itinerary_id).await?;
                Ok(Effect::BookingCancelled)
            }
            Notice::Status(status) if status == "CANCELLED" => {
                self.end(itinerary_id).await?;
                Ok(Effect::BookingCancelled)
            }
            Notice::Message { sender_name, text } => {
                self.add_message(itinerary_id, PROPERTY, sender_name, GENERAL, text)
                    .await
            }
            Notice::CheckinInstructions { text } => {
                self.add_message(itinerary_id, SYSTEM, "abeds", CHECKIN, text).await
            }
            Notice::Status(_) | Notice::Other => Ok(Effect::None),
        }
    }

    /// The number is what confirms a booking that was waiting for its hotel.
    async fn write_confirmation_number(&self, itinerary_id: &str, number: &str) -> laravel::Result<()> {
        db::transaction(async |tx| {
            let Some(before) = bookings::lock(tx, itinerary_id, None).await? else {
                return Ok(());
            };
            bookings::write_confirmation_number(tx, &before.booking_id, number).await?;
            if before.hotel_confirmation_number != number {
                self.tell_now(tx, "booking.hcn_updated", itinerary_id).await?;
            }
            if before.status == "PENDING" {
                bookings::confirm(tx, &before.booking_id).await?;
                self.tell_now(tx, "booking.confirmed", itinerary_id).await?;
            }
            Ok(())
        })
        .await
    }

    async fn end(&self, itinerary_id: &str) -> laravel::Result<()> {
        db::transaction(async |tx| {
            let Some(before) = bookings::lock(tx, itinerary_id, None).await? else {
                return Ok(());
            };
            // What is still being booked, or never was, cannot be cancelled.
            if ["BOOKING", "FAILED"].contains(&&*before.status) {
                return Ok(());
            }
            cancellations::cancel_all(tx, &before.booking_id).await?;
            self.tell_cancelled(tx, &before, None).await
        })
        .await
    }

    async fn add_message(
        &self,
        itinerary_id: &str,
        sender_type: &str,
        sender_name: &str,
        category: &str,
        text: &str,
    ) -> laravel::Result<Effect> {
        let message = Message {
            message_id: format!("msg_push_{}", random_hex::<5>()),
            itinerary_id: itinerary_id.to_owned(),
            sender_type: sender_type.to_owned(),
            sender_name: sender_name.to_owned(),
            text: text.to_owned(),
            category: category.to_owned(),
            created_at: (self.clock)(),
        };
        messages::write(&message).await?;
        Ok(Effect::MessageAdded)
    }
}

impl Simulation {
    fn notice(&self, kind: &str) -> Result<Notice, ApiError> {
        let text = |instead: &str| match self.message_text.trim() {
            "" => instead.to_owned(),
            text => text.to_owned(),
        };
        Ok(match kind {
            CONFIRMED_BY_SUPPLIER => {
                let number = match self.property_hcn.trim() {
                    "" => format!("HCN-{}", random_hex::<3>().to_uppercase()),
                    number => number.to_owned(),
                };
                if number.chars().count() > MAX_CONFIRMATION_NUMBER {
                    let message = format!("property_hcn is limited to {MAX_CONFIRMATION_NUMBER} characters");
                    return Err(invalid("property_hcn", message));
                }
                Notice::Confirmed { number }
            }
            STATUS_CHANGED => match &*self.status.trim().to_uppercase() {
                "" => Notice::Status("CONFIRMED".to_owned()),
                status @ ("CONFIRMED" | "CANCELLED" | "PENDING") => Notice::Status(status.to_owned()),
                _ => return Err(invalid("status", "status must be CONFIRMED, CANCELLED or PENDING")),
            },
            MESSAGE => {
                let sender_name = match self.sender_name.trim() {
                    "" => "Front Desk",
                    name => name,
                };
                if sender_name.chars().count() > MAX_SENDER_NAME {
                    let message = format!("sender_name is limited to {MAX_SENDER_NAME} characters");
                    return Err(invalid("sender_name", message));
                }
                Notice::Message {
                    sender_name: sender_name.to_owned(),
                    text: text("Your room will be ready from 15:00."),
                }
            }
            CANCELLED => Notice::Cancelled,
            CHECKIN_INSTRUCTIONS => Notice::CheckinInstructions {
                text: text("Reception is on the ground floor and staffed 24 hours. Bring photo ID."),
            },
            _ => Notice::Other,
        })
    }
}

/// The notice in the form in which Expedia sends one.
fn document(kind: &str, itinerary_id: &str, notice: &Notice, now: Timestamp) -> Value {
    let mut document = json!({
        "event_id": format!("evt_{}", random_hex::<6>()),
        "event_type": kind,
        "event_time": rfc3339(now),
        "itinerary_id": itinerary_id,
        "affiliate_reference_id": format!("abeds-{itinerary_id}"),
        "links": {"retrieve": {"method": "GET", "href": format!("/v3/itineraries/{itinerary_id}")}},
    });
    match notice {
        Notice::Confirmed { number } => {
            document["property_hcn"] = json!(number);
            document["rooms"] = json!([{"id": "1", "confirmation_id": {"expedia": itinerary_id, "property": number}}]);
        }
        Notice::Status(status) => document["status"] = json!(status),
        Notice::Message { sender_name, text } => {
            document["sender_name"] = json!(sender_name);
            document["message_text"] = json!(text);
        }
        Notice::Cancelled => document["status"] = json!("CANCELLED"),
        Notice::CheckinInstructions { text } => document["message_text"] = json!(text),
        Notice::Other => {}
    }
    document
}

/// What tells a made-up notice in the journal from a real one.
fn headers() -> String {
    json!({
        "X-Abeds-Simulated": ["true"],
        "Content-Type": ["application/json"],
        "User-Agent": ["abeds-webhook-simulator/1.0"],
    })
    .to_string()
}
