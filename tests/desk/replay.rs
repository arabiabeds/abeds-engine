//! Quotes and bookings of made-up agencies, compared with a recording of the Go service: one where every booking stands
//! for itself, and one where most of them are changed to another stay.

use std::sync::{Arc, LazyLock};

use abeds_booking::BookingService;
use abeds_retail::RetailService;
use app::services::session_log::SessionLog;
use laravel::db;
use laravel::testing::prelude::*;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::desk::offers::Offers;
use crate::desk::recorded::{Masks, Sessions, forget_boards, session};
use crate::desk::{self, clean, difference, regex, run};
use crate::post::{Journal, Letter};
use crate::{golden, made_up};

const ROWS: &str = include_str!("../../parity/goldens/retail_bookings/rows.sql");
const CLIENT_ROWS: &str = include_str!("../../parity/goldens/retail_api/rows.sql");

static NOTED: LazyLock<Regex> = LazyLock::new(|| regex(r#""id":\d+,("agency_id":\d+,"booking_id":\d+,"kind")"#));
static QUOTE: LazyLock<Regex> = LazyLock::new(|| regex(r#""quote_id":"([^"]+)""#));

/// A search and what was done with what it found, or SQL that runs between two of them.
#[derive(Deserialize)]
struct Case {
    #[serde(default)]
    sql: Vec<String>,
    #[serde(default)]
    user: i64,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    sessions: Vec<Value>,
}

/// A request, or what a server does by itself every few minutes when it has none. Offers are written as the supplier's
/// rate ids, and the nth quote that was given as `<quote n>`.
#[derive(Deserialize)]
struct Step {
    #[serde(default)]
    before: Vec<String>,
    user: i64,
    request: String,
    #[serde(default)]
    body: String,
    status: u16,
    #[serde(default)]
    answer: String,
    /// The place of its session in those of the case, or -1.
    session: i64,
    #[serde(default)]
    asked: Value,
    /// The booking whose rows are recorded.
    #[serde(default)]
    booking: i64,
    #[serde(default)]
    rows: Value,
    #[serde(default)]
    letters: Vec<Letter>,
    /// The booking of an API client whose rows are recorded, by its itinerary.
    #[serde(default)]
    client: i64,
    #[serde(default)]
    client_rows: Value,
}

/// Goes through a recording of `parity/goldens` and returns how many steps it has. The e-mails are compared when the
/// application keeps them: see [`post`](crate::post).
pub async fn compare(app: &Application, file: &str) -> laravel::Result<usize> {
    let mut cases = desk::lines::<Case>(file).peekable();
    let kept: Vec<(String, String)> = db::query!("SELECT key, value FROM own_portal.retail_settings")
        .select_as()
        .await?;

    clean().await?;
    while let Some(case) = cases.next_if(|case| case.user == 0) {
        for sql in &case.sql {
            run(sql).await?;
        }
    }
    let search = desk::open(app).await?;
    let log = app.resolve::<SessionLog>().await;
    let retail = app.resolve::<RetailService>().await;
    let bookings: Arc<BookingService> = app.resolve::<BookingService>().await.into();

    let keeps_letters = app.config().mail.default == "kept";
    let mut journal = Journal::default();
    let (mut found, mut count) = (Vec::new(), 0);
    for (at, case) in cases.enumerate() {
        for sql in &case.sql {
            run(sql).await?;
        }
        // Some of its answers are good for five minutes, and all cases take longer.
        *made_up::quote::NOW.lock().unwrap() = Some(made_up::clock());
        let mut offers = Offers::of_user(&search, case.user).await?;
        let (mut go, mut rust) = (Masks::default(), Masks::default());
        let (mut searched, mut quotes) = (String::new(), Vec::<String>::new());
        let mut sessions = Sessions::default();
        for (n, step) in case.steps.iter().enumerate() {
            count += 1;
            for sql in &step.before {
                run(sql).await?;
            }
            made_up::quote::ASKED.lock().unwrap().clear();
            if step.request.is_empty() {
                bookings.settle_changes().await?;
                retail.confirm_answered().await?;
                retail.settle_open().await?;
                retail.end_changes().await?;
                retail.settle_reviews().await?;
                let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());
                let mut problems = golden::differences(&go.value(&step.asked), &rust.value(&json!(asked)));
                if keeps_letters {
                    problems.extend(journal.differences(&step.letters, &mut go, &mut rust).await?);
                }
                found.extend(
                    problems
                        .into_iter()
                        .map(|problem| format!("case {at} step {n}: {problem}")),
                );
                continue;
            }
            let mut body = offers.resolve(&step.body).replace("<search>", &searched);
            for (n, id) in quotes.iter().enumerate() {
                body = body.replace(&format!("<quote {n}>"), id);
            }
            let (method, target) = step.request.split_once(' ').unwrap();
            let request = desk::request(app, step.user, method, target).await;
            let response = request.body(body).await;
            let status = response.status().as_u16();
            let session = response.header("x-abeds-session").unwrap_or_default().to_owned();
            let mut answer = response.text();
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());
            let place = match session.as_str() {
                "" => -1,
                _ => sessions.ended(&log, &session).await?,
            };

            let mut problems = golden::differences(&json!([step.status, step.session]), &json!([status, place]));
            if target.ends_with("/searches") {
                // Searches have a test of their own.
                while !answer.contains("\"complete\":true") {
                    let state: Value = serde_json::from_str(&answer).unwrap();
                    let (id, seen) = (state["search_id"].as_str().unwrap(), &state["revision"]);
                    let target = format!("/retail/v1/searches/{id}?after={seen}");
                    answer = desk::request(app, step.user, "GET", &target).await.await.text();
                }
                let state: Value = serde_json::from_str(&answer).unwrap();
                searched = state["search_id"].as_str().unwrap().to_owned();
                offers.named(&answer);
            } else {
                if let Some(id) = QUOTE.captures(&answer).filter(|_| status == 200) {
                    quotes.push(id[1].to_owned());
                }
                // The journal counts on from wherever it was.
                let (theirs, ours) = (NOTED.replace_all(&step.answer, "$1"), NOTED.replace_all(&answer, "$1"));
                let (theirs, ours) = (go.hide(&theirs), rust.hide(&offers.named(&ours)));
                if ours != theirs {
                    problems.push(difference("answer", &ours, &theirs));
                }
                problems.extend(golden::differences(&go.value(&step.asked), &rust.value(&json!(asked))));
            }
            for (rows_of, id, theirs) in [
                (CLIENT_ROWS, step.client, &step.client_rows),
                (ROWS, step.booking, &step.rows),
            ] {
                if id == 0 {
                    continue;
                }
                let rows = db::default_connection()?.query(rows_of).bind(id);
                let rows = rows.select_one_as::<(String,)>().await?.unwrap().0;
                let mut rows: Value = serde_json::from_str(&rust.hide(&offers.named(&rows)))?;
                let theirs = go.value(theirs);
                forget_boards(&theirs, &mut rows);
                problems.extend(golden::differences(&theirs, &rows));
            }
            if keeps_letters {
                problems.extend(journal.differences(&step.letters, &mut go, &mut rust).await?);
            }
            let label = format!("case {at} step {n} user {}: {} {}", step.user, step.request, step.body);
            found.extend(problems.into_iter().map(|problem| format!("{label}\n{problem}")));
        }
        for (n, theirs) in case.sessions.iter().enumerate().take(sessions.0.len()) {
            let ours = session(&log, &sessions.0[n].0).await?;
            let ours = rust.value(&serde_json::from_str(&offers.named(&ours.to_string()))?);
            let problems = golden::differences(&go.value(theirs), &ours).into_iter();
            found.extend(problems.map(|problem| format!("case {at} session {n}: {problem}")));
        }
        if golden::is_enough(&found) {
            break;
        }
    }

    for (key, value) in kept {
        db::query!("UPDATE own_portal.retail_settings SET value = {value} WHERE key = {key}")
            .update()
            .await?;
    }
    clean().await?;
    golden::assert_none(&found);
    println!("{} e-mails are only ours", journal.ours);
    Ok(count)
}
