//! Subscriptions, the log of deliveries, the journal of suppliers and made-up notices over REST and gRPC,
//! compared with what the Go service answers and writes: see `parity/goldens/webhooks`. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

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

/// The first line: when the rest was recorded.
#[derive(Deserialize)]
struct Start {
    now: Timestamp,
}

#[derive(Deserialize)]
struct Step {
    /// SQL that runs before the request; `clean` empties the tables.
    #[serde(default)]
    before: Vec<String>,
    key: String,
    /// The method and the path, or the name of a gRPC method, whose messages are in hexadecimal.
    target: String,
    #[serde(default)]
    request: String,
    status: i64,
    body: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    session: Value,
    /// What is in the tables after a request that can write.
    #[serde(default)]
    rows: Value,
}

/// What is made up for every request: ids, secrets and confirmation numbers.
static NEW: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"\b(?:(evt_)(?:[0-9a-f]{32}|[0-9a-f]{12})|(sim_)[0-9a-f]{10}|(msg_push_)[0-9a-f]{10}|(whsec_)[0-9a-f]{64}|(HCN-)[0-9A-F]{6})\b",
    )
});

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
    let mut calls = server.webhooks();
    answered(calls.list_notifications(signed(&step.key, &step.request)).await)
}

fn recorded(step: &Step) -> String {
    match &*step.target {
        "ListNotifications" if !step.body.is_empty() => {
            json!(read::<pb::ListNotificationsResponse>(&step.body)).to_string()
        }
        _ => step.body.clone(),
    }
}

fn shown(text: &str) -> String {
    let text = masked(own_words(text), now());
    NEW.replace_all(&text, "$1$2$3$4$5<new>").into_owned()
}

async fn clean() -> Result<()> {
    let sql = include_str!("../../../parity/goldens/webhooks/clean.sql");
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

async fn rows() -> Result<Value> {
    let sql = db::AssertSqlSafe(include_str!("../../../parity/goldens/webhooks/rows.sql"));
    let rows: Option<String> = db::default_connection()?.query(sql).scalar().await?;
    Ok(serde_json::from_str(&shown(&rows.unwrap()))?)
}

#[laravel::test(app = made_up::app)]
async fn webhooks_do_what_they_do_at_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let mut lines = golden::lines::<Value>("../webhooks/webhooks.jsonl.gz").into_iter();
    let start: Start = serde_json::from_value(lines.next().unwrap())?;
    NOW.get_or_init(|| start.now);
    let server = Server::open(&app, made_up::clock).await?;
    let mut found = Vec::new();
    for (at, line) in lines.enumerate() {
        let mut step: Step = serde_json::from_value(line)?;
        for sql in &step.before {
            match &**sql {
                "clean" => clean().await?,
                sql => run(sql).await?,
            }
        }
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
        if !step.target.starts_with("GET") && step.target != "ListNotifications" {
            let go = serde_json::from_str(&shown(&step.rows.to_string()))?;
            differences.extend(golden::differences(&go, &rows().await?));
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
