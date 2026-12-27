//! Answers recorded from the Go router and handlers, read into the types and written again.
//!
//! The recordings hold bodies with ids, times and prices replaced by markers. Reading and writing
//! again proves that no field, order or format is lost, not that Rust fills the same values.

#[path = "v1_goldens.rs"]
mod goldens;

use std::collections::BTreeMap;

use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json::{self, Any};
use abeds_partner_api::v1::{booking, change, content, geography, messaging, meta, search, webhook};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Exchange {
    name: String,
    head: String,
    body: String,
    #[serde(default)]
    coding: String,
}

impl Exchange {
    fn status(&self) -> u16 {
        self.head.split(' ').nth(1).unwrap().parse().unwrap()
    }
}

fn rewrite<T: DeserializeOwned + Serialize>(body: &str) -> Vec<u8> {
    let value: T = serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}\n{body}"));
    json::to_body(&value).unwrap()
}

/// Reads an error answer and checks that its code stands for its status.
fn read_error(status: u16, body: &str) -> ApiError {
    #[derive(Deserialize)]
    struct Envelope {
        error: Fields,
    }
    #[derive(Deserialize)]
    struct Fields {
        code: Code,
        message: String,
        #[serde(default)]
        field: String,
        #[serde(default)]
        details: BTreeMap<String, Any>,
    }

    let Envelope { error } = serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}\n{body}"));
    assert_eq!(error.code.status(), status, "{body}");
    error.details.iter().fold(
        ApiError::new(error.code, error.message).with_field(error.field),
        |answer, (key, value)| answer.with_detail(key, value),
    )
}

fn assert_same(written: Vec<u8>, recorded: &str, name: &str) {
    assert_eq!(String::from_utf8(written).unwrap(), recorded, "{name}");
}

#[test]
fn handler_answers() {
    let exchanges: Vec<Exchange> = goldens::json_lines("http_answers.jsonl");
    let mut compared = 0;
    for exchange in &exchanges {
        let (name, body) = (exchange.name.as_str(), exchange.body.as_str());
        let written = match name {
            "property_raw" => continue, // the stored document, passed through unchanged
            "legacy_search" | "legacy_search_get" => continue, // compared where the search is: parity/goldens/search
            "health" => rewrite::<meta::Health>(body),
            _ if exchange.status() >= 400 => read_error(exchange.status(), body).to_body(),
            "stats" => rewrite::<meta::Stats>(body),
            "fx_rates" => rewrite::<meta::FxRates>(body),
            "property_list" | "property_list_empty" => rewrite::<content::PropertyList>(body),
            "property" => rewrite::<content::Property>(body),
            "room_list" => rewrite::<content::RoomList>(body),
            "region_list" => rewrite::<geography::RegionList>(body),
            "region" | "region_plain" => rewrite::<geography::Region>(body),
            "autocomplete" => rewrite::<geography::SuggestionList>(body),
            "search_by_property" | "search_by_location" => rewrite::<search::Search>(body),
            "search_stream" | "search_stream_failed" => rewrite_stream(body),
            "test_booking" => rewrite::<booking::Booking>(body),
            "test_notices" => rewrite::<messaging::NoticeList>(body),
            "test_messages" => rewrite::<messaging::MessageList>(body),
            "test_message_sent" => rewrite::<messaging::MessageSent>(body),
            "test_changes" => rewrite::<change::ChangeList>(body),
            "test_change_requests" => rewrite::<change::ChangeRequestList>(body),
            "test_cancel_penalties" => rewrite::<booking::CancelQuote>(body),
            "test_cancel" => rewrite::<booking::BookingCancelled>(body),
            "webhook_put" | "webhook_put_again" | "webhook_get" | "webhook_rotate" => {
                rewrite::<webhook::Subscription>(body)
            }
            "webhook_deliveries" => rewrite::<webhook::DeliveryList>(body),
            "webhook_redeliver" => rewrite::<webhook::Delivery>(body),
            "webhook_delete" => rewrite::<webhook::Unsubscribed>(body),
            _ => panic!("no type for {name}"),
        };
        assert_same(written, body, name);
        compared += 1;
    }
    assert_eq!(compared, exchanges.len() - 3);
}

fn rewrite_stream(body: &str) -> Vec<u8> {
    body.split_inclusive("\n\n")
        .flat_map(|frame| {
            let data = frame.split_once("data: ").unwrap().1;
            if frame.starts_with("event: error") {
                search::error_frame(&read_error(500, data)).unwrap()
            } else {
                serde_json::from_str::<search::SearchEvent>(data)
                    .unwrap()
                    .to_frame()
                    .unwrap()
            }
        })
        .collect()
}

#[test]
fn error_envelopes() {
    let mut compared = 0;
    for exchange in goldens::json_lines::<Exchange>("http_behaviour.jsonl") {
        // Go escapes a byte that is not UTF-8, and a Rust string cannot hold one.
        if exchange.name == "path_bad_utf8" || !exchange.coding.is_empty() {
            continue;
        }
        if exchange.status() >= 400 && exchange.body.starts_with('{') {
            let error = read_error(exchange.status(), &exchange.body);
            assert_same(error.to_body(), &exchange.body, &exchange.name);
            compared += 1;
        }
    }
    assert_eq!(compared, 44);
}

#[derive(Deserialize)]
struct Call {
    step: String,
    request: String,
    #[serde(default)]
    status: u16,
    #[serde(default)]
    body: String,
}

/// Puts plain values where the recording has markers, so that the body is JSON again.
fn without_markers(body: &str) -> String {
    [
        ("\"line<n>\"", "\"line1\""),
        ("<n>", "7"),
        ("<ts>", "T"),
        ("<date>", "D"),
        ("<id>", "ID"),
        ("<test-id>", "TEST"),
    ]
    .iter()
    .fold(body.to_owned(), |body, (marker, value)| body.replace(marker, value))
}

#[test]
fn booking_worlds() {
    let worlds: BTreeMap<String, BTreeMap<String, Vec<Call>>> =
        serde_json::from_str(&goldens::read("partner_http.json.gz")).unwrap();
    let mut compared = 0;
    for (world, call) in worlds
        .iter()
        .flat_map(|(world, routes)| routes.values().flatten().map(move |call| (world, call)))
    {
        if call.request.starts_with("skipped") {
            continue;
        }
        // Only the recording's fake store answers a nil list; the database one starts from an empty list.
        let body = without_markers(&call.body).replace("\"messages\":null", "\"messages\":[]");
        let written = match call.step.trim_start_matches("synthetic_") {
            _ if call.status >= 400 => read_error(call.status, &body).to_body(),
            "get" | "get_after" => rewrite::<booking::Booking>(&body),
            "list" | "list_filtered" | "client_reference_list" => rewrite::<booking::BookingList>(&body),
            "penalties" | "penalties_after" => rewrite::<booking::CancelQuote>(&body),
            "cancel" | "cancel_replay" => rewrite::<booking::BookingCancelled>(&body),
            "update" => rewrite::<booking::BookingUpdated>(&body),
            "create" | "create_replay" => rewrite::<booking::BookingCreated>(&body),
            "quote" | "prebook" | "hold" => rewrite::<booking::Quote>(&body),
            "messages" => rewrite::<messaging::MessageList>(&body),
            "changes" => rewrite::<change::ChangeList>(&body),
            "change" => rewrite::<change::BookingChanged>(&body),
            "change_preview" | "change_preview_prebook" => rewrite::<change::ChangePreview>(&body),
            "change_request" => rewrite::<change::ChangeRequested>(&body),
            "change_requests" => rewrite::<change::ChangeRequestList>(&body),
            step => panic!("no type for {step}"),
        };
        assert_same(written, &body, &format!("{world}: {}", call.request));
        compared += 1;
    }
    assert_eq!(compared, 780);
}

/// This recording has its keys sorted, so the order of the fields is not compared.
#[test]
fn partner_searches() {
    let answers: BTreeMap<String, String> = serde_json::from_str(&goldens::read("act_as.json.gz")).unwrap();
    let same = |written: Vec<u8>, name: &str| {
        let written: Any = serde_json::from_slice(&written).unwrap();
        assert_eq!(written, serde_json::from_str(&answers[name]).unwrap(), "{name}");
    };
    for name in ["partner client by-location", "partner client by-property"] {
        same(rewrite::<search::Search>(&answers[name]), name);
    }
}
