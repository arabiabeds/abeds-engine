//! What the tests of the retail site on the clone share: the application with the made-up suppliers of
//! `parity/goldens/search` behind it, the requests of signed-in agents, and how a text is compared with a recorded one.

// Every test uses its own part of it.
#![allow(dead_code)]

pub mod card_provider;
pub mod offers;
pub mod operator;
pub mod papers;
pub mod recorded;

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use abeds_auth::Secret;
use abeds_auth::client::{Client, Clients, Mode, Modules};
use abeds_auth::retail::{Retail, RetailPrincipal};
use abeds_booking::BookingService;
use abeds_foundation::json::{self, Any};
use abeds_foundation::seal::Sealer;
use abeds_partner_api::booking::PARTNER_VIEW;
use abeds_retail::RetailService;
use abeds_search::SearchService;
use flate2::read::GzDecoder;
use jiff::{SignedDuration, Timestamp};
use laravel::db::{self, SqlSafeStr as _};
use laravel::foundation::ApplicationBuilder;
use laravel::http::{HeaderMap, Method};
use laravel::testing::TestRequest;
use laravel::testing::prelude::*;
use regex::Regex;
use serde::de::DeserializeOwned;

use crate::made_up;

const HOST: &str = "retail.parity.example";

pub fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

/// The application on the clone, whose clock begins at `moment`.
pub fn app_at(moment: &str) -> Application {
    builder_at(moment).create()
}

pub fn builder_at(moment: &str) -> ApplicationBuilder {
    static LOGS: LazyLock<tempfile::TempDir> = LazyLock::new(|| tempfile::tempdir().unwrap());

    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("AI_API_URL", ""),
            ("APP_DEBUG", "false"),
            ("CACHE_STORE", "memory"),
            ("CHECKOUT_PROCESSING_CHANNEL_ID", ""),
            ("CHECKOUT_PUBLIC_KEY", ""),
            ("CHECKOUT_SECRET_KEY", ""),
            ("CHECKOUT_WEBHOOK_SECRET", ""),
            ("DATABASE_URL", &made_up::database_at(moment)),
            ("GRPC_ENABLED", "false"),
            ("MAILGUN_API_KEY", ""),
            ("OTEL_SDK_DISABLED", "true"),
            ("PAYMENT_GATEWAY", ""),
            ("QUEUE_CONNECTION", "sync"),
            ("RETAIL_CASES", "off"),
            ("RETAIL_HOST", HOST),
            ("SESSION_DRIVER", "memory"),
            ("SESSION_LOG_DIR", LOGS.path().to_str().unwrap()),
            ("SESSION_SECRET", "synthetic-session-secret"),
            ("STRIPE_PUBLISHABLE_KEY", ""),
            ("STRIPE_SECRET_KEY", ""),
            ("SUPPLIER_CREDENTIALS_KEY", app::testing::CREDENTIALS_KEY),
        ])
        .with_config(|config, _| {
            // The application sets a path of its own, and without this schema the database has the real clock.
            let connections = config.database.connections.values_mut();
            connections.for_each(|connection| {
                let path = "SET search_path = parity, pg_catalog, own_portal, public";
                connection.init_sql.push(path.into_sql_str());
            });
        })
}

/// Takes out the made-up agencies with everything they did. The last e-mails can still be on their way.
pub async fn clean() -> laravel::Result<()> {
    tokio::time::sleep(Duration::from_millis(200)).await;
    script(include_str!("../../parity/goldens/retail_bookings/clean.sql")).await
}

/// Puts the made-up suppliers behind the retail site and the partner API, and returns their search. Which suppliers an
/// agency has is read here, so the agencies come first.
pub async fn open(app: &Application) -> laravel::Result<Arc<SearchService>> {
    let search = made_up::service().await?;
    open_with(app, &search)?;
    Ok(search)
}

/// The same with a search that was set up in another way.
pub fn open_with(app: &Application, search: &Arc<SearchService>) -> laravel::Result<()> {
    *made_up::quote::NOW.lock().unwrap() = Some(made_up::clock());
    app.swap(bookings(search)?);
    app.swap(retail(search)?);
    Ok(())
}

pub fn bookings(search: &Arc<SearchService>) -> laravel::Result<BookingService> {
    let sealer = Sealer::new(app::testing::CREDENTIALS_KEY)?;
    let mut bookings = BookingService::new(search.clone(), sealer, PARTNER_VIEW);
    bookings.clock = made_up::clock;
    Ok(bookings)
}

/// The retail site over this search. It takes no cards.
pub fn retail(search: &Arc<SearchService>) -> laravel::Result<RetailService> {
    let service = RetailService::new(search.clone(), Arc::new(bookings(search)?), made_up::clock);
    Ok(service.with_clients(Arc::new(clients())))
}

/// The keys of the recorders. Only the last one is for trying things out.
fn clients() -> Clients {
    let keys = [
        ("key-free", Mode::Live),
        ("key-some", Mode::Live),
        ("key-test", Mode::Test),
    ];
    Clients::new(keys.map(|(key, mode)| Client {
        key: key.to_owned(),
        secret: Secret::new(format!("secret of {key}")),
        mode,
        name: String::new(),
        modules: Modules::default(),
        organization_id: 1,
    }))
}

/// A request of a user who is signed in.
pub async fn request(app: &Application, user_id: i64, method: &str, target: &str) -> TestRequest {
    let retail = app.resolve::<Retail>().await;
    let session = retail.seal(user_id, Timestamp::now() + SignedDuration::from_hours(1));
    anonymous(app, method, target).header("cookie", format!("abeds_retail_session={session}"))
}

/// The user as a handler sees them.
pub async fn principal(app: &Application, user_id: i64) -> RetailPrincipal {
    let (retail, now) = (app.resolve::<Retail>().await, Timestamp::now());
    let session = retail.seal(user_id, now + SignedDuration::from_hours(1));
    let mut headers = HeaderMap::new();
    headers.insert("cookie", format!("abeds_retail_session={session}").parse().unwrap());
    retail.principal(&headers, now).await.unwrap()
}

pub fn anonymous(app: &Application, method: &str, target: &str) -> TestRequest {
    let method = Method::from_bytes(method.as_bytes()).unwrap();
    app.request(method, format!("http://{HOST}{target}"))
        .header("content-type", "application/json")
}

/// The lines of a file of `parity/goldens`.
pub fn lines<T: DeserializeOwned>(name: &str) -> impl Iterator<Item = T> {
    let golden = File::open(format!("parity/goldens/{name}")).unwrap();
    let lines = BufReader::new(GzDecoder::new(golden)).lines();
    lines.map(|line| serde_json::from_str(&line.unwrap()).unwrap())
}

/// Runs the statements of a script one after the other.
pub async fn script(sql: &str) -> laravel::Result<()> {
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        run(sql).await?;
    }
    Ok(())
}

pub async fn run(sql: &str) -> laravel::Result<()> {
    let sql = db::AssertSqlSafe(sql.to_owned());
    db::default_connection()?.query(sql).statement().await?;
    Ok(())
}

/// The fields of a map can come in any order, and so can places with the same name and the same number of hotels.
/// What a JSON parser says about a form it cannot read is not ours.
pub fn comparable(text: &str) -> String {
    let own_words = text.split_once("malformed JSON body: ").map_or(text, |(own, _)| own);
    let Ok(mut document) = serde_json::from_str::<Any>(own_words) else {
        return own_words.to_owned();
    };
    let written = |document: &Any| String::from_utf8(json::to_vec(document).unwrap()).unwrap();
    if let Any::Object(fields) = &mut document
        && let Some(Any::Array(places)) = fields.get_mut("destinations")
    {
        places.sort_by_key(written);
    }
    written(&document)
}

/// Both texts around the place where they part.
pub fn difference(what: &str, ours: &str, theirs: &str) -> String {
    let same = ours.bytes().zip(theirs.bytes()).take_while(|(a, b)| a == b).count();
    let part = |text: &str| {
        let (from, to) = (same.saturating_sub(120).min(text.len()), (same + 180).min(text.len()));
        String::from_utf8_lossy(&text.as_bytes()[from..to]).into_owned()
    };
    format!("  {what}\n    ours   {}\n    theirs {}", part(ours), part(theirs))
}
