//! Hotel content, geography, counters and rates, compared with what the Go service sends: see
//! `parity/goldens/content`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

#[path = "../../search/tests/golden/mod.rs"]
mod golden;

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::portal::Portal;
use abeds_auth::session::SessionKey;
use abeds_auth::{Client, Clients, Mode, Modules, Secret};
use abeds_booking::BookingService;
use abeds_db::fx_rates;
use abeds_foundation::image_links::ImageLinks;
use abeds_foundation::seal::Sealer;
use abeds_partner_api::api::{Api, Reflection};
use abeds_partner_api::booking::PARTNER_VIEW;
use abeds_partner_api::content::Contents;
use abeds_partner_api::pb;
use abeds_partner_api::rest::guard::Guard;
use abeds_partner_api::search::{PartnerImages, Searches};
use abeds_partner_api::session::Sessions;
use abeds_search::{FxTable, SearchService, Settings, Setup};
use abeds_webhooks::{Network, Webhooks};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request as HttpRequest;
use futures_util::{StreamExt as _, stream};
use jiff::{SignedDuration, Timestamp};
use laravel::{Application, Result};
use prost::Message;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256, Sha512};
use tonic::client::Grpc;
use tonic::codegen::http::uri::PathAndQuery;
use tonic::service::Routes;
use tonic::{Request, Status};
use tonic_prost::ProstCodec;
use tower::ServiceExt as _;

fn app() -> Application {
    on("abeds_catalogue")
}

/// A database that is not there.
fn without_a_database() -> Application {
    on("abeds_nowhere")
}

fn on(database: &str) -> Application {
    let url = format!("postgres://postgres@127.0.0.1:5435/{database}?options=-c%20jit%3Doff");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", url)
        .create()
}

/// The whole API with synthetic keys.
fn api(setup: Setup, images: PartnerImages) -> Api {
    let settings = Settings {
        candidate_cap: 10,
        candidate_lifetime: SignedDuration::ZERO,
        supplier_timeout: Duration::from_secs(1),
        concurrency: NonZeroUsize::MIN,
        stream_window: Duration::ZERO,
        offer_capacity: 10,
        kept_offers: 10,
    };
    let search = Arc::new(SearchService::new(settings, setup));
    let sealer = Sealer::new("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap();
    let clients = ["key-free", "key-content", "key-test", "local_test_key"].map(|key| Client {
        key: key.to_owned(),
        secret: Secret::new(format!("secret of {key}")),
        mode: if key == "key-test" { Mode::Test } else { Mode::Live },
        name: key.to_owned(),
        modules: Modules::parse(if key == "key-content" { "content" } else { "" }).unwrap(),
        organization_id: 1,
    });
    Api {
        guard: Arc::new(Guard {
            clients: Arc::new(Clients::new(clients)),
            portal: Arc::new(Portal::new(SessionKey::new("synthetic-session-secret"), false)),
        }),
        contents: Arc::new(Contents::new(search.amenities(), images)),
        bookings: Arc::new(BookingService::new(search.clone(), sealer.clone(), PARTNER_VIEW)),
        hooks: Arc::new(Webhooks::new(sealer, Network::public())),
        searches: Arc::new(Searches::new(search)),
        sessions: Sessions(None),
        modules: Modules::parse("").unwrap(),
        https: false,
        agencies: None,
        reflection: Reflection::Off,
    }
}

async fn setup() -> Result<Setup> {
    let rates = fx_rates::all().await?;
    let mut fx = FxTable::new(rates.iter().map(|rate| (&*rate.currency_code, rate.per_usd)));
    fx.updated_at = rates.iter().map(|rate| rate.updated_at).max();
    Ok(Setup {
        fx: Arc::new(fx),
        ..Default::default()
    })
}

/// Images by our own address, as the recorded servers with `links` name them.
fn our_images() -> PartnerImages {
    let links = ImageLinks::new(b"synthetic image key", "https://images.example");
    PartnerImages(Some(Arc::new(links)))
}

fn signed(key: &str) -> String {
    let now = Timestamp::now().as_second();
    let signature = hex::encode(Sha512::digest(format!("{key}secret of {key}{now}")));
    format!("ABEDS apikey={key},signature={signature},timestamp={now}")
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Case {
    target: String,
    key: String,
    /// Whether the server names images by our own address.
    links: bool,
    status: u16,
    content_type: String,
    mode: String,
    body: String,
    /// The SHA-256 of the body, where only that was recorded.
    digest: String,
}

/// The status, the content type, the mode and the body, whose timings are 0.
async fn get(router: &Router, key: &str, target: &str) -> (Value, String) {
    let mut request = HttpRequest::get(target).header("host", "api.example");
    if !key.is_empty() {
        request = request.header("authorization", signed(key));
    }
    let response = router.clone().oneshot(request.body(Body::empty()).unwrap()).await;
    let response = response.unwrap();
    let header = |name: &str| {
        let value = response.headers().get(name).and_then(|value| value.to_str().ok());
        value.unwrap_or_default().to_owned()
    };
    let head = json!([
        response.status().as_u16(),
        header("content-type"),
        header("x-abeds-mode")
    ]);
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    const TIME: &str = "\"execution_time_ms\":";
    let body = match body.split_once(TIME) {
        Some((before, after)) => format!(
            "{before}{TIME}0{}",
            after.trim_start_matches(|c: char| c.is_ascii_digit())
        ),
        None => body,
    };
    (head, body)
}

#[laravel::test(app = app)]
async fn partners_read_what_the_go_service_sends() -> Result<()> {
    let plain = api(setup().await?, PartnerImages::default()).rest();
    let naming = api(setup().await?, our_images()).rest();
    let compare = async |case: Case| {
        let router = if case.links { &naming } else { &plain };
        let (head, body) = get(router, &case.key, &case.target).await;
        let expected = json!([case.status, case.content_type, case.mode]);
        let mut found = golden::differences(&expected, &head);
        // Byte by byte: the order of the fields and the spelling of numbers are the contract's.
        if !case.digest.is_empty() {
            if case.digest != hex::encode(Sha256::digest(&body)) {
                found.push("another body than the recorded digest".to_owned());
            }
        } else if case.body != body {
            let parsed = |text: &str| serde_json::from_str(text).unwrap_or(Value::from(text));
            found.extend(golden::differences(&parsed(&case.body), &parsed(&body)));
            found.push("the bytes differ".to_owned());
        }
        let label = |difference| format!("{} of {}: {difference}", case.target, case.key);
        found.into_iter().map(label).collect::<Vec<_>>()
    };
    let cases = golden::lines::<Case>("../content/http.jsonl.gz");
    let found: Vec<_> = stream::iter(cases).map(compare).buffered(6).concat().await;
    golden::assert_none(&found);
    Ok(())
}

#[derive(Deserialize)]
struct Call {
    method: String,
    key: String,
    #[serde(default)]
    links: bool,
    /// The message in hexadecimal, as is the answer.
    request: String,
    code: i32,
    message: String,
    #[serde(default)]
    answer: String,
}

#[laravel::test(app = app)]
async fn grpc_answers_the_same() -> Result<()> {
    let plain = Routes::from(api(setup().await?, PartnerImages::default()).grpc());
    let naming = Routes::from(api(setup().await?, our_images()).grpc());
    let mut found = Vec::new();
    for call in golden::lines::<Call>("../content/grpc.jsonl.gz") {
        let routes = if call.links { &naming } else { &plain };
        let differences = match &*call.method {
            "ContentService/ListProperties" => {
                differs::<pb::ListPropertiesRequest, pb::ListPropertiesResponse>(routes, &call).await
            }
            "ContentService/GetProperty" => differs::<pb::GetPropertyRequest, pb::PropertyDetail>(routes, &call).await,
            "ContentService/ListRooms" => differs::<pb::ListRoomsRequest, pb::ListRoomsResponse>(routes, &call).await,
            "ContentService/GetStats" => differs::<pb::GetStatsRequest, pb::Stats>(routes, &call).await,
            "GeographyService/ListRegions" => {
                differs::<pb::ListRegionsRequest, pb::ListRegionsResponse>(routes, &call).await
            }
            "GeographyService/GetRegion" => differs::<pb::GetRegionRequest, pb::RegionDetail>(routes, &call).await,
            "GeographyService/Autocomplete" => {
                differs::<pb::AutocompleteRequest, pb::AutocompleteResponse>(routes, &call).await
            }
            method => panic!("{method} is no method of these services"),
        };
        found.extend(differences.map(|difference| format!("{} {}: {difference}", call.method, call.request)));
    }
    golden::assert_none(&found);
    Ok(())
}

async fn differs<M, T>(routes: &Routes, call: &Call) -> Option<String>
where
    M: Message + Default + 'static,
    T: Message + Default + PartialEq + std::fmt::Debug + Timed + 'static,
{
    let mut request = Request::new(M::decode(&*hex::decode(&call.request).unwrap()).unwrap());
    let metadata = request.metadata_mut();
    metadata.insert("authorization", signed(&call.key).parse().unwrap());
    let mut client = Grpc::new(routes.clone()).max_decoding_message_size(usize::MAX);
    client.ready().await.unwrap();
    let path: PathAndQuery = format!("/abeds.v1.{}", call.method).parse().unwrap();
    let answer = client.unary(request, path, ProstCodec::<M, T>::default()).await;

    let status = answer.as_ref().err().cloned().unwrap_or(Status::ok(""));
    if (status.code() as i32, status.message()) != (call.code, &*call.message) {
        return Some(format!("{status:?}, and Go {} {}", call.code, call.message));
    }
    let mut answer = answer.ok()?.into_inner();
    answer.without_time();
    let expected = T::decode(&*hex::decode(&call.answer).unwrap()).unwrap();
    (answer != expected).then(|| format!("\n{answer:?}\nand Go\n{expected:?}"))
}

/// An answer that can say how long it took.
trait Timed {
    fn without_time(&mut self) {}
}

impl Timed for pb::PropertyDetail {
    fn without_time(&mut self) {
        self.execution_time_ms = 0;
    }
}
impl Timed for pb::ListPropertiesResponse {}
impl Timed for pb::ListRoomsResponse {}
impl Timed for pb::Stats {}
impl Timed for pb::ListRegionsResponse {}
impl Timed for pb::RegionDetail {}
impl Timed for pb::AutocompleteResponse {}

#[laravel::test(app = without_a_database)]
async fn an_outage_is_told_as_one() -> Result<()> {
    let router = api(Setup::default(), PartnerImages::default()).rest();
    let down = "{\"db\":\"down\",\"service\":\"abeds-partner-api\",\"status\":\"degraded\",\"version\":\"1.0.0\"}\n";
    let (head, body) = get(&router, "", "/health").await;
    assert_eq!((&head[0], &*body), (&json!(503), down));

    for (target, step) in [
        ("/client/v1/content/properties", "property list failed"),
        ("/client/v1/content/properties/1", "property lookup failed"),
        ("/client/v1/geography/regions", "region list failed"),
        ("/client/v1/geography/regions/1", "region lookup failed"),
        ("/client/v1/geography/autocomplete?q=dubai", "autocomplete failed"),
        ("/client/v1/stats", "stats query failed"),
        ("/client/v1/fx-rates", "exchange rates are unavailable"),
    ] {
        let (head, body) = get(&router, "key-free", target).await;
        let error: Value = serde_json::from_str(&body).unwrap();
        let message = format!("{step}; check the server logs for details");
        assert_eq!(
            (&head[0], &error["error"]["code"]),
            (&json!(500), &json!("internal")),
            "{target}"
        );
        assert_eq!(error["error"]["message"], message, "{target}");
    }
    Ok(())
}
