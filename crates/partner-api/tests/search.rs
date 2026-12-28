//! The search endpoints on real hotel content, compared with what the Go service sends: see
//! `parity/goldens/search`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

#[path = "../../search/tests/golden/mod.rs"]
mod golden;
#[path = "../../search/tests/made_up/mod.rs"]
mod made_up;
mod shop;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::portal::Portal;
use abeds_auth::session::SessionKey;
use abeds_foundation::image_links::ImageLinks;
use abeds_partner_api::rest::gateway;
use abeds_partner_api::rest::guard::Guard;
use abeds_partner_api::rest::search::routes;
use abeds_partner_api::rest::session::{Sessions, recorded};
use abeds_partner_api::search::PartnerImages;
use abeds_sessionlog::{Kind, SessionId};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::routing::post;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::{Application, Result};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use shop::Shop;
use tower::ServiceExt as _;

/// What the gateway and the guard add to every answer. Go's log repeats it with every entry, ours
/// does not.
const OF_EVERY_ANSWER: [&str; 11] = [
    "Access-Control-Allow-Headers",
    "Access-Control-Allow-Methods",
    "Access-Control-Allow-Origin",
    "Access-Control-Expose-Headers",
    "Access-Control-Max-Age",
    "Content-Security-Policy",
    "Referrer-Policy",
    "Vary",
    "X-Abeds-Mode",
    "X-Content-Type-Options",
    "X-Frame-Options",
];

#[derive(Deserialize)]
struct Case {
    method: String,
    target: String,
    key: String,
    /// The session the request names: a text, or `last` for the one of the request before.
    #[serde(default)]
    session: String,
    request: String,
    status: u16,
    content_type: String,
    mode: String,
    continues: bool,
    #[serde(default)]
    body: String,
    events: Option<Folded>,
    log: Option<Value>,
}

/// What a client of a stream holds after the last event.
#[derive(Deserialize)]
struct Folded {
    properties: Vec<Value>,
    last: Map<String, Value>,
}

struct Server {
    router: Router,
    shop: Shop,
}

#[laravel::test(app = made_up::app)]
async fn partners_get_the_answers_of_the_go_service(app: Application) -> Result<()> {
    let server = server(&app).await?;
    let lines = golden::lines::<Value>("http.jsonl.gz").into_iter().skip(1);
    let mut found = Vec::new();
    let mut last = String::new();
    for line in lines {
        let case: Case = serde_json::from_value(line).unwrap();
        let named = if case.session == "last" { &last } else { &case.session };
        let response = server.send(&case, named).await;
        let header = |name: &str| {
            let value = response.headers().get(name).and_then(|value| value.to_str().ok());
            value.unwrap_or_default().to_owned()
        };
        let session = header("x-abeds-session");
        let head = json!([
            response.status().as_u16(),
            header("content-type"),
            header("x-abeds-mode"),
            !session.is_empty() && session == *named
        ]);
        let expected = json!([case.status, case.content_type, case.mode, case.continues]);
        let text = String::from_utf8(to_bytes(response.into_body(), usize::MAX).await.unwrap().to_vec()).unwrap();
        let text = server.shop.comparable(&case.key, &text);

        let mut differences = golden::differences(&expected, &head);
        match &case.events {
            Some(events) => {
                let folded = fold(&text);
                differences.extend(golden::differences(
                    &json!(events.properties),
                    &json!(folded.properties),
                ));
                differences.extend(golden::differences(&json!(events.last), &json!(folded.last)));
            }
            // Byte by byte: the order of the fields and the spelling of numbers are the contract's.
            None if own_words(&case.body) != own_words(&text) => {
                let parsed = |text: &str| serde_json::from_str(text).unwrap_or(Value::from(text));
                differences.extend(golden::differences(&parsed(&case.body), &parsed(&text)));
                differences.push("the bytes differ".to_owned());
            }
            None => {}
        }
        if let Some(log) = &case.log {
            differences.extend(golden::differences(&ours(log), &server.shop.logged(&session).await?));
        }
        let label = |difference| {
            let Case {
                method,
                target,
                key,
                request,
                ..
            } = &case;
            format!("{method} {target} of {key}, {request}: {difference}")
        };
        found.extend(differences.into_iter().map(label));
        if !session.is_empty() {
            // Otherwise the next request could be numbered before this one is written.
            server.shop.ended(&session).await?;
        }
        last = session;
    }
    golden::assert_none(&found);
    Ok(())
}

/// A client that closes its connection gets no answer, and the log says so instead of showing a
/// request that never ended.
#[laravel::test(app = made_up::app)]
async fn a_client_that_leaves_is_noted(app: Application) -> Result<()> {
    let mut server = server(&app).await?;
    let mut case: Case = serde_json::from_value(golden::lines::<Value>("http.jsonl.gz").swap_remove(1)).unwrap();

    case.target = "/client/v1/search/by-location/stream".to_owned();
    let stream = server.send(&case, "").await;
    assert_eq!(stream.status(), StatusCode::OK);
    let session = stream.headers()["x-abeds-session"].to_str().unwrap().to_owned();
    drop(stream);
    let (_, entries) = server.shop.ended(&session).await?;
    let meta = &entries.last().unwrap().meta;
    assert_eq!((&meta["stream"], &meta["client_gone"]), (&json!(true), &json!(true)));

    // The next step of the same session, because the answer that would name a new one never comes.
    let endless = post(std::future::pending::<()>);
    let sessions = server.shop.sessions();
    let endless = guard().protect(None, recorded(&sessions, Kind::Shopping, endless));
    server.router = gateway::serve(Router::new().route("/endless", endless), false);
    case.target = "/endless".to_owned();
    let answer = tokio::time::timeout(Duration::from_millis(300), server.send(&case, &session)).await;
    assert!(answer.is_err());
    let (logged, entries) = server.shop.ended(&session).await?;
    assert_eq!((&*logged.status, logged.steps), ("error", 2));
    assert_eq!(entries.last().unwrap().meta["client_gone"], true);
    Ok(())
}

/// A search that does not end is given up, in the way its client can still be told.
#[laravel::test(app = made_up::app)]
async fn a_search_has_a_ceiling(app: Application) -> Result<()> {
    let mut server = server(&app).await?;
    server.shop.with_an_endless_supplier();
    let mut case: Case = serde_json::from_value(golden::lines::<Value>("http.jsonl.gz").swap_remove(1)).unwrap();
    case.request = r#"{"destination": "Istanbul", "checkin": "2027-06-01", "checkout": "2027-06-03"}"#.to_owned();
    let too_long = json!({"code": "internal", "message": "the search took too long to complete"});

    server.router = router(&server.shop, server.shop.sessions(), Duration::ZERO);
    for target in [
        "/client/v1/search/by-location",
        "/client/v1/search/by-location/stream",
        "/api/v1/search",
    ] {
        case.target = target.to_owned();
        let answer = server.send(&case, "").await;
        assert_eq!(answer.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(read(answer).await["error"], too_long);
    }

    // The first hotels are out when the time is over.
    server.router = router(&server.shop, server.shop.sessions(), Duration::from_secs(3));
    case.target = "/client/v1/search/by-location/stream".to_owned();
    let stream = server.send(&case, "").await;
    assert_eq!(stream.status(), StatusCode::OK);
    let session = stream.headers()["x-abeds-session"].to_str().unwrap().to_owned();
    let events = to_bytes(stream.into_body(), usize::MAX).await.unwrap();
    let events = std::str::from_utf8(&events).unwrap();
    let (before, last) = events.trim_end().rsplit_once("\n\n").unwrap();
    assert!(before.starts_with("event: revision\nid: 1\n"));
    let error = last.strip_prefix("event: error\ndata: ").unwrap();
    assert_eq!(serde_json::from_str::<Value>(error).unwrap()["error"], too_long);
    let (logged, entries) = server.shop.ended(&session).await?;
    let answer = entries.last().unwrap();
    assert_eq!((&*logged.status, answer.status), ("ok", 200));
    assert_eq!(answer.meta["error_code"], "internal");
    Ok(())
}

/// The portal searches through the older route: a kept search answers again, and what an operator
/// sees of the suppliers stays out of a viewer's answer.
#[laravel::test(app = made_up::app)]
async fn a_portal_user_can_ask_a_kept_search_again(app: Application) -> Result<()> {
    let mut server = server(&app).await?;
    // Our own addresses are for partners only.
    server.shop.images = our_images();
    server.router = router(&server.shop, server.shop.sessions(), Duration::from_secs(20));
    let body = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 3});
    let ask = async |user: &str, method: &str, headers: &[(&str, &str)]| {
        let session = abeds_auth::portal::Session {
            username: user.to_owned(),
            expires_at: Timestamp::now() + SignedDuration::from_hours(1),
            // Only the owner's choice counts.
            selected_organization_id: Some(400),
        };
        let cookie = session.seal(&SessionKey::new("synthetic-session-secret"));
        let query = "?region_id=178043&checkin=2027-06-01&checkout=2027-06-03&limit=3";
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/v1/search{}", if method == "GET" { query } else { "" }))
            .header("host", "api.example")
            .header("cookie", format!("abeds_session={cookie}"));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        server.router.clone().oneshot(request).await.unwrap()
    };
    let user = async |role: &str| {
        db::query!(
            "SELECT username FROM own_portal.portal_users
             WHERE role = {role} AND status = 'active' ORDER BY id LIMIT 1"
        )
        .scalar::<String>()
        .await
    };

    let operator = user("operator").await?.unwrap();
    let first = ask(&operator, "POST", &[]).await;
    let session = first.headers()["x-abeds-session"].to_str().unwrap().to_owned();
    let first = read(first).await;
    assert_eq!(first["search_run"]["reused"], false);
    assert!(first["facets"]["suppliers"].is_array());
    let run = first["search_run"]["id"].as_str().unwrap();

    let again = read(ask(&operator, "POST", &[("x-abeds-search-run", run)]).await).await;
    assert_eq!(again["search_run"]["reused"], true);
    assert_eq!(again["properties"], first["properties"]);
    // A link must not depend on a page that is about to disappear.
    let link = read(ask(&operator, "GET", &[("x-abeds-search-run", run)]).await).await;
    assert_eq!(link["search_run"]["reused"], false);

    let (logged, _) = server.shop.ended(&session).await?;
    assert_eq!(logged.principal, format!("portal:{operator}"));
    assert_eq!((&*logged.client_id, logged.organization_id), ("", 1));

    let as_client = ask(&operator, "POST", &[("x-abeds-act-as", "key-some")]).await;
    assert_eq!(as_client.status(), StatusCode::SERVICE_UNAVAILABLE);

    let viewer = user("viewer").await?.unwrap();
    let seen = read(ask(&viewer, "POST", &[]).await).await;
    assert!(seen["properties"].as_array().is_some_and(|hotels| !hotels.is_empty()));
    assert_eq!(seen["facets"].get("suppliers"), None);
    assert!(!seen.to_string().contains("https://images.example"));

    let owner = user("platform_owner").await?.unwrap();
    let answer = ask(&owner, "POST", &[]).await;
    let session = answer.headers()["x-abeds-session"].to_str().unwrap().to_owned();
    assert_eq!(read(answer).await["currency"], "EUR");
    assert_eq!(server.shop.ended(&session).await?.0.organization_id, 400);
    Ok(())
}

#[laravel::test(app = made_up::app)]
async fn a_partner_can_get_images_by_our_address(app: Application) -> Result<()> {
    let mut server = server(&app).await?;
    let links = our_images().0.unwrap();
    let mut case: Case = serde_json::from_value(golden::lines::<Value>("http.jsonl.gz").swap_remove(1)).unwrap();
    let place = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 20});
    (case.key, case.request) = ("key-free".to_owned(), place.to_string());
    let targets = [
        "/client/v1/search/by-location",
        "/client/v1/search/by-location/stream",
        "/api/v1/search",
    ];
    let mut answers = Vec::new();
    for images in [PartnerImages::default(), our_images()] {
        server.shop.images = images;
        server.router = router(&server.shop, Sessions(None), Duration::from_secs(20));
        for target in targets {
            case.target = target.to_owned();
            let body = to_bytes(server.send(&case, "").await.into_body(), usize::MAX)
                .await
                .unwrap();
            let text = String::from_utf8(body.to_vec()).unwrap();
            let hotels = match serde_json::from_str::<Value>(&text) {
                Ok(mut answer) => answer["properties"].take(),
                Err(_) => json!(fold(&text).properties),
            };
            let addresses = hotels.as_array().unwrap().iter().flat_map(|hotel| {
                let images = hotel["images"].as_array().into_iter().flatten();
                let addresses = images.map(|image| &image["url"]).chain([&hotel["image_url"]]);
                addresses.map(|address| address.as_str().unwrap_or_default().to_owned())
            });
            answers.push(addresses.collect::<Vec<_>>());
        }
    }
    let (theirs, ours) = answers.split_at(targets.len());
    assert!(theirs[0].iter().filter(|address| !address.is_empty()).count() > 20);
    for (theirs, ours) in theirs.iter().zip(ours) {
        assert_eq!(
            *ours,
            theirs.iter().map(|address| links.link(address)).collect::<Vec<_>>()
        );
    }
    Ok(())
}

fn our_images() -> PartnerImages {
    let links = ImageLinks::new(b"synthetic image key", "https://images.example");
    PartnerImages(Some(Arc::new(links)))
}

async fn read(response: Response) -> Value {
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&body).unwrap_or_else(|_| panic!("{status}: {}", String::from_utf8_lossy(&body)))
}

/// Without a log every answer still names a session, so a client can always send one.
#[laravel::test(app = made_up::app)]
async fn a_session_is_named_without_a_log(app: Application) -> Result<()> {
    let mut server = server(&app).await?;
    server.router = router(&server.shop, Sessions(None), Duration::from_secs(20));
    let line = golden::lines::<Value>("http.jsonl.gz").swap_remove(1);
    let case: Case = serde_json::from_value(line).unwrap();
    let response = server.send(&case, "").await;
    assert_eq!(response.status().as_u16(), case.status);
    let session = response.headers()["x-abeds-session"].to_str().unwrap();
    assert!(SessionId::parse(session).is_some());
    Ok(())
}

async fn server(app: &Application) -> Result<Server> {
    let shop = Shop::open(app).await?;
    let router = router(&shop, shop.sessions(), Duration::from_secs(20));
    Ok(Server { router, shop })
}

fn guard() -> Arc<Guard> {
    Arc::new(Guard {
        clients: shop::clients(),
        portal: Arc::new(Portal::new(SessionKey::new("synthetic-session-secret"), false)),
    })
}

fn router(shop: &Shop, sessions: Sessions, ceiling: Duration) -> Router {
    gateway::serve(routes(shop.searches(ceiling), &guard(), &sessions), false)
}

impl Server {
    async fn send(&self, case: &Case, session: &str) -> Response {
        let request = &case.request;
        let mut sent = Request::builder()
            .method(&*case.method)
            .uri(&case.target)
            .header("host", "api.example")
            .header("authorization", shop::signed(&case.key))
            .header("content-type", "application/json")
            .header("user-agent", "parity")
            .header("accept-encoding", "identity");
        if !request.is_empty() {
            sent = sent.header("content-length", request.len());
        }
        if !session.is_empty() {
            // A server drops the spaces around a header's value.
            sent = sent.header("x-abeds-session", session.trim());
        }
        let sent = sent.body(Body::from(request.clone())).unwrap();
        self.router.clone().oneshot(sent).await.unwrap()
    }
}

/// Go's log as ours would be. How many events a stream needs depends on the clock.
fn ours(log: &Value) -> Value {
    let mut log: Value = serde_json::from_str(&shop::nameless(&log.to_string())).unwrap();
    for entry in log["entries"].as_array_mut().unwrap() {
        if let Some(events) = entry["meta"].get_mut("events_sent") {
            *events = "some".into();
        }
        if let Some(headers) = entry["meta"].get_mut("response_headers") {
            let headers = headers.as_object_mut().unwrap();
            headers.retain(|name, _| !OF_EVERY_ANSWER.contains(&name.as_str()));
        }
    }
    log
}

/// An answer up to where it quotes the JSON parser, whose wording is not ours.
fn own_words(body: &str) -> &str {
    body.split_once("is not valid JSON: ").map_or(body, |(own, _)| own)
}

/// Applies the events in turn, as a client does.
fn fold(text: &str) -> Folded {
    let mut hotels: BTreeMap<String, Value> = BTreeMap::new();
    let mut revision = 0;
    let mut frames = text.strip_suffix("\n\n").unwrap().split("\n\n").peekable();
    while let Some(frame) = frames.next() {
        let (head, data) = frame.split_once("\ndata: ").unwrap();
        let mut event: Map<String, Value> = serde_json::from_str(data).unwrap();
        let number = event.remove("revision").unwrap().as_u64().unwrap();
        assert_eq!(head, format!("event: revision\nid: {number}"));
        assert!(number > revision);
        revision = number;
        for hotel in event.remove("properties").unwrap().as_array().unwrap() {
            hotels.insert(hotel["property_id"].as_str().unwrap().to_owned(), hotel.clone());
        }
        for id in event.remove("removed_property_ids").unwrap().as_array().unwrap() {
            assert!(hotels.remove(id.as_str().unwrap()).is_some());
        }
        let order = event.remove("ordered_property_ids").unwrap();
        let order: Vec<String> = serde_json::from_value(order).unwrap();
        assert_eq!(event["complete"], frames.peek().is_none());
        assert_eq!(event["complete"], event.contains_key("summary"));
        if frames.peek().is_none() {
            assert_eq!(order.len(), hotels.len());
            return Folded {
                properties: order.iter().map(|id| hotels[id].clone()).collect(),
                last: event,
            };
        }
    }
    panic!("a stream without events");
}
