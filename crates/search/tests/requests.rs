//! Searches as callers send them, compared with what the Go service makes of them: see
//! `parity/goldens/search`.

use std::io::Read as _;

use abeds_foundation::error::ApiError;
use abeds_search::request::{Draft, Request};
use flate2::read::GzDecoder;
use serde_json::{Value, json};

const GOLDEN: &[u8] = include_bytes!("../../../parity/goldens/search/requests.jsonl.gz");

#[test]
fn a_search_is_read_and_refused_like_in_go() {
    let mut golden = String::new();
    GzDecoder::new(GOLDEN).read_to_string(&mut golden).unwrap();
    let mut differences = Vec::new();
    for (at, line) in golden.lines().enumerate() {
        let case: Value = serde_json::from_str(line).unwrap();
        let (input, today) = (case["input"].as_str().unwrap(), case["today"].as_str().unwrap());
        let draft = match case["form"].as_str() {
            Some("json") => Draft::from_json(input.as_bytes()),
            _ => from_query(input),
        };
        let request = draft.and_then(|draft| draft.check(today.parse().unwrap()));
        let (go, rust) = match &request {
            Ok(request) => (normal(&case["request"]), normal(&dump(request))),
            Err(error) => (refusal(&case["error"]), refusal(&serde_json::to_value(error).unwrap())),
        };
        if go != rust {
            differences.push(format!("{at} {input}\n    go   {go}\n    rust {rust}"));
        }
    }
    let count = differences.len();
    differences.truncate(20);
    assert!(count == 0, "{count} differences:\n{}", differences.join("\n"));
}

fn from_query(query: &str) -> Result<Draft, ApiError> {
    let uri = format!("http://x/?{query}").parse::<http::Uri>().unwrap();
    let pairs: Vec<(String, String)> = serde_urlencoded::from_str(uri.query().unwrap_or_default()).unwrap();
    let value_of = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    Draft::from_query(value_of)
}

fn dump(request: &Request) -> Value {
    let filters = &request.filters;
    json!({
        "checkin": request.checkin.to_string(),
        "checkout": request.checkout.to_string(),
        "nights": request.nights,
        "party": request.party.iter().map(|room| {
            if room.children_ages.is_empty() {
                json!({ "adults": room.adults })
            } else {
                json!({ "adults": room.adults, "children_ages": room.children_ages })
            }
        }).collect::<Vec<_>>(),
        "currency": &*request.currency,
        "nationality": request.nationality,
        "property_ids": request.property_ids,
        "geo": request.around.map(|at| [at.latitude, at.longitude, at.radius_km]),
        "bbox": request.viewport.map(|at| [at.south, at.west, at.north, at.east]),
        "region_id": request.region_id,
        "destination": request.destination,
        "sort": request.sort.as_str(),
        "limit": request.limit,
        "offset": request.offset,
        "best": request.best_rate_only,
        "price": [filters.price_min, filters.price_max],
        "star": [filters.star_min, filters.star_max],
        "lists": [
            json!(filters.category),
            json!(filters.amenities),
            json!(filters.themes),
            json!(filters.tags),
            json!(filters.room_tags),
            json!(filters.board_types.iter().map(|board| board.as_str()).collect::<Vec<_>>()),
            json!(filters.refundability.iter().map(|value| value.as_str()).collect::<Vec<_>>()),
            json!(filters.suppliers),
        ],
        "switches": [filters.refundable_only, filters.breakfast_included],
        "texts": [&filters.country_code, &filters.city, &filters.name_contains],
    })
}

/// Go writes a list without entries as `null`, and a whole number without a fraction.
fn normal(value: &Value) -> Value {
    match value {
        Value::Array(values) if values.is_empty() => Value::Null,
        Value::Array(values) => values.iter().map(normal).collect(),
        Value::Object(fields) => {
            let fields = fields.iter().map(|(key, value)| (key.clone(), normal(value)));
            Value::Object(fields.collect())
        }
        Value::Number(number) => json!(number.as_f64()),
        other => other.clone(),
    }
}

/// Go names its own types when a body cannot be read, so only the words before that are compared.
fn refusal(error: &Value) -> Value {
    let message = error["message"].as_str().unwrap_or_default();
    let message = match message.split_once("is not valid JSON: ") {
        Some((before, _)) => before,
        None => message,
    };
    json!([error["code"], error["field"].as_str().unwrap_or_default(), message])
}

/// Bodies recorded with v1's other request types: damaged, in another case, with fields sent twice.
#[test]
fn a_damaged_body_is_read_and_refused_like_in_go() {
    const BODIES: &[u8] = include_bytes!("../../../parity/goldens/v1/request_bodies.jsonl.gz");
    let mut golden = String::new();
    GzDecoder::new(BODIES).read_to_string(&mut golden).unwrap();
    let (mut compared, mut differences) = (0, Vec::new());
    for line in golden.lines() {
        let case: Value = serde_json::from_str(line).unwrap();
        // A body that is not text is recorded in another field.
        let Some(body) = case["body"].as_str().filter(|_| case["type"] == "SearchRequest") else {
            continue;
        };
        // Go refuses these for the first value, although the second one takes it away again.
        if [r#"{"geo":"a","geo":null}"#, r#"{"bbox":"a","bbox":null}"#].contains(&body) {
            continue;
        }
        compared += 1;
        let go = case["value"]
            .as_str()
            .map(|value| normal(&serde_json::from_str(value).unwrap()));
        let rust = Draft::from_json(body.as_bytes())
            .ok()
            .map(|draft| normal(&dump_draft(&draft)));
        if go != rust {
            differences.push(format!("{body}\n    go   {go:?}\n    rust {rust:?}"));
        }
    }
    let count = differences.len();
    differences.truncate(12);
    assert!(compared > 1000);
    assert!(count == 0, "{count} of {compared} differ:\n{}", differences.join("\n"));
}

/// Go reads a missing coordinate as 0 and finds out later that it was missing. Here it stays missing.
fn dump_draft(draft: &Draft) -> Value {
    let filters = &draft.filters;
    json!({
        "checkin": draft.checkin,
        "checkout": draft.checkout,
        "occupancy": draft.occupancy,
        "children_ages": draft.children_ages,
        "rooms": draft.rooms,
        "occupancies": draft.occupancies.iter().map(|room| {
            json!({ "adults": room.adults, "children_ages": room.children_ages })
        }).collect::<Vec<_>>(),
        "currency": draft.currency,
        "nationality": draft.nationality,
        "destination": draft.destination,
        "region_id": draft.region_id,
        "property_ids": draft.property_ids,
        "geo": draft.geo.map(|geo| {
            json!({ "latitude": geo.latitude.unwrap_or(0.0), "longitude": geo.longitude.unwrap_or(0.0), "radius_km": geo.radius_km.unwrap_or(0.0) })
        }),
        "bbox": draft.bbox.map(|at| {
            json!({ "south": at.south.unwrap_or(0.0), "west": at.west.unwrap_or(0.0), "north": at.north.unwrap_or(0.0), "east": at.east.unwrap_or(0.0) })
        }),
        "filters": {
            "price_min": filters.price_min,
            "price_max": filters.price_max,
            "star_min": filters.star_min,
            "star_max": filters.star_max,
            "category": filters.category,
            "amenities": filters.amenities,
            "themes": filters.themes,
            "tags": filters.tags,
            "room_tags": filters.room_tags,
            "refundable_only": filters.refundable_only,
            "breakfast_included": filters.breakfast_included,
            "board_types": filters.board_types,
            "refundability": filters.refundability,
            "suppliers": filters.suppliers,
            "country_code": filters.country_code,
            "city": filters.city,
            "name_contains": filters.name_contains,
        },
        "sort": draft.sort,
        "limit": draft.limit,
        "offset": draft.offset,
        "show_best_rate_only": draft.show_best_rate_only,
        "organization_id": draft.organization_id,
    })
}
