//! How what is recorded of the Go service is compared with ours: without what is new each time, and with the sessions of
//! the log as the recorders write them.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use abeds_sessionlog::SessionId;
use app::services::session_log::SessionLog;
use jiff::Timestamp;
use regex::{Captures, Regex};
use serde_json::{Value, json};

use super::{comparable, regex};

static MOMENT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b20\d\d-\d\d-\d\d[T ]\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:?\d\d)"));
static MILLIS: LazyLock<Regex> = LazyLock::new(|| regex(r#""([a-z_]+_ms)":\d+"#));
pub static UNIQUE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"\b(?:(?:r[qs]|ps)_[0-9a-f]{32}|evt_[0-9a-f]{32}|ses_\d{8}_[0-9a-f]{32}|abeds_int_[0-9a-f]{64}|abeds_(?:live|test)_(?:pk_[0-9a-f]{16}|sk_[0-9a-f]{40})|[0-9a-f]{64}|[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f-]{21}|ABD-BKG-[0-9A-F]{10}|ABD-C(?:RQ|HG)-[0-9A-F]{12}|sim_[0-9a-f]{10}|HCN-[0-9A-F]{6}|10\d{9})\b",
    )
});

/// What is new each time is replaced by its kind and a number, in the order of appearance.
#[derive(Default)]
pub struct Masks(HashMap<String, String>);

impl Masks {
    pub fn hide(&mut self, text: &str) -> String {
        let text = MILLIS.replace_all(text, r#""$1":0"#);
        // The stays lie in the summer of 2027, and so does what is said about them. Go shows a moment of a supplier
        // at the supplier's own offset, and we show the same one in UTC.
        let text = MOMENT.replace_all(&text, |found: &Captures| match found[0].parse::<Timestamp>() {
            Ok(at) if &found[0] >= "2027-05-01" => at.to_string(),
            _ => "<moment>".to_owned(),
        });
        let text = UNIQUE.replace_all(&text, |found: &Captures| {
            let count = self.0.len();
            let kind = match found[0].len() {
                10 => "hcn",
                11 => "itinerary",
                14 => "notice",
                18 => "booking",
                20 => "request",
                30 => "partner key",
                35 => &found[0][..2],
                36 => "key or event",
                45 => "session",
                54 => "partner secret",
                _ => "token",
            };
            let name = self.0.entry(found[0].to_owned());
            name.or_insert_with(|| format!("<{kind} {count}>")).clone()
        });
        comparable(&text)
    }

    pub fn value(&mut self, value: &Value) -> Value {
        serde_json::from_str(&self.hide(&value.to_string())).unwrap()
    }
}

/// Takes back on our side what Go loses: the board of a room that the supplier does not repeat at the booking.
pub fn forget_boards(go: &Value, ours: &mut Value) {
    match (go, ours) {
        (Value::Object(go), Value::Object(ours)) => {
            if go.contains_key("room_index") && !go.contains_key("board_type") {
                ours.remove("board_type");
            }
            for (name, go) in go {
                if let Some(ours) = ours.get_mut(name) {
                    forget_boards(go, ours);
                }
            }
        }
        (Value::Array(go), Value::Array(ours)) => {
            for (go, ours) in go.iter().zip(ours) {
                forget_boards(go, ours);
            }
        }
        _ => {}
    }
}

/// A session as the recorder writes it: without the notes of its search, which has a test of its own.
pub async fn session(log: &SessionLog, id: &str) -> laravel::Result<Value> {
    let (store, id) = (log.0.as_ref().unwrap(), SessionId::parse(id).unwrap());
    let session = store.find(&id).await?.unwrap();
    let entries = store.entries(&session).await?;
    let notes = entries.iter().filter(|entry| entry.kind == "note" && entry.step > 1);
    let notes =
        notes.map(|entry| json!({"step": entry.step, "name": entry.name, "status": entry.status, "meta": entry.meta}));
    let links = store.links(&id).await?;
    let links = links
        .iter()
        .map(|link| format!("{} {}", link.relation, link.itinerary_id));
    Ok(json!({
        "kind": session.kind,
        "status": session.status,
        "itinerary_id": session.itinerary_id,
        "supplier_codes": session.supplier_codes,
        "steps": session.steps,
        "links": links.collect::<Vec<_>>(),
        "notes": notes.collect::<Vec<_>>(),
        "client": session.client_id,
        "summary": session.summary,
    }))
}

/// The sessions of some requests, with the number of requests in each.
#[derive(Default)]
pub struct Sessions(pub Vec<(String, i64)>);

impl Sessions {
    /// Waits until a request is written to its session, and returns the place of the session. A request that comes
    /// earlier gets the number of the step before it.
    pub async fn ended(&mut self, log: &SessionLog, id: &str) -> laravel::Result<i64> {
        let place = self.0.iter().position(|(other, _)| other == id).unwrap_or_else(|| {
            self.0.push((id.to_owned(), 0));
            self.0.len() - 1
        });
        self.0[place].1 += 1;
        let (store, steps) = (log.0.as_ref().unwrap(), self.0[place].1);
        for _ in 0..2000 {
            store.flush().await;
            if let Some(session) = store.find(&SessionId::parse(id).unwrap()).await?
                && session.steps == steps
                && let entries = store.entries(&session).await?
                // What a search notes at its end can come after its answer.
                && entries.iter().any(|entry| entry.kind == "client_response" && entry.step == steps)
            {
                return Ok(place as i64);
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        panic!("step {steps} of the session {id} does not end");
    }
}
