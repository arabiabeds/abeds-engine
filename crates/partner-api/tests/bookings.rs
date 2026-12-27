//! Bookings read, listed and corrected over REST and gRPC, compared with what the Go service answers and
//! writes: see `parity/goldens/bookings`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::OnceLock;

use abeds_partner_api::pb;
use counter::{
    Answer, Server, TURN, answered, header, masked, own_words, read, regex, run, session, signed, signed_in,
};
use jiff::Timestamp;
use laravel::db;
use laravel::{Application, Result};
use regex::Captures;
use serde::Deserialize;
use serde_json::{Value, json};

/// The first line: when the rest was recorded, and the SQL that writes the bookings.
#[derive(Deserialize)]
struct Start {
    now: Timestamp,
    setup: Vec<String>,
}

#[derive(Deserialize)]
struct Step {
    key: String,
    /// `GET <path>` and `PUT <path>`, or the name of a gRPC method, whose messages are in hexadecimal.
    target: String,
    #[serde(default)]
    request: String,
    status: i64,
    body: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    session: Value,
    /// The booking after a change, and what its client is sent.
    #[serde(default)]
    row: Value,
    #[serde(default)]
    events: Value,
}

static NOW: OnceLock<Timestamp> = OnceLock::new();

fn now() -> Timestamp {
    *NOW.get().unwrap()
}

async fn send(server: &Server, step: &Step) -> Answer {
    if let Some((method, target)) = step.target.split_once(' ') {
        let (status, headers, body) = server.ask(method, target, &step.key, step.request.clone()).await;
        return Answer {
            status: status.into(),
            body,
            message: String::new(),
            session: header(&headers, "x-abeds-session"),
        };
    }
    let mut calls = server.calls();
    match &*step.target {
        "List" => answered(calls.list(signed(&step.key, &step.request)).await),
        "Get" => answered(calls.get(signed(&step.key, &step.request)).await),
        "Update" => answered(calls.update(signed(&step.key, &step.request)).await),
        "GetNotifications" => answered(calls.get_notifications(signed(&step.key, &step.request)).await),
        method => panic!("{method} is no method"),
    }
}

/// What Go answered. Over gRPC it shows the supplier's own rate id, which it hides over REST. We hide it.
fn recorded(step: &Step) -> String {
    let hidden = |mut booking: pb::Booking| {
        booking.rate_plan_id.clear();
        booking
    };
    match &*step.target {
        _ if step.body.is_empty() || step.target.contains(' ') => step.body.clone(),
        "List" => {
            let mut list: pb::ListBookingsResponse = read(&step.body);
            list.bookings = list.bookings.into_iter().map(hidden).collect();
            json!(list).to_string()
        }
        "Get" => json!(hidden(read(&step.body))).to_string(),
        "Update" => {
            let mut updated: pb::UpdateBookingResponse = read(&step.body);
            updated.booking = updated.booking.map(hidden);
            json!(updated).to_string()
        }
        _ => json!(read::<pb::GetBookingNotificationsResponse>(&step.body)).to_string(),
    }
}

async fn clean() -> Result<()> {
    let sql = include_str!("../../../parity/goldens/bookings/clean.sql");
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

/// What a correction left: the row, and the events. Both are as before when the next step runs.
async fn left(itinerary_id: &str) -> Result<(Value, Value)> {
    let left = db::query!(
        "SELECT (SELECT (to_jsonb(b) - 'updated_at' || jsonb_build_object('is_touched',
                             updated_at > now() - interval '1 minute'))::text
                 FROM own_portal.bookings b WHERE itinerary_id = {itinerary_id}),
                (SELECT jsonb_agg(to_jsonb(e) - ARRAY['id', 'created_at', 'next_attempt_at', 'event_id']
                             #- '{{payload,event_id}}' #- '{{payload,created_at}}' ORDER BY id)::text
                 FROM own_portal.partner_webhook_deliveries e WHERE client_id LIKE 'key-%')"
    );
    let left: Option<(Option<String>, Option<String>)> = left.select_one_as().await?;
    let (row, events) = left.unwrap();
    run("DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%'").await?;
    db::query!("UPDATE own_portal.bookings SET updated_at = created_at WHERE itinerary_id = {itinerary_id}")
        .update()
        .await?;
    let read =
        |text: Option<String>| text.map_or(Value::Null, |text| serde_json::from_str(&masked(&text, now())).unwrap());
    Ok((read(row), read(events)))
}

/// The itinerary of a correction.
fn itinerary_of(step: &Step) -> String {
    if step.target == "Update" {
        return read::<pb::UpdateBookingRequest>(&step.request).itinerary_id;
    }
    let (_, itinerary_id) = step.target.rsplit_once('/').unwrap();
    let plain = regex("%[0-9A-F]{2}").replace_all(itinerary_id, |found: &Captures| {
        char::from(u8::from_str_radix(&found[0][1..], 16).unwrap()).to_string()
    });
    plain.into_owned()
}

#[laravel::test(app = made_up::app)]
async fn clients_read_what_they_read_at_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let mut lines = golden::lines::<Value>("../bookings/bookings.jsonl.gz").into_iter();
    let start: Start = serde_json::from_value(lines.next().unwrap())?;
    NOW.get_or_init(|| start.now);
    let server = Server::open(&app, now).await?;
    clean().await?;
    for sql in &start.setup {
        run(sql).await?;
    }
    let mut found = Vec::new();
    for (at, line) in lines.enumerate() {
        let mut step: Step = serde_json::from_value(line)?;
        step.key = signed_in(&step.key).await?;
        let answer = send(&server, &step).await;
        let mut differences = golden::differences(
            &json!([step.status, step.message]),
            &json!([answer.status, answer.message]),
        );
        let (go, rust) = (
            masked(own_words(&recorded(&step)), now()),
            masked(own_words(&answer.body), now()),
        );
        if go != rust {
            let parsed = |text: &str| serde_json::from_str(text).unwrap_or(Value::from(text));
            differences.extend(golden::differences(&parsed(&go), &parsed(&rust)));
            differences.push("the bytes differ".to_owned());
        }
        let session = session(&server, &answer.session).await?;
        differences.extend(golden::differences(&step.session, &session));
        if step.target.starts_with("PUT") || step.target == "Update" {
            let (row, events) = left(&itinerary_of(&step)).await?;
            let go = |value: &Value| serde_json::from_str::<Value>(&masked(&value.to_string(), now())).unwrap();
            differences.extend(golden::differences(&go(&step.row), &row));
            differences.extend(golden::differences(&go(&step.events), &events));
        }
        let label = |difference| format!("step {at} {} {} {}: {difference}", step.key, step.target, step.request);
        found.extend(differences.into_iter().map(label));
        if golden::is_enough(&found) {
            break;
        }
    }
    clean().await?;
    golden::assert_none(&found);
    Ok(())
}
