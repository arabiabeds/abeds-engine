//! Bookings and rooms cancelled over REST and gRPC, and priced for it, compared with what the Go service
//! answers, asks its suppliers and leaves in the tables: see `parity/goldens/cancel`. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

#[allow(dead_code, reason = "the other tests of bookings need more of it")]
mod counter;
#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
#[allow(dead_code, reason = "the tests of the search need more of it")]
mod shop;

use std::sync::LazyLock;

use abeds_partner_api::pb;
use counter::{
    Answer, Names, Server, TURN, answered, header, masked, own_words, read, run, session, signed, signed_in,
};
use jiff::Timestamp;
use laravel::db;
use laravel::{Application, Result};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

/// One booking and what is done to it.
#[derive(Deserialize)]
struct Case {
    now: Timestamp,
    itinerary: String,
    /// The SQL that writes the booking. A booking in test mode is made by the first steps instead.
    #[serde(default)]
    setup: Vec<String>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    /// SQL that runs first.
    #[serde(default)]
    before: Vec<String>,
    key: String,
    /// A method and a path, or the name of a gRPC method, whose messages are in hexadecimal.
    target: String,
    #[serde(default)]
    request: String,
    status: i64,
    body: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    session: Value,
    #[serde(default)]
    asked: Value,
    #[serde(default)]
    rows: Value,
}

impl Step {
    fn is_quote(&self) -> bool {
        self.target.contains("/cancel-penalties") || self.target == "GetCancelPenalties"
    }
}

async fn send(server: &Server, step: &Step, itinerary: &str) -> Answer {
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
        "Cancel" => {
            let mut request = signed::<pb::CancelBookingRequest>(&step.key, &step.request);
            request.get_mut().itinerary_id = itinerary.to_owned();
            answered(calls.cancel(request).await)
        }
        "GetCancelPenalties" => {
            let mut request = signed::<pb::GetCancelPenaltiesRequest>(&step.key, &step.request);
            request.get_mut().itinerary_id = itinerary.to_owned();
            answered(calls.get_cancel_penalties(request).await)
        }
        method => panic!("{method} is no method"),
    }
}

fn recorded(step: &Step) -> String {
    match &*step.target {
        "Cancel" if step.status == 0 => json!(read::<pb::CancelBookingResponse>(&step.body)).to_string(),
        "GetCancelPenalties" if step.status == 0 => json!(read::<pb::CancelPenaltiesResponse>(&step.body)).to_string(),
        _ => step.body.clone(),
    }
}

/// Takes out of an answer that nobody knows whether something is cancelled, where only one side says it.
///
/// Go also says it when it cannot say what a cancellation would cost, although nothing was cancelled then.
/// And it does not say it when one supplier of a booking has cancelled and the next one is not there.
fn forget_known(step: &Step, answer: String) -> String {
    let lines = step.rows["lines"].as_array();
    let has_lost_a_line = lines.is_some_and(|lines| lines.iter().any(|line| line["status"] == "CANCELLED"));
    if step.is_quote() || has_lost_a_line && step.rows["booking"]["status"] != "CANCELLED" {
        answer.replace(r#","details":{"cancellation_outcome":"unknown"}"#, "")
    } else {
        answer
    }
}

/// Where Go answers with an internal error and we say what it is:
///
/// - A supplier that is not done cannot say what the cancellation of a room would cost.
/// - Nothing is left to cancel, although a room of the cancelled booking still looks live.
fn is_explained(step: &Step, answer: &Answer) -> bool {
    let says = |text| format!("{}{}", answer.body, answer.message).contains(text);
    let is_internal = [500, 13].contains(&step.status);
    let is_cancelled = step.rows["booking"]["status"] == "CANCELLED";
    is_internal && (step.is_quote() && says("still processing") || is_cancelled && says("no active room"))
}

static REQUESTED_BY: LazyLock<Regex> = LazyLock::new(|| counter::regex(r#""requested_by": ?"(?:e2e_)?(\w+)""#));

async fn clean() -> Result<()> {
    let sql = include_str!("../../../parity/goldens/cancel/clean.sql");
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

async fn rows(itinerary: &str) -> Result<Value> {
    let sql = include_str!("../../../parity/goldens/cancel/rows.sql");
    let rows: Option<String> = db::default_connection()?.query(sql).bind(itinerary).scalar().await?;
    Ok(serde_json::from_str(&rows.unwrap())?)
}

/// Makes the booking in test mode and returns its itinerary: a search, a quote and a create.
async fn book(server: &Server, steps: &[Step]) -> String {
    let [search, quote, create] = steps else { panic!() };
    let path = |step: &Step| step.target.strip_prefix("POST ").unwrap().to_owned();
    let mut names = Names::default();
    let key = search.key.as_str();
    let (_, _, found) = server.send(&path(search), key, search.request.clone()).await;
    names.learn(&server.shop, key, &found);
    let request = names.resolve(key, &quote.request);
    let (_, _, quoted) = server.send(&path(quote), key, request).await;
    let quoted: Value = serde_json::from_str(&quoted).unwrap();
    let token = quoted["prebook_token"].as_str().unwrap();
    let request = create.request.replace("<token>", token);
    let (status, _, booked) = server.send(&path(create), key, request).await;
    assert_eq!(i64::from(status), create.status, "{booked}");
    let itinerary = counter::regex(r"TEST-10\d{9}").find(&booked);
    itinerary.unwrap().as_str().to_owned()
}

fn app() -> Application {
    made_up::app_at(include_str!("../../../parity/goldens/cancel/recorded_at"))
}

#[laravel::test(app = app)]
async fn partners_cancel_what_they_cancel_at_the_go_service(app: Application) -> Result<()> {
    let _turn = TURN.lock().await;
    let server = Server::open(&app, made_up::clock).await?;
    clean().await?;
    let mut found = Vec::new();
    for (at, mut case) in golden::lines::<Case>("../cancel/cancels.jsonl.gz")
        .into_iter()
        .enumerate()
    {
        for sql in &case.setup {
            run(sql).await?;
        }
        let mut itinerary = case.itinerary.clone();
        if case.steps[0].target.starts_with("POST ") {
            let steps = case.steps.split_off(3);
            itinerary = book(&server, &case.steps).await;
            case.steps = steps;
        }
        // The users of the portal are called after their role in Go, and otherwise here.
        let mut people = Vec::new();
        for (n, mut step) in case.steps.into_iter().enumerate() {
            for sql in &step.before {
                run(sql).await?;
            }
            let user = signed_in(&step.key).await?;
            if let (Some(user), Some(role)) = (user.strip_prefix("portal:"), step.key.strip_prefix("portal:")) {
                people.push((user.to_owned(), role.to_owned()));
            }
            step.key = user;
            let shown = |text: &str| {
                let text = REQUESTED_BY.replace_all(text, r#""requested_by":"$1""#);
                masked(&text, case.now)
            };
            let theirs = |text: &str| shown(text);
            let ours = |text: &str| {
                let called = |text: String, (user, role): &(String, String)| text.replace(user, role);
                let text = people.iter().fold(text.to_owned(), called);
                match itinerary == case.itinerary {
                    true => shown(&text),
                    false => shown(&text.replace(&itinerary, &case.itinerary)),
                }
            };
            if !case.itinerary.is_empty() {
                step.target = step.target.replace(&case.itinerary, &itinerary);
            }
            made_up::quote::ASKED.lock().unwrap().clear();
            let answer = send(&server, &step, &itinerary).await;
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());

            let mut differences = Vec::new();
            let is_explained = is_explained(&step, &answer);
            if !is_explained {
                differences = golden::differences(
                    &json!([step.status, theirs(&step.message)]),
                    &json!([answer.status, ours(&answer.message)]),
                );
            }
            let go = forget_known(&step, theirs(own_words(&recorded(&step))));
            let rust = forget_known(&step, ours(own_words(&answer.body)));
            if go != rust && !is_explained {
                let parsed = |text: &str| serde_json::from_str(text).unwrap_or(Value::from(text));
                differences.extend(golden::differences(&parsed(&go), &parsed(&rust)));
                differences.push(format!("the bytes differ: go {go}, rust {rust}"));
            }
            let parsed = |text: String| serde_json::from_str::<Value>(&text).unwrap();
            let log = session(&server, &answer.session).await?;
            let mut log = parsed(ours(&log.to_string()));
            if is_explained {
                log["answered"] = step.session["answered"].clone();
            }
            differences.extend(golden::differences(&step.session, &log));
            differences.extend(golden::differences(&step.asked, &json!(asked)));
            let rows = parsed(ours(&rows(&itinerary).await?.to_string()));
            differences.extend(golden::differences(&parsed(theirs(&step.rows.to_string())), &rows));

            let request = match &*step.target {
                "Cancel" => json!(read::<pb::CancelBookingRequest>(&step.request)).to_string(),
                "GetCancelPenalties" => json!(read::<pb::GetCancelPenaltiesRequest>(&step.request)).to_string(),
                _ => step.request.clone(),
            };
            let label = |difference| {
                format!(
                    "case {at} step {n} {} {} {request}: {difference}",
                    step.key, step.target
                )
            };
            let is_broken = !differences.is_empty();
            found.extend(differences.into_iter().map(label));
            if is_broken {
                break;
            }
        }
        clean().await?;
        if golden::is_enough(&found) {
            break;
        }
    }
    golden::assert_none(&found);
    Ok(())
}
