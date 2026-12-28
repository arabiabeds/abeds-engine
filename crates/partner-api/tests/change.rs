//! Bookings moved to another stay and small wishes for them, compared with what the Go service answers,
//! asks and writes its suppliers and leaves in the tables: see `parity/goldens/change`. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::{LazyLock, Mutex};

use counter::masks::{Masks, forget_boards, long_session, with, without};
use counter::{Names, Server, TURN, clean_changes as clean, header, own_words, regex, run, signed_in};
use laravel::config::mail::MailerConfig;
use laravel::db;
use laravel::mail::{Email, SentMessage, Transport};
use laravel::{Application, Error, Result};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

const ROWS: &str = include_str!("../../../parity/goldens/change/rows.sql");
const QUOTE: &str = "POST /client/v1/bookings/quote";

/// One old booking, a search for its new stay and what is done with both.
#[derive(Deserialize)]
struct Case {
    key: String,
    /// Whether a change that costs the client money is refused.
    #[serde(default)]
    guarded: bool,
    /// That of the old booking. In test mode the first steps make it.
    #[serde(default)]
    itinerary: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    search: String,
    steps: Vec<Step>,
    sessions: Vec<Value>,
}

/// One request. `<token n>` stands for the token of the nth quote, `<id n>` for the nth itinerary or change
/// request that an answer named. The old itinerary is the first.
#[derive(Deserialize)]
struct Step {
    #[serde(default)]
    before: Vec<String>,
    #[serde(default)]
    key: String,
    target: String,
    #[serde(default)]
    request: String,
    status: u16,
    session: usize,
    body: String,
    #[serde(default)]
    asked: Value,
    #[serde(default)]
    mails: Value,
    #[serde(default)]
    rows: Value,
}

static NAMED: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(?:(?:TEST-)?10\d{9}|(?:ABD|TEST)-CRQ-[0-9A-F]{12})\b"));

/// The e-mails of a step.
static SENT: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// Keeps what is sent. An address at `refused.example` is one the provider does not take.
struct Kept;

impl Transport for Kept {
    async fn send(&self, email: &Email) -> Result<SentMessage> {
        let to: Vec<&str> = email.to().iter().map(|to| to.email()).collect();
        SENT.lock().unwrap().push(json!({
            "to": to,
            "subject": email.subject(),
            "text": email.text(),
            "tag": email.tags()[0].1,
            "reply_to": email.reply_to()[0].email(),
        }));
        if to.iter().any(|to| to.ends_with("@refused.example")) {
            return Err(Error::msg("mailgun: 400 made up <refusal>"));
        }
        Ok(SentMessage::new("<made-up@mg.example>"))
    }
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env(
            "DATABASE_URL",
            made_up::database_at(include_str!("../../../parity/goldens/change/recorded_at")),
        )
        .with_config(|config, _| {
            config.mail.add_mailer("kept", MailerConfig::custom("kept"));
            config.mail.default = "kept".to_owned();
        })
        .with_services(|services| {
            services.mail().extend("kept", async |_, _| Ok(Kept));
        })
        .create()
}

async fn open(app: &Application, is_guarded: bool) -> Result<Server> {
    Server::open_with(app, made_up::clock, |bookings| {
        bookings.guards_changes = is_guarded;
        bookings.operations_mail = vec!["ops@abeds.example".to_owned(), "second@abeds.example".to_owned()];
    })
    .await
}

/// The itineraries and change requests that a case has named so far, by the place of their first mention.
#[derive(Default)]
struct Ids {
    /// What the next steps ask for.
    asked: Vec<String>,
    /// An id of ours and the one Go had in its place.
    pairs: Vec<(String, String)>,
}

impl Ids {
    fn learn(&mut self, go: &str, rust: &str) {
        for (theirs, ours) in NAMED.find_iter(go).zip(NAMED.find_iter(rust)) {
            let (theirs, ours) = (theirs.as_str(), ours.as_str());
            if self.asked.iter().any(|id| id == ours) || self.pairs.iter().any(|(known, _)| known == ours) {
                continue;
            }
            // A test booking of one room is not kept but made up from its itinerary.
            let is_made_up = ours.starts_with("TEST-10") && !has_rooms(&parsed(rust), ours);
            self.asked.push(if is_made_up { theirs } else { ours }.to_owned());
            self.pairs.push((ours.to_owned(), theirs.to_owned()));
        }
    }

    /// The text with the ids behind their places.
    fn fill(&self, text: &str) -> String {
        let ids = self.asked.iter().enumerate();
        ids.fold(text.to_owned(), |text, (n, id)| text.replace(&format!("<id {n}>"), id))
    }

    /// Our text with Go's ids and names. The users of the portal have other names here.
    fn as_go(&self, text: &str) -> String {
        let text = text.replace("e2e_", "");
        let pairs = self.pairs.iter();
        pairs.fold(text, |text, (ours, theirs)| text.replace(ours, theirs))
    }
}

/// Whether the answer shows a booking of several rooms with this itinerary.
fn has_rooms(answer: &Value, itinerary_id: &str) -> bool {
    match answer {
        Value::Object(fields) => {
            let is_it = fields.get("itinerary_id").is_some_and(|id| id == itinerary_id);
            let rooms = fields.get("rooms").and_then(Value::as_array).map_or(0, Vec::len);
            is_it && rooms > 1 || fields.values().any(|value| has_rooms(value, itinerary_id))
        }
        Value::Array(values) => values.iter().any(|value| has_rooms(value, itinerary_id)),
        _ => false,
    }
}

/// Go tells our operations the kind of a supplier's error, and we tell them what it said. That no supplier
/// has a booking is an unavailable supplier for Go.
fn forget_details(go: &Value, rust: &mut Value) {
    let (Some(go), Some(rust)) = (go["requests"].as_array(), rust["requests"].as_array_mut()) else {
        return;
    };
    for (go, rust) in go.iter().zip(rust) {
        let (Some(kind), Some(said)) = (go["supplier_error"].as_str(), rust["supplier_error"].as_str()) else {
            continue;
        };
        let is_nobody = kind == "supplier: unavailable" && said == "no supplier has this booking";
        if is_nobody || said == format!("{kind}: made up <cancel>") {
            rust["supplier_error"] = go["supplier_error"].clone();
        }
    }
}

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::from(text))
}

#[laravel::test(app = app)]
async fn partners_change_what_they_change_at_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let mut server = open(&app, false).await?;
    let mut is_guarded = false;
    clean().await?;

    let mut names = Names::default();
    let mut found = Vec::new();
    let cases = golden::lines::<Case>("../change/changes.jsonl.gz");
    for (at, case) in cases.iter().enumerate() {
        if case.guarded != is_guarded {
            is_guarded = case.guarded;
            server = open(&app, is_guarded).await?;
        }
        let owner = signed_in(&case.key).await?;
        let (mut go_masks, mut masks) = (Masks::default(), Masks::default());
        let mut tokens = Vec::<String>::new();
        let mut ids = Ids::default();
        ids.learn(&case.itinerary, &case.itinerary);
        // The sessions of the case, with the number of their steps.
        let mut sessions = Vec::<(String, i64)>::new();
        if !case.search.is_empty() {
            let (_, id, answer) = server.send(&case.target, &owner, case.search.clone()).await;
            names.learn(&server.shop, &owner, &answer);
            server.shop.ended(&id).await?;
            sessions.push((id, 1));
        }
        for (n, step) in case.steps.iter().enumerate() {
            let filled = |text: &str| ids.fill(&with(&tokens, text));
            for sql in &step.before {
                run(&filled(sql)).await?;
            }
            made_up::quote::ASKED.lock().unwrap().clear();
            SENT.lock().unwrap().clear();
            let key = match step.key.as_str() {
                "" => owner.clone(),
                key => signed_in(key).await?,
            };
            let target = filled(&step.target);
            let (method, path) = target.split_once(' ').unwrap();
            let request = filled(&names.resolve(&owner, &step.request));
            let (status, headers, body) = server.ask(method, path, &key, request).await;
            if path.ends_with("/change-requests") && status == 202 {
                made_up::all_requests_sent().await?;
            }
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());
            let mails = std::mem::take(&mut *SENT.lock().unwrap());
            let id = header(&headers, "x-abeds-session");
            let place = sessions.iter().position(|(known, _)| *known == id).unwrap_or_else(|| {
                sessions.push((id.clone(), 0));
                sessions.len() - 1
            });
            sessions[place].1 += 1;
            if !id.is_empty() {
                server.shop.ended_after(&id, sessions[place].1).await?;
            }

            let mut differences = golden::differences(&json!([step.status, step.session]), &json!([status, place]));
            if step.target != QUOTE {
                ids.learn(&step.body, &body);
            }
            let shown = ids.as_go(&without(&tokens, &names.named(&owner, &step.request, &body)));
            if step.target == QUOTE {
                // Quotes have a test of their own.
                if let Some(token) = parsed(&body)["prebook_token"].as_str() {
                    tokens.push(token.to_owned());
                }
            } else {
                let (go, rust) = (go_masks.apply(own_words(&step.body)), masks.apply(own_words(&shown)));
                if go != rust {
                    let (parsed_go, mut parsed_rust) = (parsed(&go), parsed(&rust));
                    let is_known = forget_boards(&parsed_go, &mut parsed_rust);
                    differences.extend(golden::differences(&parsed_go, &parsed_rust));
                    if !is_known {
                        differences.push(format!("the bytes differ: go {go}, rust {rust}"));
                    }
                }
                for (go, rust) in [(&step.asked, json!(asked)), (&step.mails, json!(mails))] {
                    let rust = parsed(&ids.as_go(&rust.to_string()));
                    differences.extend(golden::differences(&go_masks.value(go), &masks.value(&rust)));
                }
                let rows: Option<String> = db::default_connection()?.query(ROWS).scalar().await?;
                let rows = ids.as_go(&without(&tokens, &names.named(&owner, "", &rows.unwrap())));
                let (go, mut rust) = (go_masks.value(&step.rows), masks.value(&parsed(&rows)));
                forget_boards(&go, &mut rust);
                forget_details(&go, &mut rust);
                differences.extend(golden::differences(&go, &rust));
            }
            let label = |difference| {
                format!(
                    "case {at} step {n} {key} {} {}: {difference}",
                    step.target, step.request
                )
            };
            let is_broken = !differences.is_empty();
            found.extend(differences.into_iter().map(label));
            if is_broken {
                break;
            }
        }
        for (n, go) in case.sessions.iter().enumerate().take(sessions.len()) {
            let mut rust = long_session(&server, &sessions[n].0, n > 0 || case.search.is_empty()).await?;
            rust = parsed(&ids.as_go(&rust.to_string()));
            let differences = golden::differences(&go_masks.value(go), &masks.value(&rust));
            let label = |difference| format!("case {at} {} session {n}: {difference}", case.key);
            found.extend(differences.into_iter().map(label));
        }
        clean().await?;
        if golden::is_enough(&found) {
            break;
        }
    }
    golden::assert_none(&found);
    Ok(())
}
