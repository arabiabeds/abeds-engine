//! Agencies, their users, credit, ledger and logos over the API of the retail site, compared with what the Go
//! service answers and leaves in the tables: see `parity/goldens/agencies`. Needs the clone `abeds_catalogue`: see
//! `parity/goldens/catalogue`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::sync::Arc;

use abeds_auth::retail::Retail;
use abeds_foundation::json::{self, Any};
use abeds_search::{FxTable, SearchService};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::read::GzDecoder;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::http::Method;
use laravel::testing::prelude::*;
use serde::Deserialize;

const HOST: &str = "retail.parity.example";

/// What the framework sees otherwise: a slash at the end of an address makes no difference, and of a parameter that
/// is sent twice the last one counts.
const SEEN_OTHERWISE: [&str; 2] = ["/", "?limit=2&limit=3"];

/// The first line: when the rest was recorded, the exchange rates, and the SQL that writes the agencies.
#[derive(Deserialize)]
struct Start {
    now: Timestamp,
    rates: BTreeMap<String, f64>,
    setup: Vec<String>,
}

#[derive(Deserialize)]
struct Step {
    /// Whose session the request has, 0 for none.
    user: i64,
    /// `GET <path>`, or `SQL <statement>` for what somebody else changed.
    request: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    content_type: String,
    status: u16,
    answer: String,
    headers: Option<BTreeMap<String, String>>,
    /// The rows that are not what they were before the request. An empty text stands for a row that is gone.
    #[serde(default)]
    rows: BTreeMap<String, String>,
    /// How often the supplier rules were read again.
    #[serde(default)]
    reloads: u32,
}

/// The clone keeps what is written, so nothing here may prepare or empty a database.
fn on_the_clone() -> Application {
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "false"),
            ("CACHE_STORE", "memory"),
            ("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/abeds_catalogue"),
            ("CHECKOUT_PROCESSING_CHANNEL_ID", ""),
            ("CHECKOUT_PUBLIC_KEY", ""),
            ("CHECKOUT_SECRET_KEY", ""),
            ("CHECKOUT_WEBHOOK_SECRET", ""),
            ("MAILGUN_API_KEY", ""),
            ("PAYMENT_GATEWAY", ""),
            ("STRIPE_PUBLISHABLE_KEY", ""),
            ("STRIPE_SECRET_KEY", ""),
            ("OTEL_SDK_DISABLED", "true"),
            ("QUEUE_CONNECTION", "sync"),
            ("RETAIL_HOST", HOST),
            ("SESSION_DRIVER", "memory"),
            ("SESSION_LOG_DIR", "off"),
            ("SESSION_SECRET", "synthetic-session-secret"),
            ("SUPPLIER_CREDENTIALS_KEY", app::testing::CREDENTIALS_KEY),
        ])
        .create()
}

#[laravel::test(app = on_the_clone)]
async fn agencies_are_answered_and_written_as_the_go_service_does(app: Application) -> laravel::Result<()> {
    let golden = File::open("parity/goldens/agencies/agencies.jsonl.gz").unwrap();
    let mut lines = BufReader::new(GzDecoder::new(golden)).lines().map(Result::unwrap);
    let start: Start = serde_json::from_str(&lines.next().unwrap()).unwrap();
    let recorded = start.now;

    clean().await?;
    for sql in &start.setup {
        run(sql).await?;
    }
    let search = app.resolve::<SearchService>().await;
    let rates = FxTable::new(start.rates.iter().map(|(code, rate)| (&**code, *rate)));
    search.change(|setup| setup.fx = Arc::new(rates));
    let retail = app.resolve::<Retail>().await;

    let (mut before, mut different, mut count) = (rows().await?, Vec::new(), 0);
    for (at, line) in lines.enumerate() {
        let step: Step = serde_json::from_str(&line).unwrap();
        if let Some(sql) = step.request.strip_prefix("SQL ") {
            run(sql).await?;
            before = rows().await?;
            continue;
        }
        count += 1;

        let (method, target) = step.request.split_once(' ').unwrap();
        let content_type = Some(&*step.content_type).filter(|name| !name.is_empty());
        let mut request = app
            .request(
                Method::from_bytes(method.as_bytes()).unwrap(),
                format!("http://{HOST}{target}"),
            )
            .header("content-type", content_type.unwrap_or("application/json"))
            // An address of its own for each, or the wrong passwords would add up.
            .header("x-forwarded-for", format!("10.1.{}.{}", at / 250, at % 250))
            .body(step.body.clone());
        if step.user != 0 {
            let expires = Timestamp::now() + SignedDuration::from_hours(1);
            let session = retail.seal(step.user, expires);
            request = request.header("cookie", format!("abeds_retail_session={session}"));
        }
        let rules = search.setup().access.clone();
        let response = request.await;

        let is_reloaded = match (&rules, &search.setup().access) {
            (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
            (old, new) => old.is_some() != new.is_some(),
        };
        let after = rows().await?;
        let mut changed: BTreeMap<String, String> = after.clone();
        changed.retain(|row, content| before.get(row) != Some(content));
        let gone = before.keys().filter(|row| !after.contains_key(*row));
        changed.extend(gone.map(|row| (row.clone(), String::new())));
        before = after;

        // The other one is a page before the first: Go hands it to the database, which refuses it.
        if step.status == 500 || SEEN_OTHERWISE.iter().any(|end| target.ends_with(end)) {
            assert_eq!(response.status(), 200, "{}", step.request);
            continue;
        }
        let headers = step.headers.clone().unwrap_or_default();
        let is_picture = headers
            .get("Content-Type")
            .is_some_and(|name| name.starts_with("image/"));
        let answer = if is_picture {
            STANDARD.encode(response.bytes())
        } else {
            response.text()
        };
        let mut problems = Vec::new();
        let mut compare = |what: &str, ours: String, theirs: String| {
            if ours != theirs {
                problems.push(format!("  {what}\n    ours   {ours}\n    theirs {theirs}"));
            }
        };
        compare(
            "status",
            response.status().as_u16().to_string(),
            step.status.to_string(),
        );
        if is_picture {
            assert_eq!(pixels(&answer), pixels(&step.answer), "{}", step.request);
        } else {
            compare(
                "answer",
                comparable(&answer, recorded),
                comparable(&step.answer, recorded),
            );
        }
        for (name, value) in &headers {
            let ours = response.header(name).unwrap_or_default();
            compare(name, cookie(ours), cookie(value));
        }
        if !headers.contains_key("Set-Cookie") {
            compare(
                "Set-Cookie",
                response.header("set-cookie").unwrap_or_default().to_owned(),
                String::new(),
            );
        }
        compare("rows", changes(&changed, recorded), changes(&step.rows, recorded));
        compare(
            "rules read again",
            is_reloaded.to_string(),
            (step.reloads > 0).to_string(),
        );
        if !problems.is_empty() {
            let Step {
                user, request, body, ..
            } = &step;
            different.push(format!("{at} user {user}: {request} {body}\n{}", problems.join("\n")));
        }
    }
    clean().await?;
    assert!(count > 1000, "only {count} requests were compared");
    let shown = different.iter().take(40).cloned().collect::<Vec<_>>().join("\n");
    assert!(different.is_empty(), "{} of {count} differ:\n{shown}", different.len());
    Ok(())
}

async fn clean() -> laravel::Result<()> {
    let sql = concat!(
        include_str!("../parity/goldens/retail_bookings/clean.sql"),
        include_str!("../parity/goldens/agencies/clean.sql")
    );
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

async fn run(sql: &str) -> laravel::Result<()> {
    let sql = db::AssertSqlSafe(sql.to_owned());
    db::default_connection()?.query(sql).statement().await?;
    Ok(())
}

async fn rows() -> laravel::Result<BTreeMap<String, String>> {
    let rows: Vec<(String, String)> = db::default_connection()?
        .query(include_str!("../parity/goldens/agencies/rows.sql"))
        .select_as()
        .await?;
    Ok(rows.into_iter().collect())
}

/// A new password has another hash each time. That it is new is all there is to compare.
fn changes(rows: &BTreeMap<String, String>, recorded: Timestamp) -> String {
    let rows = rows.iter().map(|(row, content)| {
        let content = if row.starts_with("password ") {
            "new".to_owned()
        } else {
            comparable(content, recorded)
        };
        format!("{row}: {content}")
    });
    rows.collect::<Vec<_>>().join("\n      ")
}

/// A document without what differs between two runs, or between two JSON libraries.
fn comparable(text: &str, recorded: Timestamp) -> String {
    let Ok(mut document) = serde_json::from_str::<Any>(text) else {
        return text.to_owned();
    };
    hide(&mut document, recorded);
    String::from_utf8(json::to_vec(&document).unwrap()).unwrap()
}

fn hide(value: &mut Any, recorded: Timestamp) {
    // What is wrong with a document each library says in its own words.
    const MALFORMED: [&str; 2] = ["malformed JSON body: ", "Invalid JSON body: "];
    let is_now = |at: Timestamp| {
        let close = |moment| at.duration_since(moment).abs() < SignedDuration::from_hours(13);
        close(recorded) || close(Timestamp::now())
    };
    match value {
        Any::String(text) if MALFORMED.iter().any(|start| text.starts_with(start)) => "malformed".clone_into(text),
        Any::String(text) if text.parse().is_ok_and(is_now) => "<now>".clone_into(text),
        Any::Array(values) => values.iter_mut().for_each(|value| hide(value, recorded)),
        Any::Object(values) => values.values_mut().for_each(|value| hide(value, recorded)),
        _ => {}
    }
}

/// A new session without its end and its signature.
fn cookie(text: &str) -> String {
    let parts = text.split("; ").map(|part| match part.split_once('=') {
        Some(("abeds_retail_session", session)) => session.split('.').next().unwrap(),
        Some(("Expires", moment)) if !moment.contains("1970") => "Expires",
        _ => part,
    });
    parts.collect::<Vec<_>>().join("; ")
}

fn pixels(picture: &str) -> image::RgbaImage {
    let picture = STANDARD.decode(picture).unwrap();
    image::load_from_memory(&picture).unwrap().to_rgba8()
}
