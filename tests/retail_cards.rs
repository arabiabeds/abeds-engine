//! Bookings of made-up agencies that are paid by card, from the quote to the refund. Compared with what the Go service
//! answers, writes, and asks its card provider and its suppliers: see `parity/goldens/retail_cards`. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`.

#[path = "desk/cancels.rs"]
mod cancels;
mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "desk/post.rs"]
mod post;

use std::sync::{Arc, LazyLock};

use abeds_retail::RetailService;
use app::services::session_log::SessionLog;
use desk::card_provider::CardProvider;
use desk::offers::Offers;
use desk::operator::Operator;
use desk::recorded::{Masks, Sessions};
use desk::{clean, difference, regex, run};
use laravel::db;
use laravel::testing::prelude::*;
use regex::{Captures, Regex};
use serde::Deserialize;
use serde_json::{Value, json};

const ROWS: &str = include_str!("../parity/goldens/retail_cards/rows.sql");

static GIVEN: LazyLock<Regex> = LazyLock::new(|| regex(r#""(quote|session)_id":"((?:rq|ps)_[^"]+)""#));

/// A search and what became of the quotes of what it found.
#[derive(Deserialize)]
struct Case {
    user: i64,
    /// Whether the provider gives the browser a token for a card.
    #[serde(default)]
    token: bool,
    /// How many cards the provider had before.
    made: usize,
    steps: Vec<Step>,
}

/// A request of an agent. Without a user it is the provider's, or an operator's when it goes to the portal. Without a
/// request it is the pass that a server makes by itself.
#[derive(Deserialize)]
struct Step {
    #[serde(default)]
    before: Vec<String>,
    /// What the browser, the bank and the provider do first.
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
    asked: Value,
    /// What the provider was asked to do.
    #[serde(default)]
    cards: Vec<String>,
    /// Whether the request belongs to the session of the search.
    #[serde(default)]
    session: bool,
    #[serde(default)]
    booking: i64,
    #[serde(default)]
    rows: Value,
}

/// The tests of this file take turns, because they have the same agencies.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn on_the_clone() -> Application {
    desk::app_at(include_str!("../parity/goldens/retail_cards/recorded_at"))
}

#[laravel::test(app = on_the_clone)]
async fn cards_are_charged_and_refunded_as_by_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let kept: Vec<(String, String)> = db::query!("SELECT key, value FROM own_portal.retail_settings")
        .select_as()
        .await?;
    clean().await?;
    desk::script(include_str!("../parity/goldens/retail_cards/agencies.sql")).await?;
    let search = desk::open(&app).await?;
    let provider = Arc::new(CardProvider::default());
    app.swap(desk::retail(&search)?.with_cards(provider.clone(), "https://agents.example.com/"));
    let retail: Arc<RetailService> = app.resolve::<RetailService>().await.into();
    // The portal keeps the services it finds now.
    let operator = Operator::sign_in(&app).await?;

    let log = app.resolve::<SessionLog>().await;

    let (mut found, mut count) = (Vec::new(), 0);
    'cases: for (at, case) in desk::lines::<Case>("retail_cards/cards.jsonl.gz").enumerate() {
        provider.go_on_as(case.token, case.made);
        let mut offers = Offers::of_user(&search, case.user).await?;
        let (mut go, mut rust) = (Masks::default(), Masks::default());
        let (mut searched, mut in_session) = (String::new(), String::new());
        let mut sessions = Sessions::default();
        // Some of its answers are good for five minutes, and all cases take longer.
        *made_up::quote::NOW.lock().unwrap() = Some(made_up::clock());
        let (mut quote, mut payment) = (String::new(), String::new());
        for (n, step) in case.steps.iter().enumerate() {
            count += 1;
            for sql in &step.before {
                run(sql).await?;
            }
            for event in &step.events {
                provider.happens(event);
            }
            made_up::quote::ASKED.lock().unwrap().clear();
            let given = |text: &str| {
                let text = text.replace("<search>", &searched).replace("<quote>", &quote);
                text.replace("<payment>", &payment)
            };
            let body = given(&offers.resolve(&step.body));
            let (method, target) = step.request.split_once(' ').unwrap_or_default();
            let (mut target, is_search) = (given(target), target.ends_with("/searches"));
            let (mut status, mut answer, mut session) = (0, String::new(), String::new());
            if target.is_empty() {
                retail.look_after_payments().await?;
                retail.confirm_answered().await?;
                retail.settle_reviews().await?;
            } else if target.starts_with("/api/") {
                target = target.replace("<itinerary>", &itinerary_of(step.booking).await?);
                (status, answer) = operator.send(method, &target, "").await;
            } else {
                let request = match step.user {
                    0 => desk::anonymous(&app, method, &target).header("stripe-signature", "signed"),
                    user => desk::request(&app, user, method, &target).await,
                };
                let response = request.body(body).await;
                status = response.status().as_u16();
                session = response.header("x-abeds-session").unwrap_or_default().to_owned();
                if !session.is_empty() {
                    sessions.ended(&log, &session).await?;
                }
                answer = response.text();
            }
            let asked = std::mem::take(&mut *made_up::quote::ASKED.lock().unwrap());
            let cards = provider.asked();

            let mut problems = golden::differences(&json!(step.status), &json!(status));
            if is_search {
                // Searches have a test of their own.
                while !answer.contains("\"complete\":true") {
                    let state: Value = serde_json::from_str(&answer).unwrap();
                    let (id, seen) = (state["search_id"].as_str().unwrap(), &state["revision"]);
                    let target = format!("/retail/v1/searches/{id}?after={seen}");
                    answer = desk::request(&app, step.user, "GET", &target).await.await.text();
                }
                let state: Value = serde_json::from_str(&answer).unwrap();
                searched = state["search_id"].as_str().unwrap().to_owned();
                offers.named(&answer);
                in_session = session;
            } else {
                if let Some(id) = GIVEN.captures(&answer) {
                    match &id[1] {
                        "quote" if target.ends_with("/quotes") => quote = id[2].to_owned(),
                        "session" => payment = id[2].to_owned(),
                        _ => {}
                    }
                }
                let cents = |penalty: &Captures| {
                    let penalty = (penalty[1].parse::<f64>().unwrap() * 100.0).round() / 100.0;
                    format!("\"penalty\":{penalty}")
                };
                let theirs = go.hide(&cancels::PENALTY.replace_all(&step.answer, cents));
                let ours = rust.hide(&offers.named(&answer));
                if ours != theirs {
                    problems.push(difference("answer", &ours, &theirs));
                }
                problems.extend(golden::differences(&step.asked, &json!(asked)));
                problems.extend(golden::differences(
                    &go.value(&json!(step.cards)),
                    &rust.value(&json!(cards)),
                ));
                let is_in_session = !session.is_empty() && session == in_session;
                problems.extend(golden::differences(&json!(step.session), &json!(is_in_session)));
            }
            if step.booking != 0 {
                let rows = db::default_connection()?.query(ROWS).bind(step.booking);
                let rows = rows.select_one_as::<(String,)>().await?.unwrap().0;
                let rows = offers.named(&rows.replace(&operator.name, "operator"));
                let mut rows: Value = serde_json::from_str(&rust.hide(&rows))?;
                let theirs = go.value(&step.rows);
                desk::recorded::forget_boards(&theirs, &mut rows);
                problems.extend(golden::differences(&theirs, &rows));
            }
            let label = format!("case {at} step {n} user {}: {} {}", step.user, step.request, step.body);
            found.extend(problems.into_iter().map(|problem| format!("{label}\n{problem}")));
            // From here on every id would be another one.
            if !found.is_empty() {
                break 'cases;
            }
        }
    }

    for (key, value) in kept {
        db::query!("UPDATE own_portal.retail_settings SET value = {value} WHERE key = {key}")
            .update()
            .await?;
    }
    clean().await?;
    golden::assert_none(&found);
    assert!(count > 4000, "only {count} steps were compared");
    Ok(())
}

async fn itinerary_of(booking: i64) -> laravel::Result<String> {
    let itinerary = db::query!("SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = {booking}");
    Ok(itinerary.scalar::<String>().await?.unwrap_or_default())
}

/// Here the bookings are written, so that they have cards that were refunded before, or never charged.
#[laravel::test(app = on_the_clone)]
async fn cards_get_back_what_the_go_service_gives_them(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let count = cancels::compare(&app, "retail_cards/cancels.jsonl.gz", ROWS).await?;
    assert!(count > 4000, "only {count} steps were compared");
    Ok(())
}
