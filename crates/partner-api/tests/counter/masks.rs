//! What is new in every run, such as an id or a moment, and what stands for it when an answer is compared
//! with a recorded one.

use std::collections::HashMap;
use std::sync::LazyLock;

use abeds_sessionlog::SessionId;
use jiff::Timestamp;
use laravel::Result;
use regex::{Captures, Regex};
use serde_json::{Value, json};

use super::{MILLIS, Server, regex};

static MOMENT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b20\d\d-\d\d-\d\d[T ]\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:?\d\d)"));
static ANSWERED: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(create answered reference \\"\w*\\" with status \\")\w*"#));
static UNIQUE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"\b(?:ses_\w+|evt_[0-9a-f]{32}|[0-9a-f]{64}|[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f-]{21}|(?:ABD|TEST)-(?:BKG-[0-9A-F]{10}|CHG-[0-9A-F]{12}|CRQ-[0-9A-F]{12})|10\d{9})\b",
    )
});

/// What is new each time is replaced by its kind and a number, in the order of appearance.
#[derive(Default)]
pub struct Masks(HashMap<String, String>);

impl Masks {
    pub fn apply(&mut self, text: &str) -> String {
        let text = MILLIS.replace_all(text, r#""$1":0"#);
        // What the suppliers and the guests say lies in the summer of 2027, and is no moment of the test.
        let text = MOMENT.replace_all(&text, |found: &Captures| {
            let is_recent = found[0]
                .parse()
                .is_ok_and(|at: Timestamp| at.strftime("%F").to_string().as_str() < "2027-05-01");
            if is_recent {
                "<moment>".to_owned()
            } else {
                found[0].to_owned()
            }
        });
        // Go knows no word for a status that it does not store, and we do.
        let text = ANSWERED.replace_all(&text, "$1<status>");
        let mask = |found: &Captures| {
            let count = self.0.len();
            let kind = match found[0].len() {
                11 => "itinerary",
                18 | 19 => "booking",
                20 | 21 => "change",
                36 if found[0].starts_with("evt_") => "event",
                36 => "key",
                64 => "token",
                _ => "session",
            };
            let name = self.0.entry(found[0].to_owned());
            name.or_insert_with(|| format!("<{kind} {count}>")).clone()
        };
        UNIQUE.replace_all(&text, mask).into_owned()
    }

    pub fn value(&mut self, value: &Value) -> Value {
        serde_json::from_str(&self.apply(&value.to_string())).unwrap()
    }
}

/// The text with the tokens behind their places.
pub fn with(tokens: &[String], text: &str) -> String {
    let tokens = tokens.iter().enumerate();
    tokens.fold(text.to_owned(), |text, (n, token)| {
        text.replace(&format!("<token {n}>"), token)
    })
}

/// The text with places for its tokens.
pub fn without(tokens: &[String], text: &str) -> String {
    let tokens = tokens.iter().enumerate();
    tokens.fold(text.to_owned(), |text, (n, token)| {
        text.replace(token, &format!("<token {n}>"))
    })
}

/// Takes back on the Rust side what Go loses: the board of a room that the supplier does not repeat at the
/// booking. Says whether there was something.
pub fn forget_boards(go: &Value, rust: &mut Value) -> bool {
    match (go, rust) {
        (Value::Object(go), Value::Object(rust)) => {
            let mut found = false;
            if go.contains_key("room_index") {
                match go.get("board_type") {
                    None => found = rust.remove("board_type").is_some(),
                    Some(board) if board == "" => {
                        found = rust.insert("board_type".to_owned(), "".into()) != Some("".into())
                    }
                    Some(_) => {}
                }
            }
            for (name, go) in go {
                if let Some(rust) = rust.get_mut(name) {
                    found |= forget_boards(go, rust);
                }
            }
            found
        }
        (Value::Array(go), Value::Array(rust)) => {
            let pairs = go.iter().zip(rust);
            pairs.fold(false, |found, (go, rust)| forget_boards(go, rust) | found)
        }
        _ => false,
    }
}

/// A session of several requests, as the Go recorder writes it. What a search noted in the first step has a
/// test of its own, so it is left out unless `with_first`.
pub async fn long_session(server: &Server, id: &str, with_first: bool) -> Result<Value> {
    if id.is_empty() {
        return Ok(Value::Null);
    }
    server.shop.ended(id).await?;
    session_so_far(server, id, with_first).await
}

/// The same for a session whose last step is no request, and so has no answer to wait for.
pub async fn session_so_far(server: &Server, id: &str, with_first: bool) -> Result<Value> {
    let log = &server.shop.log;
    log.flush().await;
    let id = SessionId::parse(id).unwrap();
    let session = log.find(&id).await?.unwrap();
    let entries = log.entries(&session).await?;
    let notes = entries
        .iter()
        .filter(|entry| entry.kind == "note" && (with_first || entry.step > 1));
    let notes =
        notes.map(|entry| json!({"step": entry.step, "name": entry.name, "status": entry.status, "meta": entry.meta}));
    let links = log.links(&id).await?;
    let links: Vec<String> = links
        .iter()
        .map(|link| format!("{} {}", link.relation, link.itinerary_id))
        .collect();
    Ok(json!({
        "kind": session.kind,
        "status": session.status,
        "itinerary_id": session.itinerary_id,
        "supplier_codes": session.supplier_codes,
        "summary": Some(session.summary).filter(|summary| !summary.is_empty()),
        "steps": session.steps,
        "links": links,
        "notes": notes.collect::<Vec<_>>(),
    }))
}
