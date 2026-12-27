//! What the tests of quotes and creates share: the REST router and the gRPC service over one booking
//! service on the clone, with the made-up suppliers behind it.

pub mod masks;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use abeds_auth::portal::{Portal, Session};
use abeds_auth::session::SessionKey;
use abeds_booking::BookingService;
use abeds_foundation::seal::Sealer;
use abeds_partner_api::booking::PARTNER_VIEW;
use abeds_partner_api::pb::booking_service_client::BookingServiceClient;
use abeds_partner_api::pb::messaging_service_client::MessagingServiceClient;
use abeds_partner_api::pb::webhook_service_client::WebhookServiceClient;
use abeds_partner_api::rest::gateway;
use abeds_partner_api::rest::guard::Guard;
use abeds_partner_api::search::Searches;
use abeds_partner_api::{grpc, rest};
use abeds_sessionlog::SessionId;
use abeds_webhooks::{Network, Webhooks, is_public};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request};
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::http::client::reqwest::dns::{Addrs, Name, Resolve, Resolving};
use laravel::{Application, Result};
use prost::Message;
use regex::{Captures, Regex};
use serde::Serialize;
use serde_json::{Value, json};
use tonic::service::Routes;
use tonic::{Response, Status};
use tower::ServiceExt as _;

use crate::made_up;
use crate::shop::{self, Shop};

pub fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

static NAME: LazyLock<Regex> = LazyLock::new(|| regex(r"<(?:(key-\w+)/)?(r[0-9a-f]+(?:\+\d+)?)>"));
pub static ID: LazyLock<Regex> = LazyLock::new(|| regex(r"\b[0-9a-f]{32}\b"));
pub static TOKEN: LazyLock<Regex> = LazyLock::new(|| regex(r#""([0-9a-f]{64})""#));
static MOMENT: LazyLock<Regex> = LazyLock::new(|| regex(r"\b20\d\d-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|\+00:00)"));
pub static MILLIS: LazyLock<Regex> = LazyLock::new(|| regex(r#""([a-z_]+_ms)":\d+"#));

/// The ids of the offers that were found, by key and name, and the way back.
#[derive(Default)]
pub struct Names {
    ids: HashMap<(String, String), String>,
    names: HashMap<String, String>,
}

impl Names {
    pub fn learn(&mut self, shop: &Shop, key: &str, answer: &str) {
        for id in ID.find_iter(answer).map(|id| id.as_str()) {
            let Some(live) = shop.service.offer(key, id, Timestamp::MIN) else {
                continue;
            };
            let found = live.found();
            let name = match found.bed {
                0 => found.offer.rate_id.to_owned(),
                bed => format!("{}+{bed}", found.offer.rate_id),
            };
            self.names.insert(id.to_owned(), format!("<{name}>"));
            self.ids.insert((key.to_owned(), name), id.to_owned());
        }
    }

    /// The text with the ids behind its names.
    pub fn resolve(&self, key: &str, text: &str) -> String {
        let id = |found: &Captures| {
            let owner = found.get(1).map_or(key, |owner| owner.as_str());
            let id = self.ids.get(&(owner.to_owned(), found[2].to_owned()));
            id.unwrap_or_else(|| panic!("{} was not found by {owner}", &found[0]))
                .clone()
        };
        NAME.replace_all(text, id).into_owned()
    }

    /// The text with names for its ids: the ones the request used, else the supplier's.
    pub fn named(&self, key: &str, request: &str, text: &str) -> String {
        let used: HashMap<String, &str> = NAME
            .find_iter(request)
            .map(|name| (self.resolve(key, name.as_str()), name.as_str()))
            .collect();
        let name = |id: &Captures| match used.get(&id[0]) {
            Some(name) => (*name).to_owned(),
            None => self.names.get(&id[0]).cloned().unwrap_or_else(|| id[0].to_owned()),
        };
        ID.replace_all(text, name).into_owned()
    }
}

/// An answer up to where it quotes the JSON parser, whose wording is not ours.
pub fn own_words(body: &str) -> &str {
    body.split_once("is not valid JSON: ").map_or(body, |(own, _)| own)
}

/// The tests of one file take turns, because they read what the one made-up seller was asked.
pub static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Takes out what the keys of these tests booked.
pub async fn clean() -> Result<()> {
    for sql in include_str!("../../../../parity/goldens/create/clean.sql")
        .split(";\n")
        .filter(|sql| !sql.trim().is_empty())
    {
        db::default_connection()?.query(sql).delete().await?;
    }
    Ok(())
}

/// Takes out what the keys of these tests booked and changed. In one transaction, because the script has
/// temporary tables, which one connection keeps.
pub async fn clean_changes() -> Result<()> {
    let sql = include_str!("../../../../parity/goldens/change/clean.sql");
    db::transaction(async |_| {
        for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
            run(sql).await?;
        }
        Ok(())
    })
    .await
}

/// The value of a header, or nothing.
pub fn header(headers: &HeaderMap, name: &str) -> String {
    let value = headers.get(name).map(|value| value.to_str().unwrap());
    value.unwrap_or_default().to_owned()
}

/// The made-up name service of the recorder, so that no test asks a real one.
struct NameService;

impl Resolve for NameService {
    fn resolve(&self, name: Name) -> Resolving {
        let addresses: Option<&[&str]> = match name.as_str() {
            "hooks.example.com" => Some(&["93.184.216.34"]),
            "six.example.com" => Some(&["2606:4700::1111"]),
            "inside.example.com" => Some(&["10.0.0.5"]),
            "mixed.example.com" => Some(&["93.184.216.34", "192.168.0.9"]),
            "none.example.com" => Some(&[]),
            "localhost" => Some(&["127.0.0.1", "::1"]),
            _ => None,
        };
        let addresses = addresses.map(|addresses| {
            let addresses = addresses
                .iter()
                .map(|address| SocketAddr::new(address.parse().unwrap(), 0));
            Box::new(addresses.collect::<Vec<_>>().into_iter()) as Addrs
        });
        Box::pin(async { addresses.ok_or_else(|| "no such host".into()) })
    }
}

pub struct Server {
    pub shop: Shop,
    pub sealer: Sealer,
    pub bookings: Arc<BookingService>,
    pub router: Router,
}

impl Server {
    /// Everything in it goes by this clock. What reads the clock of the database as well needs the real one.
    pub async fn open(app: &Application, clock: fn() -> Timestamp) -> Result<Self> {
        Self::open_with(app, clock, |_| ()).await
    }

    /// The same with what a deployment can switch on.
    pub async fn open_with(
        app: &Application,
        clock: fn() -> Timestamp,
        switch: impl FnOnce(&mut BookingService),
    ) -> Result<Self> {
        *made_up::quote::NOW.lock().unwrap() = Some(clock());
        let shop = Shop::open(app).await?;
        let sealer = Sealer::new("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=")?;
        let mut bookings = BookingService::new(shop.service.clone(), sealer.clone(), PARTNER_VIEW);
        bookings.clock = clock;
        switch(&mut bookings);
        let bookings = Arc::new(bookings);
        let guard = Arc::new(Guard {
            clients: shop::clients(),
            portal: Arc::new(Portal::new(SessionKey::new("synthetic-session-secret"), false)),
        });
        let sessions = shop.sessions();
        let searches = Searches {
            service: shop.service.clone(),
            clock,
            ceiling: Duration::from_secs(20),
            images: shop.images.clone(),
        };
        let routes = rest::search::routes(Arc::new(searches), &guard, &sessions);
        let routes = routes.merge(rest::booking::routes(bookings.clone(), &guard, &sessions));
        let routes = routes.merge(rest::change::routes(bookings.clone(), &guard, &sessions));
        let routes = routes.merge(rest::messaging::routes(bookings.clone(), &guard, &sessions));
        let hooks = Webhooks::new(sealer.clone(), Network::new(Arc::new(NameService), is_public));
        let routes = routes.merge(rest::webhooks::routes(
            bookings.clone(),
            Arc::new(hooks),
            &guard,
            &sessions,
        ));
        Ok(Self {
            router: gateway::serve(routes, false),
            shop,
            sealer,
            bookings,
        })
    }

    pub fn calls(&self) -> BookingServiceClient<Routes> {
        let service = grpc::booking::service(self.bookings.clone(), &shop::clients(), &self.shop.sessions());
        BookingServiceClient::new(Routes::new(service))
    }

    pub fn webhooks(&self) -> WebhookServiceClient<Routes> {
        let service = grpc::webhooks::service(&shop::clients());
        WebhookServiceClient::new(Routes::new(service))
    }

    pub fn conversations(&self) -> MessagingServiceClient<Routes> {
        let service = grpc::messaging::service(self.bookings.clone(), &shop::clients(), &self.shop.sessions());
        MessagingServiceClient::new(Routes::new(service))
    }

    /// The status, the session and the text of the answer.
    pub async fn send(&self, target: &str, key: &str, body: String) -> (u16, String, String) {
        let (status, headers, body) = self.post(target, key, body).await;
        (status, header(&headers, "x-abeds-session"), body)
    }

    pub async fn post(&self, target: &str, key: &str, body: String) -> (u16, HeaderMap, String) {
        self.ask("POST", target, key, body).await
    }

    /// Signs with the key, or in to the portal for `portal:<user>`.
    pub async fn ask(&self, method: &str, target: &str, key: &str, body: String) -> (u16, HeaderMap, String) {
        self.ask_in("", method, target, key, body).await
    }

    /// The same for a client that names a session.
    pub async fn ask_in(
        &self,
        session: &str,
        method: &str,
        target: &str,
        key: &str,
        body: String,
    ) -> (u16, HeaderMap, String) {
        let request = Request::builder()
            .method(method)
            .uri(target)
            .header("host", "api.example")
            .header("x-abeds-session", session);
        let request = match key.strip_prefix("portal:") {
            None => request.header("authorization", shop::signed(key)),
            Some(user) => {
                let session = Session {
                    username: user.to_owned(),
                    expires_at: Timestamp::now() + SignedDuration::from_hours(1),
                    selected_organization_id: None,
                };
                let session = session.seal(&SessionKey::new("synthetic-session-secret"));
                request.header("cookie", format!("abeds_session={session}"))
            }
        };
        let request = request.body(Body::from(body)).unwrap();
        let answer = self.router.clone().oneshot(request).await.unwrap();
        let status = answer.status().as_u16();
        let headers = answer.headers().clone();
        let body = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// A rate of the supplier that this key finds in the middle of Istanbul.
    pub async fn rate(&self, key: &str, supplier_code: &str) -> String {
        let place = json!({"region_id": "178043", "checkin": "2027-06-01", "checkout": "2027-06-03", "limit": 20});
        let target = "/client/v1/search/by-location";
        let (_, _, answer) = self.send(target, key, place.to_string()).await;
        let is_theirs = |id: &&str| {
            let live = self.shop.service.offer(key, id, Timestamp::MIN);
            live.is_some_and(|live| live.found().offer.supplier_code == supplier_code)
        };
        let mut ids = ID.find_iter(&answer).map(|id| id.as_str());
        ids.find(is_theirs).unwrap().to_owned()
    }

    pub async fn quote(&self, key: &str, rate_id: &str) -> (u16, Value) {
        let request = json!({"rate_id": rate_id}).to_string();
        let (status, _, answer) = self.send("/client/v1/bookings/quote", key, request).await;
        let mut answer: Value = serde_json::from_str(&answer).unwrap();
        (status, answer["error"]["message"].take())
    }
}

/// What came back for a request over REST or gRPC. The message of a gRPC answer is shown as JSON.
pub struct Answer {
    pub status: i64,
    pub body: String,
    pub message: String,
    pub session: String,
}

/// A recorded gRPC message, which is in hexadecimal.
pub fn read<T: Message + Default>(hexadecimal: &str) -> T {
    T::decode(&*hex::decode(hexadecimal).unwrap()).unwrap()
}

pub fn answered<T: Serialize>(answer: std::result::Result<Response<T>, Status>) -> Answer {
    let (status, message, metadata, body) = match answer {
        Ok(answer) => {
            let metadata = answer.metadata().clone();
            (0, String::new(), metadata, json!(answer.into_inner()).to_string())
        }
        Err(refusal) => {
            let code: i32 = refusal.code().into();
            (
                code,
                refusal.message().to_owned(),
                refusal.metadata().clone(),
                String::new(),
            )
        }
    };
    Answer {
        status: status.into(),
        body,
        message,
        session: header(&metadata.into_headers(), "x-abeds-session"),
    }
}

/// A recorded request over gRPC, signed with the key.
pub fn signed<T: Message + Default>(key: &str, hexadecimal: &str) -> tonic::Request<T> {
    let mut request = tonic::Request::new(read(hexadecimal));
    let signature = shop::signed(key).parse().unwrap();
    request.metadata_mut().insert("authorization", signature);
    request
}

/// The text without what differs each time: how long it took, and moments of now or of the recording.
pub fn masked(text: &str, recorded: Timestamp) -> String {
    let text = MILLIS.replace_all(text, r#""$1":0"#);
    let is_recent = |at: Timestamp| {
        [recorded, Timestamp::now()]
            .iter()
            .any(|now| at.duration_since(*now).abs() < SignedDuration::from_hours(25))
    };
    let mask = |found: &Captures| match found[0].parse() {
        Ok(at) if is_recent(at) => "<moment>".to_owned(),
        _ => found[0].to_owned(),
    };
    MOMENT.replace_all(&text, mask).into_owned()
}

/// What the log has of a session of one request, as the Go recorder writes it.
pub async fn session(server: &Server, id: &str) -> Result<Value> {
    if id.is_empty() {
        return Ok(Value::Null);
    }
    let (session, entries) = server.shop.ended(id).await?;
    let links = server.shop.log.links(&SessionId::parse(id).unwrap()).await?;
    let links = links
        .iter()
        .map(|link| format!("{} {}", link.relation, link.itinerary_id));
    let (first, last) = (&entries[0], &entries[entries.len() - 1]);
    Ok(json!({
        "kind": session.kind,
        "status": session.status,
        "itinerary_id": session.itinerary_id,
        "steps": session.steps,
        "links": links.collect::<Vec<_>>(),
        "name": first.name,
        "about": first.meta.get("itinerary_id"),
        "answered": last.status,
        "entries": entries.len(),
    }))
}

pub async fn run(sql: &str) -> Result<()> {
    let sql = db::AssertSqlSafe(sql.to_owned());
    db::default_connection()?.query(sql).update().await?;
    Ok(())
}

/// An active user of the portal, for a key that Go recorded as `portal:<role>`. Every other key is as it was.
pub async fn signed_in(key: &str) -> Result<String> {
    let Some(role) = key.strip_prefix("portal:") else {
        return Ok(key.to_owned());
    };
    let user = db::query!(
        "SELECT username FROM own_portal.portal_users WHERE role = {role} AND status = 'active' ORDER BY id LIMIT 1"
    );
    let user: Option<String> = user.scalar().await?;
    Ok(format!("portal:{}", user.unwrap()))
}
