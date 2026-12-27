//! The conversation about a booking over REST and gRPC, compared with what the Go service answers and
//! writes: see `parity/goldens/messages`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::{LazyLock, OnceLock};

use abeds_partner_api::pb;
use counter::{
    Answer, Server, TURN, answered, header, masked, own_words, read, regex, run, session, signed, signed_in,
};
use jiff::Timestamp;
use laravel::db;
use laravel::{Application, Result};
use regex::Regex;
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
    /// `GET <path>` and `POST <path>`, or the name of a gRPC method, whose messages are in hexadecimal.
    target: String,
    #[serde(default)]
    request: String,
    status: i64,
    body: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    session: Value,
    /// The messages that a sent one added.
    #[serde(default)]
    rows: Value,
}

/// An id of a message, which is another one every time. Those of the made-up conversation are not.
static ID: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(?:(TEST-msg-)[0-9a-f]{8}|(msg_)[0-9a-f]{10})\b"));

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
    let mut calls = server.conversations();
    match &*step.target {
        "ListMessages" => answered(calls.list_messages(signed(&step.key, &step.request)).await),
        "SendMessage" => answered(calls.send_message(signed(&step.key, &step.request)).await),
        method => panic!("{method} is no method"),
    }
}

fn recorded(step: &Step) -> String {
    match &*step.target {
        _ if step.body.is_empty() => String::new(),
        "ListMessages" => json!(read::<pb::ListMessagesResponse>(&step.body)).to_string(),
        "SendMessage" => json!(read::<pb::SendMessageResponse>(&step.body)).to_string(),
        _ => step.body.clone(),
    }
}

fn shown(body: &str) -> String {
    ID.replace_all(&masked(own_words(body), now()), "$1$2<id>").into_owned()
}

async fn clean() -> Result<()> {
    let sql = include_str!("../../../parity/goldens/messages/clean.sql");
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

/// What a sent message added. It is gone when the next step runs.
async fn added() -> Result<Value> {
    let added = db::query!(
        "SELECT coalesce(jsonb_agg(to_jsonb(m) - 'message_id' ORDER BY created_at, sender_type), 'null')::text
         FROM own_portal.property_messages m WHERE message_id NOT LIKE 'msg_parity_%'"
    );
    let added: Option<String> = added.scalar().await?;
    run("DELETE FROM own_portal.property_messages WHERE message_id NOT LIKE 'msg_parity_%' AND itinerary_id LIKE '10888%'")
        .await?;
    Ok(serde_json::from_str(&masked(&added.unwrap_or_default(), now()))?)
}

#[laravel::test(app = made_up::app)]
async fn clients_write_what_they_write_at_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let mut lines = golden::lines::<Value>("../messages/messages.jsonl.gz").into_iter();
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
        let (go, rust) = (shown(&recorded(&step)), shown(&answer.body));
        if go != rust {
            differences.push(format!("go {go}, rust {rust}"));
        }
        let session = session(&server, &answer.session).await?;
        differences.extend(golden::differences(&step.session, &session));
        if step.target.starts_with("POST") || step.target == "SendMessage" {
            let go = serde_json::from_str(&masked(&step.rows.to_string(), now()))?;
            differences.extend(golden::differences(&go, &added().await?));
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
