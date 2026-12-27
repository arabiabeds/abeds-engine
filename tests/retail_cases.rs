//! What agencies bring to our staff, compared with the Go service: disputes, the assistant, support tickets, and how
//! Salesforce hears of them. See `parity/goldens/retail_cases`. Needs the clone `abeds_catalogue`: see
//! `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex};

use abeds_retail::{Assistant, CaseOwners, Cases, RetailService};
use abeds_salesforce::{Account, Credentials, Salesforce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use laravel::db;
use laravel::http::client::{self, Request};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use regex::{Captures, Regex};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::desk::recorded::Masks;
use crate::desk::{difference, run};

const CLEAN: &str = include_str!("../parity/goldens/retail_bookings/clean.sql");
const ASSISTANT: &str = "http://ai.parity.example";
const SALESFORCE: &str = "https://salesforce.parity.example";
const USER: i64 = 9_000_001;

/// The minute of a message in the conversation that our staff gets. Only the recorder's own messages have a fixed one.
static MINUTE: LazyLock<Regex> = LazyLock::new(|| desk::regex(r"\[(\d{4}-\d\d)-\d\d \d\d:\d\d\]"));

#[derive(Default, Deserialize)]
#[serde(default)]
struct Step {
    before: Vec<String>,
    user: i64,
    request: String,
    body: String,
    status: u16,
    answer: String,
    #[serde(rename = "type")]
    content_type: String,
    disposition: String,
    /// In base64.
    file: String,
    replies: VecDeque<String>,
    asked: Vec<Value>,
    transcript: String,
}

#[derive(Deserialize)]
struct Round {
    before: Vec<String>,
    exchanges: Vec<Exchange>,
    rows: Value,
}

#[derive(Clone, Deserialize)]
struct Exchange {
    request: String,
    #[serde(default)]
    body: Value,
    status: u16,
    answer: Value,
}

fn on_the_clone() -> Application {
    desk::app_at(include_str!("../parity/goldens/retail_cases/recorded_at"))
}

/// The database has room for one of these tests at a time.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Puts the agencies and their bookings into the database, and the site over them.
async fn open(app: &Application, equip: impl FnOnce(RetailService) -> RetailService) -> laravel::Result<()> {
    desk::script(CLEAN).await?;
    desk::script(include_str!("../parity/goldens/retail_cancel/agencies.sql")).await?;
    desk::script(include_str!("../parity/goldens/retail_cases/setup.sql")).await?;
    let search = desk::open(app).await?;
    app.swap(equip(desk::retail(&search)?));
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn disputes_go_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app, |service| service).await?;
    let (mut go, mut rust) = (Masks::default(), Masks::default());
    let (mut steps, mut files, mut found) = (0, 0, Vec::new());
    for step in desk::lines::<Step>("retail_cases/disputes.jsonl.gz") {
        steps += 1;
        files += usize::from(!step.file.is_empty());
        let response = send_step(&app, &step).await?;
        let problems = if step.file.is_empty() {
            // The decoder of each service has its own words for what is no base64.
            if step.answer.contains("illegal base64") {
                assert!(response.text().contains("base64"), "{}", response.text());
                golden::differences(&json!(step.status), &json!(response.status().as_u16()))
            } else {
                answers(&step, &response, &mut go, &mut rust)
            }
        } else {
            let ours = json!([
                response.status().as_u16(),
                response.header("content-type"),
                saved_as(response.header("content-disposition").unwrap()),
                STANDARD.encode(response.bytes()),
            ]);
            let theirs = json!([step.status, step.content_type, saved_as(&step.disposition), step.file]);
            golden::differences(&theirs, &ours)
        };
        note(&mut found, steps, &step, problems);
        if golden::is_enough(&found) {
            break;
        }
    }
    desk::script(CLEAN).await?;
    golden::assert_none(&found);
    assert!(steps > 1500 && files > 30, "{steps} steps, {files} files");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn support_goes_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    static REPLIES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

    let _turn = TURN.lock().await;
    let model = client::fake()
        .with("*", |_: &Request| {
            let reply = REPLIES.lock().unwrap().pop_front();
            match reply.as_deref() {
                None | Some("!") => client::response().status(500),
                Some(reply) => client::response().body(reply.to_owned()),
            }
        })
        .prevent_stray_requests();
    open(&app, |service| service.with_assistant(Assistant::new(ASSISTANT, None))).await?;
    let (mut go, mut rust) = (Masks::default(), Masks::default());
    let (mut steps, mut asked, mut found) = (0, 0, Vec::new());
    for step in desk::lines::<Step>("retail_cases/support.jsonl.gz") {
        steps += 1;
        REPLIES.lock().unwrap().clone_from(&step.replies);
        let response = send_step(&app, &step).await?;
        let mut problems = answers(&step, &response, &mut go, &mut rust);

        let sent = model.sent().split_off(asked);
        asked += sent.len();
        problems.extend(golden::differences(&json!(step.asked.len()), &json!(sent.len())));
        for (request, theirs) in sent.iter().zip(&step.asked) {
            assert_eq!(request.url(), format!("{ASSISTANT}/custom"));
            let mut theirs = theirs.clone();
            if theirs["data"]["tool_results"].is_null() {
                theirs["data"]["tool_results"] = json!([]);
            }
            let ours: Value = serde_json::from_slice(request.body())?;
            problems.extend(golden::differences(&go.value(&theirs), &rust.value(&ours)));
        }
        if !step.transcript.is_empty() {
            let id = response.json()["id"].as_i64();
            let ours = db::query!("SELECT transcript FROM own_portal.retail_support_tickets WHERE id = {id}")
                .scalar::<String>()
                .await?;
            let (ours, theirs) = (
                without_minutes(&ours.unwrap_or_default()),
                without_minutes(&step.transcript),
            );
            if ours != theirs {
                problems.push(difference("transcript", &ours, &theirs));
            }
        }
        note(&mut found, steps, &step, problems);
        if golden::is_enough(&found) {
            break;
        }
    }
    desk::script(CLEAN).await?;
    golden::assert_none(&found);
    assert!(steps > 1000 && asked > 500, "{steps} steps, {asked} questions");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn salesforce_hears_what_the_go_service_tells_it(app: Application) -> laravel::Result<()> {
    static EXCHANGES: Mutex<Vec<Exchange>> = Mutex::new(Vec::new());
    static UNKNOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

    let _turn = TURN.lock().await;
    let _salesforce = client::fake()
        .with("*", |request: &Request| {
            if request.url().ends_with("/services/oauth2/token") {
                return client::response().json(json!({"access_token": "made up"}));
            }
            let (asked, body) = heard(request);
            // Go asks once for each kind.
            if asked.contains("FROM RecordType") {
                return client::response().json(json!({"done": true, "records": [{"Id": "012MADEUP000001"}]}));
            }
            let mut exchanges = EXCHANGES.lock().unwrap();
            let same = |exchange: &Exchange| exchange.request == asked && exchange.body == body;
            let Some(at) = exchanges.iter().position(same) else {
                UNKNOWN.lock().unwrap().push(format!("{asked} {body}"));
                return client::response().status(500);
            };
            let exchange = exchanges.remove(at);
            client::response().status(exchange.status).json(exchange.answer)
        })
        .prevent_stray_requests();
    open(&app, |service| service.with_cases(cases())).await?;
    let service = app.resolve::<RetailService>().await;

    let (mut told, mut found) = (0, Vec::new());
    for (at, round) in desk::lines::<Round>("retail_cases/cases.jsonl.gz").enumerate() {
        for sql in &round.before {
            run(sql).await?;
        }
        told += round.exchanges.len();
        *EXCHANGES.lock().unwrap() = round
            .exchanges
            .into_iter()
            .map(|exchange| Exchange {
                // How far back we look is the same for all Cases here.
                request: in_one_line(&exchange.request).replace("LAST_N_DAYS:30", "LAST_N_DAYS:90"),
                ..exchange
            })
            .filter(|exchange| !exchange.request.contains("FROM RecordType"))
            .collect();
        service.look_after_cases().await.ok();

        let unheard = std::mem::take(&mut *EXCHANGES.lock().unwrap());
        let unheard = unheard
            .iter()
            .map(|exchange| format!("not told: {} {}", exchange.request, exchange.body));
        let unknown = std::mem::take(&mut *UNKNOWN.lock().unwrap());
        let unknown = unknown.iter().map(|request| format!("only told by us: {request}"));
        let mut problems: Vec<_> = unheard.chain(unknown).collect();
        let rows = db::default_connection()?.query(include_str!("../parity/goldens/retail_cases/rows.sql"));
        let rows: Value = serde_json::from_str(&rows.scalar::<String>().await?.unwrap())?;
        problems.extend(golden::differences(&round.rows, &rows));
        found.extend(problems.into_iter().map(|problem| format!("round {at}\n{problem}")));
        if golden::is_enough(&found) {
            break;
        }
    }
    desk::script(CLEAN).await?;
    golden::assert_none(&found);
    assert!(told > 700, "{told} exchanges");
    Ok(())
}

/// The Go service lets two through that come at the same moment.
#[laravel::test(app = on_the_clone)]
async fn the_same_is_brought_to_our_staff_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app, |service| service).await?;
    let complaint = json!({"booking_id": 9_000_101, "category": "other", "complaint_source": "hotel",
        "description": "The room had no window."});
    let mut statuses = both(&app, "disputes", &complaint).await;
    assert_eq!(statuses, [201, 409]);

    run(
        "INSERT INTO own_portal.retail_support_conversations (id, user_id, agency_id)
        VALUES (9500000, 9000001, 9000001)",
    )
    .await?;
    let ticket = json!({"conversation_id": 9_500_000, "subject": "Voucher", "message": "I need the voucher again."});
    statuses = both(&app, "support/tickets", &ticket).await;
    assert_eq!(statuses, [201, 409]);
    desk::script(CLEAN).await
}

#[laravel::test(app = on_the_clone)]
async fn a_file_is_only_saved_and_never_kept_on_the_way(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app, |service| service).await?;
    let complaint = json!({"booking_id": 9_000_101, "category": "other", "complaint_source": "hotel",
        "description": "The room had no window."});
    let dispute = send(&app, "POST", "disputes", &complaint).await.json();
    let files = format!("disputes/{}/attachments", dispute["id"]);
    let pdf = json!({"filename": "a.html", "data": STANDARD.encode("%PDF-1.4 <script>")});
    let dispute = send(&app, "POST", &files, &pdf).await.json();
    let file = format!("{files}/{}", dispute["attachments"][0]["id"]);
    let file = send(&app, "GET", &file, &json!({})).await;
    assert_eq!(file.header("content-type"), Some("application/pdf"));
    assert_eq!(
        file.header("content-disposition"),
        Some(r#"attachment; filename="a.pdf""#)
    );
    assert_eq!(file.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(file.header("cache-control"), Some("private, no-store"));

    // Five of them are enough, and one has its limit before anybody reads it.
    let more = async || send(&app, "POST", &files, &pdf).await.status().as_u16();
    let together = tokio::join!(more(), more(), more(), more(), more());
    let mut statuses: [u16; 5] = together.into();
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 201, 201, 201, 409]);
    let large = json!({"filename": "a.pdf", "data": "A".repeat(9 << 20)});
    assert_eq!(send(&app, "POST", &files, &large).await.status().as_u16(), 413);
    desk::script(CLEAN).await
}

#[laravel::test(app = on_the_clone)]
async fn without_an_assistant_there_are_still_tickets(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let _nobody = client::fake().prevent_stray_requests();
    open(&app, |service| service).await?;
    let config = send(&app, "GET", "support/config", &json!({})).await.json();
    assert_eq!(config, json!({"assistant": false, "hourly_limit": 30}));
    let answer = send(&app, "POST", "support/messages", &json!({"message": "Hello?"})).await;
    assert_eq!(answer.json()["error"]["code"], "not_supported", "{}", answer.text());
    let ticket = json!({"subject": "Voucher", "message": "I need the voucher again."});
    send(&app, "POST", "support/tickets", &ticket).await.assert_created();

    // Nobody here brings it to our staff, so it waits for the service that does.
    let_tickets_be_due().await?;
    app.tick("look-after-cases").await?;
    let waiting = db::query!(
        "SELECT count(*) FROM own_portal.retail_support_tickets
         WHERE agency_id = 9000001 AND sf_sync_status = 'pending' AND sf_attempts = 0"
    );
    assert_eq!(waiting.scalar::<i64>().await?, Some(1));
    desk::script(CLEAN).await
}

/// Salesforce refuses a comment of more than 4,000 bytes, and the Go service sends it again and again.
#[laravel::test(app = on_the_clone)]
async fn a_long_comment_reaches_our_staff_in_parts(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let salesforce = client::fake()
        .with("*", |request: &Request| {
            client::response().json(if request.url().ends_with("/services/oauth2/token") {
                json!({"access_token": "made up"})
            } else if request.method() == "POST" {
                json!({"id": "1", "success": true})
            } else {
                json!({"done": true, "records": [{"Id": "012", "CaseNumber": "7", "Status": "New"}]})
            })
        })
        .prevent_stray_requests();
    open(&app, |service| service.with_cases(cases())).await?;
    let ticket = json!({"subject": "Voucher", "message": "I need the voucher again."});
    let ticket = send(&app, "POST", "support/tickets", &ticket).await.json();
    let comment = json!({"body": "ö".repeat(5000)});
    let comments = format!("support/tickets/{}/comments", ticket["id"]);
    send(&app, "POST", &comments, &comment).await.assert_successful();

    let_tickets_be_due().await?;
    app.tick("look-after-cases").await?;
    app.tick("look-after-cases").await?;
    let sent = salesforce.sent();
    let sent = sent.iter().filter(|request| request.url().ends_with("/CaseComment"));
    let bodies: Vec<_> = sent
        .map(|request| heard(request).1["CommentBody"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(bodies.len(), 3);
    assert!(bodies.iter().all(|body| body.len() <= 4000));
    assert!(bodies.concat().ends_with(&format!(" (agency):\n{}", "ö".repeat(5000))));
    desk::script(CLEAN).await
}

/// A new ticket is due by the real clock, which is ahead of the one the queries see here.
async fn let_tickets_be_due() -> laravel::Result<()> {
    let due = "UPDATE own_portal.retail_support_tickets SET sf_next_attempt_at = now() WHERE agency_id >= 9000000";
    desk::script(due).await
}

fn cases() -> Cases {
    let account = Account {
        address: SALESFORCE.into(),
        login: SALESFORCE.into(),
        client_id: "client".into(),
        username: "abeds@parity.example".into(),
        credentials: Credentials::Password {
            client_secret: "secret".into(),
            password: "password".into(),
        },
        version: String::new(),
    };
    let owners = CaseOwners {
        disputes: "00GDISPUTES".into(),
        tickets: String::new(),
    };
    Cases::new(Arc::new(Salesforce::new(account).unwrap()), owners)
}

/// What Salesforce was asked, the way the recorder writes it: a query as its text, and anything else as its path with
/// the fields.
fn heard(request: &Request) -> (String, Value) {
    let url = url::Url::parse(request.url()).unwrap();
    match url.query_pairs().find(|(name, _)| name == "q") {
        Some((_, query)) => (format!("QUERY {}", in_one_line(&query)), Value::Null),
        None => (
            format!("{} {}", request.method(), url.path()),
            serde_json::from_slice(request.body()).unwrap(),
        ),
    }
}

/// A query with single spaces, whose ids are in order.
fn in_one_line(query: &str) -> String {
    static IDS: LazyLock<Regex> = LazyLock::new(|| desk::regex(r"IN \(([^)]*)\)"));
    let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
    let sorted = |found: &Captures| {
        let mut ids: Vec<_> = found[1].split(',').map(str::trim).collect();
        ids.sort_unstable();
        format!("IN ({})", ids.join(","))
    };
    IDS.replace_all(&query, sorted).into_owned()
}

async fn send_step(app: &Application, step: &Step) -> laravel::Result<TestResponse> {
    for sql in &step.before {
        run(sql).await?;
    }
    let (method, target) = step.request.split_once(' ').unwrap();
    let request = desk::request(app, step.user, method, target).await;
    Ok(request.body(step.body.clone()).await)
}

fn answers(step: &Step, response: &TestResponse, go: &mut Masks, rust: &mut Masks) -> Vec<String> {
    let mut problems = golden::differences(&json!(step.status), &json!(response.status().as_u16()));
    let (theirs, ours) = (go.hide(&step.answer), rust.hide(&response.text()));
    if ours != theirs {
        problems.push(difference("answer", &ours, &theirs));
    }
    problems
}

fn note(found: &mut Vec<String>, at: usize, step: &Step, problems: Vec<String>) {
    let body: String = step.body.chars().take(200).collect();
    let label = format!("step {at} user {}: {} {body}", step.user, step.request);
    found.extend(problems.into_iter().map(|problem| format!("{label}\n{problem}")));
}

/// The name a browser saves a file under. Go writes any letter as it is, and we write those a header does not allow
/// the way that RFC 6266 has for them.
fn saved_as(disposition: &str) -> String {
    if let Some((_, name)) = disposition.split_once("filename*=UTF-8''") {
        let (name, _) = url::form_urlencoded::parse(name.as_bytes()).next().unwrap();
        return name.into_owned();
    }
    let (_, name) = disposition.split_once("filename=").unwrap();
    name.trim_matches('"').to_owned()
}

fn without_minutes(transcript: &str) -> String {
    let hidden = |found: &Captures| {
        if &found[1] == "2026-02" {
            found[0].to_owned()
        } else {
            "[now]".to_owned()
        }
    };
    MINUTE.replace_all(transcript, hidden).into_owned()
}

async fn both(app: &Application, target: &str, form: &Value) -> [u16; 2] {
    let (first, second) = tokio::join!(send(app, "POST", target, form), send(app, "POST", target, form));
    let mut statuses = [first, second].map(|response| response.status().as_u16());
    statuses.sort_unstable();
    statuses
}

async fn send(app: &Application, method: &str, target: &str, form: &Value) -> TestResponse {
    let request = desk::request(app, USER, method, &format!("/retail/v1/{target}")).await;
    request.body(form.to_string()).await
}
