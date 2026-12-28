//! The photos of hotels at our own address, against what the Go service answers and counts (see `parity/goldens/photos`).
//! The suppliers are a listener of the test: every name leads to this machine. Needs the test database: see
//! `parity/test-db`.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};

use abeds_auth::password;
use abeds_auth::portal::Session;
use abeds_auth::session::SessionKey;
use abeds_db::image_cdn;
use abeds_db::portal_users::{self, NewAccount};
use abeds_foundation::image_links::ImageLinks;
use abeds_photos::{PLACEHOLDER, Photos};
use abeds_webhooks::Network;
use app::services::photos::OwnPhotos;
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use jiff::{SignedDuration, Timestamp};
use laravel::http::Method;
use laravel::http::client::reqwest::Url;
use laravel::http::client::reqwest::dns::{Addrs, Name, Resolve, Resolving};
use laravel::task;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

const KEY: &str = "a made-up signing key";
const BASE: &str = "https://engine.example";
const SESSION_SECRET: &str = "synthetic-session-secret";
const ON_THE_LIST: [u8; 4] = [203, 0, 113, 7];

/// Every name is this machine, and this port of it.
struct Here(u16);

impl Resolve for Here {
    fn resolve(&self, _: Name) -> Resolving {
        let here = vec![SocketAddr::from((Ipv4Addr::LOCALHOST, self.0))];
        Box::pin(async { Ok(Box::new(here.into_iter()) as Addrs) })
    }
}

/// What a supplier has under an address: a file by its first bytes and its size, or a status without one.
#[derive(Clone, Deserialize)]
struct Source {
    status: u16,
    #[serde(default)]
    begins: String,
    #[serde(default)]
    size: usize,
}

impl Source {
    fn photo(size: usize) -> Self {
        Self {
            status: 200,
            begins: "ffd8ffe0".into(),
            size,
        }
    }

    fn body(&self) -> Vec<u8> {
        let mut body = hex::decode(&self.begins).unwrap();
        body.resize(self.size, 7);
        body
    }
}

/// The suppliers.
#[derive(Clone)]
struct Suppliers {
    port: u16,
    sources: Arc<BTreeMap<String, Source>>,
    asked: Arc<Mutex<BTreeMap<String, usize>>>,
    /// They answer as long as there are any of these.
    answers: Arc<Semaphore>,
}

impl Suppliers {
    fn asked(&self) -> BTreeMap<String, usize> {
        self.asked.lock().unwrap().clone()
    }
}

async fn supply(State(suppliers): State<Suppliers>, request: Request) -> Response {
    let host = request.headers()[header::HOST].to_str().unwrap();
    let address = format!("http://{host}{}", request.uri());
    *suppliers.asked.lock().unwrap().entry(address.clone()).or_default() += 1;
    suppliers.answers.acquire().await.unwrap().forget();
    if let Some(to) = request.uri().path().strip_prefix("/moved-to/") {
        return (StatusCode::FOUND, [(header::LOCATION, format!("http://{to}"))]).into_response();
    }
    let source = &suppliers.sources[&address];
    (StatusCode::from_u16(source.status).unwrap(), source.body()).into_response()
}

/// The addresses the way our client asks for them. Go sends a letter like ü as it is, against the standard.
fn as_asked<T>(by_address: BTreeMap<String, T>) -> BTreeMap<String, T> {
    let as_asked = |address: String| Url::parse(&address).unwrap().into();
    by_address
        .into_iter()
        .map(|(address, what)| (as_asked(address), what))
        .collect()
}

/// Puts the suppliers in the place of the world.
async fn with_suppliers(app: &Application, sources: BTreeMap<String, Source>) -> laravel::Result<(Suppliers, TempDir)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let suppliers = Suppliers {
        port,
        sources: Arc::new(as_asked(sources)),
        asked: Arc::default(),
        answers: Arc::new(Semaphore::new(Semaphore::MAX_PERMITS)),
    };
    let router = Router::new().fallback(supply).with_state(suppliers.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });

    // Under 0.0.0.0 this machine stands for our own network: an address that leads to it as well.
    let is_outside = |address: IpAddr| !address.is_unspecified();
    let folder = tempfile::tempdir()?;
    let network = Network::new(Arc::new(Here(port)), is_outside);
    let photos = Photos::new(links(), folder.path().to_owned(), 1 << 30, network)?;
    app.swap(OwnPhotos(Some(Arc::new(photos))));
    Ok((suppliers, folder))
}

fn links() -> ImageLinks {
    ImageLinks::new(KEY.as_bytes(), BASE)
}

async fn allow(app: &Application, range: &str) -> laravel::Result<i64> {
    let id = image_cdn::allow(range, "a partner", "", "test").await?.id;
    app.tick("reload-photo-visitors").await?;
    Ok(id)
}

async fn load(app: &Application, source: &str) -> TestResponse {
    app.get(links().link(source)).with_ip(ON_THE_LIST).await
}

fn is_placeholder(answer: &TestResponse) -> bool {
    answer.header("x-abeds-image-fallback") == Some("1") && answer.bytes() == PLACEHOLDER
}

#[derive(Deserialize)]
struct Recorded {
    key: String,
    base: String,
    ranges: Vec<String>,
    sources: BTreeMap<String, Source>,
    exchanges: Vec<Exchange>,
    asked: BTreeMap<String, usize>,
    visits: Vec<Visits>,
}

#[derive(Deserialize)]
struct Exchange {
    request: Asked,
    answer: Answered,
}

#[derive(Debug, Deserialize)]
struct Asked {
    method: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    link: String,
    peer: IpAddr,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct Answered {
    status: u16,
    headers: BTreeMap<String, String>,
    size: usize,
    sha256: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Visits {
    address: String,
    outcome: String,
    range: i64,
    requests: i64,
    bytes: i64,
}

#[laravel::test(app = app::testing::create)]
async fn photos_are_answered_and_counted_as_the_go_service_does(app: Application) -> laravel::Result<()> {
    let recorded = Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/goldens/photos/photos.json");
    let recorded: Recorded = serde_json::from_slice(&std::fs::read(recorded)?)?;
    assert_eq!((&*recorded.key, &*recorded.base), (KEY, BASE));
    let (suppliers, _folder) = with_suppliers(&app, recorded.sources).await?;
    let mut ranges = BTreeMap::from([(0, 0)]);
    for (number, range) in (1..).zip(&recorded.ranges) {
        ranges.insert(allow(&app, range).await?, number);
    }

    let mut tags = BTreeMap::new();
    for Exchange { request, answer } in recorded.exchanges {
        let address = match &*request.source {
            "" => format!("{BASE}/cdn/v1/images/{}", request.link),
            source => links().link(source),
        };
        let mut asked = app
            .request(Method::from_bytes(request.method.as_bytes())?, address)
            .with_ip(request.peer);
        for (name, value) in &request.headers {
            let tag = tags.get(&request.source).map_or("", String::as_str);
            asked = asked.header(name, value.replace("THE TAG", tag));
        }
        let given = asked.await;
        if let Some(tag) = given.header("etag") {
            tags.insert(request.source.clone(), tag.to_owned());
        }

        assert_eq!(given.status().as_u16(), answer.status, "{request:?}");
        for (name, value) in &answer.headers {
            let given = given.header(name).unwrap_or_default();
            assert_eq!(
                given,
                value.trim_end_matches("; charset=utf-8"),
                "{name} of {request:?}"
            );
        }
        if answer.text.is_empty() {
            let sum = hex::encode(Sha256::digest(given.bytes()));
            assert_eq!((given.bytes().len(), sum), (answer.size, answer.sha256), "{request:?}");
        } else {
            let texts = [&answer.text, &given.text()].map(|text| serde_json::from_str::<Value>(text).unwrap());
            assert_eq!(texts[0], texts[1], "{request:?}");
        }
    }

    assert_eq!(suppliers.asked(), as_asked(recorded.asked));
    app.tick("write-photo-counters").await?;
    let mut visits: Vec<_> = image_cdn::usage(1)
        .await?
        .into_iter()
        .map(|row| Visits {
            address: row.client_ip,
            outcome: row.outcome,
            range: ranges[&row.allowlist_id],
            requests: row.requests,
            bytes: row.bytes,
        })
        .collect();
    visits.sort_unstable();
    let mut expected = recorded.visits;
    expected.sort_unstable();
    assert_eq!(visits, expected);
    Ok(())
}

#[laravel::test(app = app::testing::create)]
async fn a_photo_is_fetched_once_for_all_who_wait(app: Application) -> laravel::Result<()> {
    let lobby = "http://photos.example/lobby.jpg";
    let sources = BTreeMap::from([(lobby.to_owned(), Source::photo(100_000))]);
    let (suppliers, folder) = with_suppliers(&app, sources).await?;
    allow(&app, "203.0.113.0/24").await?;

    // The first one leaves before the supplier answers.
    suppliers.answers.forget_permits(Semaphore::MAX_PERMITS);
    let left = task::timeout(200.milliseconds(), load(&app, lobby)).await;
    assert!(left.is_err());
    suppliers.answers.add_permits(1);
    let photos = tokio::join!(load(&app, lobby), load(&app, lobby), load(&app, lobby));
    for photo in <[TestResponse; 3]>::from(photos) {
        photo.assert_ok().assert_header("content-type", "image/jpeg");
        assert_eq!(photo.bytes().len(), 100_000);
    }
    assert_eq!(suppliers.asked()[lobby], 1);
    assert_eq!(files_in(folder.path()), 1);
    Ok(())
}

#[laravel::test(app = app::testing::create)]
async fn nothing_in_our_own_network_is_asked_and_nothing_huge_is_kept(app: Application) -> laravel::Result<()> {
    let huge = "http://photos.example/huge.jpg";
    let sources = BTreeMap::from([
        ("http://other.example/lobby.jpg".to_owned(), Source::photo(10)),
        (huge.to_owned(), Source::photo((15 << 20) + 1)),
    ]);
    let (suppliers, folder) = with_suppliers(&app, sources).await?;
    allow(&app, "203.0.113.0/24").await?;

    let moved = load(&app, "http://photos.example/moved-to/other.example/lobby.jpg").await;
    assert_eq!(moved.assert_ok().bytes().len(), 10);
    let inside = format!("http://0.0.0.0:{}/lobby.jpg", suppliers.port);
    let moved_inside = inside.replace("http://", "http://photos.example/moved-to/");
    for source in [&*inside, &*moved_inside, huge] {
        assert!(is_placeholder(&load(&app, source).await), "{source}");
    }
    assert!(!suppliers.asked().contains_key(&inside));
    assert_eq!(files_in(folder.path()), 1);
    Ok(())
}

fn on_the_portal() -> Application {
    app::testing::configure()
        .with_env("SESSION_SECRET", SESSION_SECRET)
        .create()
}

#[laravel::test(app = on_the_portal)]
async fn what_an_operator_changes_works_at_once(app: Application) -> laravel::Result<()> {
    let lobby = "http://photos.example/lobby.jpg";
    let sources = BTreeMap::from([(lobby.to_owned(), Source::photo(10))]);
    let (_suppliers, _folder) = with_suppliers(&app, sources).await?;
    let account = NewAccount {
        username: "operator",
        password_hash: password::make("a good password").await?,
        role: "operator",
        organization_id: Some(1),
    };
    portal_users::create(account, "test").await?;
    let session = Session {
        username: "operator".to_owned(),
        expires_at: Timestamp::now() + SignedDuration::from_hours(1),
        selected_organization_id: None,
    };
    let cookie = format!("abeds_session={}", session.seal(&SessionKey::new(SESSION_SECRET)));
    let ask = |method, path: &str, body: Value| {
        let request = app.request(method, format!("/internal/v1/cdn{path}"));
        request.header("cookie", &cookie).json(body)
    };

    load(&app, lobby).await.assert_forbidden();
    let range = json!({"cidr": "203.0.113.7", "label": "a partner"});
    let range: Value = ask(Method::POST, "/allowlist", range).await.assert_created().json();
    load(&app, lobby).await.assert_ok();
    let one = format!("/allowlist/{}", range["id"]);
    ask(Method::PUT, &one, json!({"enabled": false})).await.assert_ok();
    load(&app, lobby).await.assert_forbidden();
    ask(Method::PUT, &one, json!({"enabled": true})).await.assert_ok();
    load(&app, lobby).await.assert_ok();
    ask(Method::DELETE, &one, json!({})).await.assert_ok();
    load(&app, lobby).await.assert_forbidden();

    let usage: Value = ask(Method::GET, "/usage", json!({})).await.assert_ok().json();
    let requests = ["denied", "hit", "miss"].map(|outcome| usage["totals"][outcome]["requests"].clone());
    assert_eq!(requests, [json!(3), json!(1), json!(1)]);
    Ok(())
}

#[laravel::test(app = app::testing::create)]
async fn there_are_no_photos_where_they_are_switched_off(app: Application) {
    let answer = load(&app, "http://photos.example/lobby.jpg").await;
    answer.assert_not_found().assert_json_path("error.code", "not_found");
}

/// How many files there are, in whatever folder.
fn files_in(folder: &Path) -> usize {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries
        .map(|entry| if entry.is_dir() { files_in(&entry) } else { 1 })
        .sum()
}
