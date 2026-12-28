//! What agents offer to their customers, compared with the Go service: every answer, every sheet of paper and every
//! e-mail. See `parity/goldens/retail_offers`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "desk/post.rs"]
mod post;

use std::io::Cursor;
use std::sync::LazyLock;

use abeds_retail::RetailService;
use image::{DynamicImage, ImageFormat};
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::desk::offers::Offers;
use crate::desk::papers::{self, Drawn};
use crate::desk::recorded::Masks;
use crate::desk::{difference, run};
use crate::post::{Journal, Letter};

const CLEAN: &str = include_str!("../parity/goldens/retail_bookings/clean.sql");

/// The number of an e-mail in the journal, which other tests write to as well.
static NOTED: LazyLock<Regex> = LazyLock::new(|| desk::regex(r#""id":\d+,"kind""#));

#[derive(Deserialize)]
struct Case {
    #[serde(default)]
    setup: Vec<String>,
    #[serde(default)]
    user: i64,
    #[serde(default)]
    steps: Vec<Step>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Step {
    before: Vec<String>,
    user: i64,
    request: String,
    body: String,
    status: u16,
    answer: String,
    disposition: String,
    title: String,
    sheets: Vec<Drawn>,
    letters: Vec<Letter>,
}

fn on_the_clone() -> Application {
    post::app_at(include_str!("../parity/goldens/retail_offers/recorded_at"))
}

/// The database has room for one of these tests at a time.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[laravel::test(app = on_the_clone)]
async fn customers_are_offered_what_the_go_service_offers_them(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let _photos = photos();
    let kept: Vec<(String, String)> = db::query!("SELECT key, value FROM own_portal.retail_settings")
        .select_as()
        .await?;
    desk::script(CLEAN).await?;
    desk::script(include_str!("../parity/goldens/retail_cancel/agencies.sql")).await?;
    let mut cases = desk::lines::<Case>("retail_offers/offers.jsonl.gz");
    for sql in cases.next().unwrap().setup {
        run(&sql).await?;
    }
    let search = desk::open(&app).await?;
    let service = app.resolve::<RetailService>().await;

    let mut journal = Journal::default();
    let (mut steps, mut sheets, mut found) = (0, 0, Vec::new());
    for (at, case) in cases.enumerate() {
        *made_up::quote::NOW.lock().unwrap() = Some(made_up::clock());
        let mut offers = Offers::of_user(&search, case.user).await?;
        let (mut go, mut rust, mut searched) = (Masks::default(), Masks::default(), String::new());
        for (n, step) in case.steps.iter().enumerate() {
            steps += 1;
            for sql in &step.before {
                run(sql).await?;
            }
            let body = offers.resolve(&step.body).replace("<search>", &searched);
            let (method, target) = step.request.split_once(' ').unwrap();
            let request = desk::request(&app, step.user, method, target).await;
            let response = request.body(body).await;
            let status = response.status().as_u16();

            let mut problems = golden::differences(&json!(step.status), &json!(status));
            if target.ends_with("/searches") {
                // Searches have a test of their own.
                let mut answer = response.text();
                while status == 200 && !answer.contains("\"complete\":true") {
                    let state: Value = serde_json::from_str(&answer)?;
                    let (id, seen) = (state["search_id"].as_str().unwrap(), &state["revision"]);
                    let target = format!("/retail/v1/searches/{id}?after={seen}");
                    answer = desk::request(&app, step.user, "GET", &target).await.await.text();
                }
                let state: Value = serde_json::from_str(&answer)?;
                searched = state["search_id"].as_str().unwrap_or_default().to_owned();
                offers.named(&answer);
            } else if step.sheets.is_empty() || status != 200 {
                let hidden = |text: String| NOTED.replace_all(&text, r#""id":0,"kind""#).into_owned();
                let theirs = hidden(go.hide(&step.answer));
                let ours = hidden(rust.hide(&offers.named(&response.text())));
                if ours != theirs {
                    problems.push(difference("answer", &ours, &theirs));
                }
            } else {
                assert!(response.bytes().starts_with(b"%PDF-"), "{target}");
                let disposition = response.header("content-disposition").unwrap_or_default();
                problems.extend(golden::differences(&json!(step.disposition), &json!(disposition)));
                sheets += step.sheets.len();
                let (path, query) = target.split_once('?').unwrap_or((target, ""));
                let id = path.split('/').nth(4).unwrap().parse().unwrap();
                let mut query = query.split('&');
                let language = query.find_map(|part| part.strip_prefix("lang=")).unwrap_or_default();
                let who = desk::principal(&app, step.user).await;
                let document = service.offer_document(&who, id, language).await?;
                problems.extend(papers::compare(&document.paper, &step.title, &step.sheets));
            }
            if step.request == "POST /retail/v1/offers" {
                // A new row has the time of the real clock, and lists are in the order of the last change.
                run("UPDATE own_portal.retail_offers SET updated_at = now() WHERE updated_at > now()").await?;
            }
            problems.extend(journal.differences(&step.letters, &mut go, &mut rust).await?);
            let label = format!("case {at} step {n} user {}: {} {}", step.user, step.request, step.body);
            found.extend(problems.into_iter().map(|problem| format!("{label}\n{problem}")));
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
    desk::script(CLEAN).await?;
    golden::assert_none(&found);
    assert!(steps > 4000 && sheets > 300, "{steps} steps, {sheets} sheets");
    Ok(())
}

/// The Go service adds the same rate again, so its recordings do not say what happens here.
#[laravel::test(app = on_the_clone)]
async fn an_offer_has_the_same_rate_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let _photos = photos();
    desk::script(CLEAN).await?;
    desk::script(include_str!("../parity/goldens/retail_cancel/agencies.sql")).await?;
    desk::open(&app).await?;

    let stay = json!({"destination": "Dubai", "checkin": "2027-06-03", "checkout": "2027-06-05"});
    let mut found = send(&app, "POST", "searches", &stay).await.json();
    while found["complete"] == false {
        let (id, seen) = (found["search_id"].as_str().unwrap(), &found["revision"]);
        found = send(&app, "GET", &format!("searches/{id}?after={seen}"), &json!({}))
            .await
            .json();
    }
    let rate = &found["hotels"][0]["rooms"][0]["rates"][0]["offer_id"];
    let form = json!({"title": "100% yours", "customer_name": "Jane"});
    let offer = send(&app, "POST", "offers", &form).await.json();
    let one = format!("offers/{}", offer["id"]);

    let lines = format!("{one}/lines");
    let form = json!({"search_id": found["search_id"], "offer_ids": [rate, rate]});
    let (first, second) = tokio::join!(send(&app, "POST", &lines, &form), send(&app, "POST", &lines, &form));
    for added in [first, second] {
        added.assert_ok();
    }
    let offer = send(&app, "GET", &one, &json!({})).await.json();
    assert_eq!(offer["line_count"], 1);

    // Its price stays what the agent made of it.
    let line = format!("{lines}/{}", offer["lines"][0]["id"]);
    let priced = send(&app, "PUT", &line, &json!({"markup_value": 25})).await;
    let priced = priced.json()["total"].clone();
    let again = send(&app, "POST", &lines, &form).await.json();
    assert_eq!((&again["line_count"], &again["total"]), (&json!(1), &priced));

    // Signs that mean something to the database are text to an agent.
    for (text, count) in [("0%25%20Y", 1), ("%25", 1), ("_", 0), ("1%25", 0)] {
        let list = send(&app, "GET", &format!("offers?q={text}"), &json!({})).await;
        assert_eq!(list.json()["total"], count, "{text}");
    }

    // It names a customer, so nobody on the way may keep it.
    let paper = send(&app, "GET", &format!("{one}/pdf"), &json!({})).await;
    assert_eq!(paper.header("cache-control"), Some("private, no-store"));
    desk::script(CLEAN).await
}

async fn send(app: &Application, method: &str, target: &str, form: &Value) -> TestResponse {
    let request = desk::request(app, 9_000_001, method, &format!("/retail/v1/{target}")).await;
    request.body(form.to_string()).await
}

/// The photos of the recorder: which one a hotel has follows from its address.
fn photos() -> HttpFake {
    client::fake()
        .with("*", |request: &Request| {
            let sum: usize = request.url().bytes().map(usize::from).sum();
            let (width, height, format) = match sum % 7 {
                0 => return client::response().status(404),
                1 => (100, 50, ImageFormat::Jpeg),
                2 => (60, 90, ImageFormat::Png),
                3 | 4 => (400, 280, ImageFormat::Jpeg),
                5 => return client::response().body("GIF89a, but no picture"),
                _ => (1280, 400, ImageFormat::Jpeg),
            };
            let mut file = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(width, height)
                .write_to(&mut file, format)
                .unwrap();
            client::response().body(file.into_inner())
        })
        .prevent_stray_requests()
}
