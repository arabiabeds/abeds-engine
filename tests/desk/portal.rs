//! What the tests of the portal and the Internal Control API share: who works there, and how recorded requests are sent
//! again and compared.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use abeds_auth::Secret;
use abeds_auth::client::{Client, Clients, Mode, Modules};
use abeds_auth::portal::Session;
use abeds_auth::session::SessionKey;
use abeds_retail::RetailService;
use abeds_search::SearchService;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::http::Method;
use laravel::testing::prelude::*;
use laravel::testing::{TestRequest, TestResponse};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::desk::recorded::Masks;
use crate::desk::regex;
use crate::post::{self, Journal, Letter};
use crate::{desk, golden};

pub const SITE: &str = "http://portal.parity.example";
const SALESFORCE: &str = "https://salesforce.parity.example/";
/// What stands for everything that is said about a body that cannot be read.
pub const UNREADABLE: &str = "unreadable";
/// Those that a client can be given.
const KEYS: [&str; 6] = [
    "parity-one-limit",
    "parity-own-limit",
    "parity-others",
    "parity-free-1",
    "parity-free-2",
    "parity-free-3",
];

/// The application on the clone, whose clock begins at `moment`. One test binary has one clock.
pub fn app_at(moment: &str) -> Application {
    post::keep_letters(builder_at(moment))
}

pub fn builder_at(moment: &str) -> ApplicationBuilder {
    desk::builder_at(moment).with_envs([
        // Without any partner their API says that it is switched off.
        ("API_CLIENTS", "parity-one-limit:secret of parity-one-limit:live:Parity"),
    ])
}

pub async fn clean() -> laravel::Result<()> {
    desk::clean().await?;
    desk::script(include_str!("../../parity/goldens/operator/clean.sql")).await
}

/// The session of a user of the portal, or of a platform owner who has chosen this organization.
pub fn cookie(username: &str, organization_id: Option<i64>) -> String {
    let session = Session {
        username: username.to_owned(),
        expires_at: Timestamp::now() + SignedDuration::from_hours(1),
        selected_organization_id: organization_id,
    };
    format!(
        "abeds_session={}",
        session.seal(&SessionKey::new("synthetic-session-secret"))
    )
}

/// The request of somebody who is signed in at the portal.
pub fn request(app: &Application, cookie: &str, request: &str, body: &Value) -> TestRequest {
    let (method, target) = request.split_once(' ').unwrap();
    let method = Method::from_bytes(method.as_bytes()).unwrap();
    let request = app.request(method, format!("{SITE}{target}")).header("cookie", cookie);
    if body.is_null() { request } else { request.json(body) }
}

/// The answer to [`request`].
pub async fn ask(app: &Application, cookie: &str, asked: &str, body: &Value) -> (u16, Value) {
    let response = request(app, cookie, asked, body).await;
    (response.status().as_u16(), response.json())
}

/// Puts the made-up organizations with their agencies and clients into the clone.
pub async fn set_up(app: &Application) -> laravel::Result<Arc<SearchService>> {
    let search = desk::open(app).await?;
    app.swap(retail(&search)?);

    clean().await?;
    desk::script(include_str!("../../parity/goldens/retail_cancel/agencies.sql")).await?;
    desk::script(include_str!("../../parity/goldens/retail_cases/setup.sql")).await?;
    desk::script(include_str!("../../parity/goldens/operator/setup.sql")).await?;
    Ok(search)
}

/// The retail site for clients with made-up keys.
pub fn retail(search: &Arc<SearchService>) -> laravel::Result<RetailService> {
    let keys = KEYS.map(|key| Client {
        key: key.to_owned(),
        secret: Secret::new(format!("secret of {key}")),
        mode: Mode::Live,
        name: String::new(),
        modules: Modules::default(),
        organization_id: 9_000_004,
    });
    let retail = desk::retail(search)?.with_clients(Arc::new(Clients::new(keys)));
    Ok(retail.with_case_site(SALESFORCE))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Step {
    before: Vec<String>,
    headers: BTreeMap<String, String>,
    request: String,
    /// In base64, like the file.
    body: String,
    status: u16,
    answer: String,
    file: String,
    answered: BTreeMap<String, String>,
    rows: BTreeMap<String, String>,
    letters: Vec<Letter>,
    /// The e-mails to suppliers.
    wishes: Vec<Value>,
}

impl Step {
    /// Go writes a profile or an account before it builds the connection, and takes the row back when that fails. The next
    /// one gets another id than here, where nothing was written.
    fn wasted_id(&self) -> Option<&'static str> {
        let answer: Value = serde_json::from_str(&self.answer).unwrap_or_default();
        let field = answer["error"]["field"].as_str().unwrap_or_default();
        let is_profile = self.request.starts_with("PUT") && self.request.contains("/profiles/");
        let is_account = self.request.starts_with("POST") && self.request.ends_with("/accounts");
        match field {
            "secret" | "rate_plan_count" | "contact_email" if is_profile => Some("supplier_adapter_profiles_id_seq"),
            _ if is_profile && self.status == 500 => Some("supplier_adapter_profiles_id_seq"),
            "secret" if is_account => Some("supplier_accounts_id_seq"),
            _ => None,
        }
    }
}

/// Go says for every account whether its connection could be built, where nothing is built here. It shows a rate of a new
/// line with more digits than it keeps.
fn as_kept(answer: &mut Value) {
    match answer {
        Value::Object(fields) => {
            for (name, value) in fields {
                match value.as_f64() {
                    _ if name == "runtime" => *value = Value::Null,
                    Some(rate) if name.starts_with("cost_to_") => *value = json!((rate * 1e8).round() / 1e8),
                    _ => as_kept(value),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(as_kept),
        _ => (),
    }
}

/// Sends what is recorded, and answers with the number of requests and e-mails.
///
/// `watched` reads the rows that the requests can change.
pub async fn compare(app: &Application, recording: &str, watched: &'static str) -> laravel::Result<(usize, usize)> {
    let (mut go, mut rust, mut journal) = (Masks::default(), Masks::default(), Journal::default());
    let (mut steps, mut letters, mut found) = (0, 0, Vec::new());
    let mut before = rows(watched).await?;
    for step in desk::lines::<Step>(recording) {
        steps += 1;
        letters += step.letters.len();
        for sql in &step.before {
            desk::run(sql).await?;
        }
        if !step.before.is_empty() {
            before = rows(watched).await?;
        }
        let response = send(app, &step).await;
        // Go lists no payments for a client of another organization, where we say that there is none.
        if step.request.ends_with("/payments")
            && step.answer == "{\"payments\":null,\"total\":0}\n"
            && response.status() == 404
        {
            continue;
        }
        if let Some(sequence) = step.wasted_id() {
            desk::run(&format!("SELECT nextval('own_portal.{sequence}')")).await?;
        }
        // It fails on a line that does not stand any more, where we say so.
        if step.status == 500 && step.request.ends_with("/rebook") && response.status() == 409 {
            continue;
        }
        // Go fails on a supplier without a code as soon as it has a profile or somebody asks for its accounts.
        if step.status == 500 && step.request.contains("/suppliers/") && response.status() != 500 {
            continue;
        }
        let (theirs, ours) = (answer_of(&step, &mut go), ours(&response, &step, &mut rust));
        let mut problems = golden::differences(&theirs, &ours);
        // The framework reads a body before the handler reads the address, and Go does it the other way round.
        if theirs["status"] == 400 && ours["status"] == 400 && ours["answer"]["error"]["message"] == UNREADABLE {
            problems.clear();
        }
        // We name the line of an uploaded list that cannot be merged.
        if step.request.ends_with("/commit") && theirs["status"] == 409 && ours["status"] == 409 {
            problems.clear();
        }
        // Go looks for a line with an id that no line can have.
        let message = ours["answer"]["error"]["message"].as_str().unwrap_or_default();
        if theirs["status"] == 404 && ours["status"] == 400 && message.ends_with("must be a positive integer") {
            problems.clear();
        }
        problems.extend(golden::differences(&json!(step.wishes), &json!(post::wishes())));
        problems.extend(journal.differences(&step.letters, &mut go, &mut rust).await?);

        let after = rows(watched).await?;
        let mut changed = after.clone();
        changed.retain(|row, content| before.get(row) != Some(content));
        // We claim the booking of the agency before we know that it has everything back already, and Go after that.
        if step.request.ends_with("/retail-settlement") {
            changed.retain(|row, content| before.get(row).is_none_or(|old| untimed(old) != untimed(content)));
        }
        let gone = before.keys().filter(|row| !after.contains_key(*row));
        changed.extend(gone.map(|row| (row.clone(), String::new())));
        before = after;
        problems.extend(golden::differences(
            &go.value(&json!(step.rows)),
            &rust.value(&json!(changed)),
        ));

        let body = String::from_utf8_lossy(&STANDARD.decode(&step.body).unwrap()).into_owned();
        let body: String = body
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(700)
            .collect();
        let place = format!("{steps}. {} {body}", step.request);
        found.extend(problems.iter().map(|problem| format!("{place}\n    {problem}")));
        if golden::is_enough(&found) {
            break;
        }
    }
    clean().await?;
    golden::assert_none(&found);
    Ok((steps, letters))
}

async fn send(app: &Application, step: &Step) -> TestResponse {
    let (method, target) = step.request.split_once(' ').unwrap();
    let method = Method::from_bytes(method.as_bytes()).unwrap();
    let mut request = app.request(method, format!("{SITE}{target}"));
    for (name, value) in &step.headers {
        request = request.header(&name.to_ascii_lowercase(), value.clone());
    }
    request.body(STANDARD.decode(&step.body).unwrap()).await
}

fn answer_of(step: &Step, masks: &mut Masks) -> Value {
    let headers = step.answered.iter();
    let headers = headers.map(|(name, value)| (name.to_ascii_lowercase(), header(name, value)));
    // Go writes the moments of a client in a form of its own: "2026-05-04T10:00:00+00".
    let mut answer = json_or_text(&step.answer.replace("+00\"", "Z\""));
    as_kept(&mut answer);
    masks.value(&json!({
        "status": step.status,
        "answer": answer,
        "file": file(&step.file),
        "headers": headers.collect::<BTreeMap<_, _>>(),
    }))
}

fn ours(response: &TestResponse, step: &Step, masks: &mut Masks) -> Value {
    let names = [
        "Content-Type",
        "Content-Disposition",
        "Location",
        "Retry-After",
        "Set-Cookie",
    ];
    let headers = names.iter().filter_map(|name| {
        let value = response.header(&name.to_ascii_lowercase())?;
        // The framework gives it to whoever asks for an address that nobody serves.
        if value.starts_with("XSRF-TOKEN=") {
            return None;
        }
        Some((name.to_ascii_lowercase(), header(name, value)))
    });
    let (answer, file) = if step.file.is_empty() {
        (json_or_text(&response.text()), String::new())
    } else {
        (Value::Null, STANDARD.encode(response.bytes()))
    };
    masks.value(&json!({
        "status": response.status().as_u16(),
        "answer": answer,
        "file": self::file(&file),
        "headers": headers.collect::<BTreeMap<_, _>>(),
    }))
}

/// A session as a text is compared by its lines, and every other file as a whole.
fn file(base64: &str) -> Value {
    let bytes = STANDARD.decode(base64).unwrap();
    if !bytes.starts_with(b"ArabiaBeds session log") {
        return base64.into();
    }
    let lines = bytes.split(|byte| *byte == b'\n');
    lines.map(|line| String::from_utf8_lossy(line)).collect()
}

/// What is said about a body that cannot be read is compared without its details: the framework reads a JSON body before
/// the handler does. About the timeouts of the search we say all the rules at once.
pub fn json_or_text(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    let mut answer: Value = serde_json::from_str(text).unwrap_or_else(|_| text.into());
    let Some(error) = answer.get_mut("error") else {
        about_mapping(&mut answer);
        return answer;
    };
    let message = error["message"].as_str().unwrap();
    let unreadable = [
        "request body is ",
        "invalid request body: ",
        "Invalid JSON body: ",
        "login body must be JSON",
        "send the invoice as multipart/form-data",
    ];
    if unreadable.iter().any(|start| message.starts_with(start)) {
        error["message"] = UNREADABLE.into();
        error.as_object_mut().unwrap().remove("field");
    } else if message.starts_with("geometry must be") && message.contains(": decode ") {
        // Each decoder has words of its own.
        error["message"] = "unreadable geometry".into();
    } else if message.contains("stage timeout") || message.contains("search_stage_timeouts_ms needs") {
        error["message"] = "bad timeouts".into();
    } else {
        let message = message.replace("any row in own_portal.suppliers", "any supplier");
        error["message"] = match message.strip_prefix("no such booking: ") {
            Some(itinerary_id) => format!("itinerary {itinerary_id} was not found").into(),
            None => message.into(),
        };
    }
    answer
}

/// What the workbench of the mapping says about its jobs depends on the moment, and some of it we say in another way.
fn about_mapping(answer: &mut Value) {
    static STAMP: LazyLock<Regex> = LazyLock::new(|| regex(r"\b\d{8}-\d{4}\b"));
    match answer {
        Value::Object(fields) => {
            // Go counts the pairs that stay in the queue again with every page that merges something.
            let has_merged = fields.get("accepted").is_some_and(|accepted| accepted != 0);
            let is_running = fields.get("status").is_some_and(|status| status == "running");
            for (name, value) in fields {
                match name.as_str() {
                    "skipped" if has_merged => *value = Value::Null,
                    // The recording took longer than the test. The jobs are some minutes past the full hour.
                    "duration_s" if is_running => in_hours(value),
                    "heartbeat_age_s" => in_hours(value),
                    _ => about_mapping(value),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(about_mapping),
        // Go names the wrong side as the one that stays.
        Value::String(text) if text.starts_with("ready to merge ") => *text = text.replace(" into ", " with "),
        Value::String(text) if text.starts_with("supplier entity not found") => *text = text.trim_end().to_owned(),
        Value::String(text) if text.starts_with("docker run ") => {
            // The command that starts a run is called otherwise here.
            let text_of_go = text.replace(" match:all --supplier ", " -mode match-all -match-supplier ");
            *text = STAMP.replace_all(&text_of_go, "<stamp>").into_owned()
        }
        _ => (),
    }
}

fn in_hours(seconds: &mut Value) {
    *seconds = json!(seconds.as_f64().map(|seconds| (seconds / 3600.0).round()));
}

/// A session is compared by whose it is and what it is good for. It is signed anew each time.
fn header(name: &str, value: &str) -> Value {
    if name != "Set-Cookie" {
        return value.to_ascii_lowercase().replace("; charset=utf-8", "").into();
    }
    let mut parts = value.split(';').map(str::trim);
    let (cookie, session) = parts.next().unwrap().split_once('=').unwrap();
    let session = Session::open(&SessionKey::new("synthetic-session-secret"), session);
    let session = session.map(|session| json!([session.username, session.selected_organization_id]));
    let mut rules: Vec<String> = parts
        .map(|rule| match rule.split_once('=') {
            Some((name @ ("Expires" | "Max-Age"), _)) if session.is_some() => name.to_owned(),
            _ => rule.to_owned(),
        })
        .collect();
    rules.sort_unstable();
    json!([cookie, session, rules])
}

/// A row without the moment of its last change.
fn untimed(row: &str) -> Value {
    let mut row: Value = serde_json::from_str(row).unwrap();
    row.as_object_mut().unwrap().remove("updated_at");
    row
}

/// Which rows there are, and what stands in each.
pub async fn rows(watched: &'static str) -> laravel::Result<BTreeMap<String, String>> {
    let rows = db::default_connection()?.query(watched);
    Ok(rows.select_as::<(String, String)>().await?.into_iter().collect())
}
