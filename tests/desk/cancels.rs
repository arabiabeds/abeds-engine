//! Bookings of made-up agencies that are given back, compared with a recording of the Go service: one of those on credit
//! and one of those that were paid by card.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use abeds_retail::RetailService;
use abeds_sessionlog::SessionId;
use app::services::session_log::SessionLog;
use laravel::db;
use laravel::testing::prelude::*;
use regex::{Captures, Regex};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::desk::card_provider::CardProvider;
use crate::desk::operator::Operator;
use crate::desk::recorded::{Masks, session};
use crate::desk::{self, clean, difference, regex, run};
use crate::post::{Journal, Letter};
use crate::{golden, made_up};

/// Go subtracts the refund from the price and answers what a computer makes of that, 0.10000000000000009.
pub static PENALTY: LazyLock<Regex> = LazyLock::new(|| regex(r#""penalty":(\d+\.\d{3,})"#));

/// One booking and what is done to it.
#[derive(Deserialize)]
struct Case {
    booking: i64,
    /// The SQL that writes it.
    #[serde(default)]
    setup: Option<Vec<String>>,
    steps: Vec<Step>,
}

/// A request of an agent, or of an operator when there is no user. Without a request it is the pass over all bookings
/// that a server makes by itself.
#[derive(Deserialize)]
struct Step {
    #[serde(default)]
    before: Vec<String>,
    /// What happens at the card provider.
    #[serde(default)]
    events: Vec<Vec<String>>,
    #[serde(default)]
    user: i64,
    #[serde(default)]
    request: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    status: u16,
    #[serde(default)]
    answer: String,
    #[serde(default)]
    session: Value,
    #[serde(default)]
    asked: Value,
    #[serde(default)]
    rows: Value,
    /// What the card provider was asked to do.
    #[serde(default)]
    cards: Vec<String>,
    #[serde(default)]
    letters: Vec<Letter>,
}

/// Goes through a recording of `parity/goldens` and returns how many steps it has. `rows_of` reads what is left of a
/// booking. The e-mails are compared when the application keeps them: see [`post`](crate::post).
pub async fn compare(app: &Application, file: &str, rows_of: &'static str) -> laravel::Result<usize> {
    let buffer = db::query!("SELECT value FROM own_portal.retail_settings WHERE key = 'cancel_buffer_hours'");
    let buffer = buffer.scalar::<String>().await?;
    clean().await?;
    desk::script(include_str!("../../parity/goldens/retail_cancel/agencies.sql")).await?;
    let search = desk::open(app).await?;
    let provider = Arc::new(CardProvider::default());
    app.swap(desk::retail(&search)?.with_cards(provider.clone(), "https://agents.example.com"));
    let operator = Operator::sign_in(app).await?;
    let retail: Arc<RetailService> = app.resolve::<RetailService>().await.into();
    let log = app.resolve::<SessionLog>().await;

    let keeps_letters = app.config().mail.default == "kept";
    let mut journal = Journal::default();
    let (mut found, mut count) = (Vec::new(), 0);
    for (at, case) in desk::lines::<Case>(file).enumerate() {
        for sql in case.setup.iter().flatten() {
            run(sql).await?;
        }
        let (mut go, mut rust) = (Masks::default(), Masks::default());
        for (n, step) in case.steps.iter().enumerate() {
            count += 1;
            for sql in &step.before {
                run(sql).await?;
            }
            for event in &step.events {
                provider.happens(event);
            }
            made_up::quote::ASKED.lock().unwrap().clear();
            let (mut status, mut answer, mut recorded) = (0, String::new(), Value::Null);
            match (step.request.split_once(' '), step.user) {
                (None, _) => {
                    retail.look_after_payments().await?;
                    retail.confirm_answered().await?;
                    retail.settle_reviews().await?;
                }
                (Some((method, target)), 0) => {
                    (status, answer) = operator.send(method, target, &step.body).await;
                }
                (Some((method, target)), user) => {
                    let request = desk::request(app, user, method, target).await;
                    let response = request.body(step.body.clone()).await;
                    status = response.status().as_u16();
                    if let Some(id) = response.header("x-abeds-session") {
                        recorded = ended(&log, id).await?;
                    }
                    answer = response.text();
                    if target.ends_with("/change-requests") {
                        made_up::all_requests_sent().await?;
                    }
                }
            }
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());

            let mut problems = golden::differences(&json!(step.status), &json!(status));
            if answer.contains("Invalid JSON body: ") {
                // The framework refuses what is no JSON at all, in its own words, and before anybody asks who may do
                // that.
                assert!(status == 400 && [400, 404].contains(&step.status), "{}", step.answer);
                continue;
            }
            if step.status == 500 && answer.contains("no active room that can be cancelled") {
                // Go cannot tell what becomes of a room when the whole booking is gone.
                break;
            }
            let cents = |penalty: &Captures| {
                let penalty = (penalty[1].parse::<f64>().unwrap() * 100.0).round() / 100.0;
                format!("\"penalty\":{penalty}")
            };
            let theirs = go.hide(&PENALTY.replace_all(&step.answer, cents));
            let ours = rust.hide(&answer);
            if ours != theirs {
                problems.push(difference("answer", &ours, &theirs));
            }
            problems.extend(golden::differences(&step.asked, &json!(asked)));
            problems.extend(golden::differences(&json!(step.cards), &json!(provider.asked())));
            problems.extend(golden::differences(&go.value(&step.session), &rust.value(&recorded)));
            let rows = db::default_connection()?.query(rows_of).bind(case.booking);
            let rows = rows.select_one_as::<(String,)>().await?.unwrap().0;
            let rows = rows.replace(&operator.name, "operator");
            let rows: Value = serde_json::from_str(&rust.hide(&rows))?;
            problems.extend(golden::differences(&go.value(&step.rows), &rows));
            if keeps_letters {
                problems.extend(journal.differences(&step.letters, &mut go, &mut rust).await?);
            }
            let label = format!("case {at} step {n} user {}: {} {}", step.user, step.request, step.body);
            let is_broken = !problems.is_empty();
            found.extend(problems.into_iter().map(|problem| format!("{label}\n{problem}")));
            if is_broken {
                break;
            }
        }
        // The next passes have nothing to do with it.
        let booking = case.booking;
        db::query!("UPDATE own_portal.retail_bookings SET status = 'cancelled' WHERE id = {booking}")
            .update()
            .await?;
        if golden::is_enough(&found) {
            break;
        }
    }

    db::query!("UPDATE own_portal.retail_settings SET value = {buffer} WHERE key = 'cancel_buffer_hours'")
        .update()
        .await?;
    clean().await?;
    golden::assert_none(&found);
    Ok(count)
}

/// The session of a request that has been answered, once that is written, without the notes in it.
async fn ended(log: &SessionLog, id: &str) -> laravel::Result<Value> {
    let store = log.0.as_ref().unwrap();
    for _ in 0..2000 {
        store.flush().await;
        if let Some(found) = store.find(&SessionId::parse(id).unwrap()).await?
            && store
                .entries(&found)
                .await?
                .last()
                .is_some_and(|last| last.kind == "client_response")
        {
            let mut session = session(log, id).await?;
            session.as_object_mut().unwrap().remove("notes");
            return Ok(session);
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("the session {id} does not end");
}
