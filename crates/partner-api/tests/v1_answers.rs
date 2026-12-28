//! Every answer type against the bytes the Go service writes for the same values.
//!
//! The goldens pair a neutral rendering of a random value with Go's body for it. They prove the
//! shapes and the encoding; they say nothing about the logic that fills an answer.

#[path = "v1_goldens.rs"]
mod goldens;

use std::collections::BTreeMap;

use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json::{self, Any};
use abeds_partner_api::v1::{booking, change, content, geography, messaging, meta, search, webhook};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

fn compare<T: DeserializeOwned + Serialize>(name: &str, instances: usize) {
    compare_with(name, instances, |value: T| json::to_body(&value).unwrap());
}

fn compare_with<T: DeserializeOwned>(name: &str, instances: usize, encode: impl Fn(T) -> Vec<u8>) {
    let pairs: Vec<(String, String)> = goldens::json_lines(&format!("answers/{name}.jsonl.gz"));
    assert_eq!(pairs.len(), instances, "{name}");
    for (input, expected) in pairs {
        let value = serde_json::from_str(&input).unwrap_or_else(|error| panic!("{name}: {error}\n{input}"));
        assert_eq!(String::from_utf8(encode(value)).unwrap(), expected, "{name}");
    }
}

#[test]
fn content_answers() {
    compare::<content::PropertyList>("property_list", 200);
    compare::<content::Property>("property", 200);
    compare::<content::RoomList>("room_list", 200);
}

#[test]
fn geography_answers() {
    compare::<geography::RegionList>("region_list", 200);
    compare::<geography::Region>("region", 300);
    compare::<geography::SuggestionList>("autocomplete", 200);
}

#[test]
fn search_answers() {
    compare::<search::Search>("search", 200);
    compare::<search::SearchEvent>("search_event", 150);
}

#[test]
fn booking_answers() {
    compare::<booking::Quote>("quote", 200);
    compare::<booking::Booking>("booking", 200);
    compare::<booking::BookingCreated>("booking_created", 200);
    compare::<booking::BookingList>("booking_list", 150);
    compare::<booking::BookingUpdated>("booking_updated", 200);
    compare::<booking::BookingCancelled>("booking_cancelled", 200);
    compare::<booking::CancelQuote>("cancel_penalties", 200);
}

#[test]
fn change_answers() {
    compare::<change::ChangePreview>("change_preview", 200);
    compare::<change::BookingChanged>("change", 150);
    compare::<change::ChangeList>("change_list", 200);
    compare::<change::ChangeRequested>("change_requested", 200);
    compare::<change::ChangeRequestList>("change_request_list", 200);
    compare::<change::ChangeRequest>("change_request", 200);
}

#[test]
fn messaging_answers() {
    compare::<messaging::NoticeList>("property_notices", 200);
    compare::<messaging::MessageList>("message_list", 200);
    compare::<messaging::MessageSent>("message_sent", 200);
}

#[test]
fn webhook_answers() {
    compare::<webhook::NotificationList>("notification_list", 200);
    compare::<webhook::NotificationSimulated>("notification_simulated", 200);
    compare::<webhook::Subscription>("webhook_subscription", 200);
    compare::<webhook::Unsubscribed>("webhook_unsubscribed", 2);
    compare::<webhook::Delivery>("webhook_delivery", 200);
    compare::<webhook::DeliveryList>("webhook_delivery_list", 200);
    compare_with::<webhook::Event>("webhook_event", 200, |event| json::to_vec(&event).unwrap());
}

#[test]
fn meta_answers() {
    compare::<meta::Stats>("stats", 200);
}

#[test]
fn errors() {
    #[derive(Deserialize)]
    struct Input {
        message: String,
        field: String,
        details: BTreeMap<String, Any>,
    }

    compare_with::<Input>("error", 400, |input| {
        let error = ApiError::new(Code::Conflict, input.message).with_field(input.field);
        input
            .details
            .iter()
            .fold(error, |error, (key, value)| error.with_detail(key, value))
            .to_body()
    });
}
