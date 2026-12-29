//! How partners sign in, held to what the Go service answers: see `parity/goldens/auth`. Needs the test database: see
//! `parity/test-db`.
//!
//! `reference.json.gz` is older than the access tokens. What it says about signed requests is frozen, with tokens and
//! without.

use std::collections::BTreeMap;
use std::fs::File;
use std::net::Ipv4Addr;

use abeds_auth::access_token::Signer;
use abeds_auth::client::Clients;
use abeds_auth::{Client, Refusal, Secret, partner};
use abeds_partner_api::pb::content_service_client::ContentServiceClient;
use abeds_partner_api::pb::search_service_client::SearchServiceClient;
use abeds_partner_api::pb::{GetStatsRequest, SearchRequest};
use app::services::partner_api::{Rest, listen};
use axum::body::Body;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::read::GzDecoder;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::http::Method;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha512};
use tonic::transport::Channel;
use tonic::{Code, Request as Call, Status};
use tower::ServiceExt as _;

const KEYS: &str = "abeds_live_pk_reference:abeds_live_sk_reference:live:Reference Live::7;\
                    abeds_test_pk_reference:abeds_test_sk_reference:test:Reference Test;\
                    abeds_live_pk_reference_content:abeds_live_sk_reference_content:live:Reference Content:content;\
                    abeds_test_pk_reference_issued:abeds_test_sk_reference_issued:test:Reference Issued";
const LIVE: (&str, &str) = ("abeds_live_pk_reference", "abeds_live_sk_reference");
const TEST: (&str, &str) = ("abeds_test_pk_reference", "abeds_test_sk_reference");
const CONTENT: (&str, &str) = ("abeds_live_pk_reference_content", "abeds_live_sk_reference_content");
const ISSUED: (&str, &str) = ("abeds_test_pk_reference_issued", "abeds_test_sk_reference_issued");
const TOKENS: &str = "/client/v1/oauth/token";
const GRANT: &str = "grant_type=client_credentials";

fn configure() -> ApplicationBuilder {
    app::testing::configure().with_envs([
        ("API_CLIENTS", ""),
        ("GRPC_PORT", "0"),
        ("PARTNER_OAUTH", "on"),
        ("PARTNER_TOKEN_SIGNING_KEY", "a made-up key that signs tokens in tests"),
        ("PARTNER_TOKEN_TTL", "1h"),
        ("SESSION_SECRET", "synthetic-session-secret"),
    ])
}

fn with_tokens() -> Application {
    configure().create()
}

fn without_tokens() -> Application {
    configure().with_env("PARTNER_OAUTH", "off").create()
}

/// Brings the keys of the recordings into the database, and starts.
async fn start() -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.organizations (id, slug, name) OVERRIDING SYSTEM VALUE
         VALUES (7, 'reference', 'Reference') ON CONFLICT DO NOTHING"
    )
    .statement()
    .await?;
    app::testing::store_partner_keys(KEYS).await?;
    app::prepare().await
}

fn golden<T: for<'de> Deserialize<'de>>(name: &str) -> T {
    let file = File::open(format!("parity/goldens/auth/{name}")).unwrap();
    serde_json::from_reader(GzDecoder::new(file)).unwrap()
}

/// Headers by name, without what differs from one request to the next.
type Headers = BTreeMap<String, Vec<String>>;

fn comparable(headers: impl IntoIterator<Item = (String, Vec<String>)>) -> Headers {
    let headers = headers
        .into_iter()
        .map(|(name, values)| (name.to_ascii_lowercase(), values));
    let mut headers: Headers = headers.collect();
    headers.remove("content-length");
    headers.remove("date");
    // Only this service has it.
    headers.remove("x-request-id");
    if let Some(session) = headers.get_mut("x-abeds-session") {
        *session = vec!["ses_N".to_owned()];
    }
    if let Some(wait) = headers.get_mut("retry-after") {
        *wait = vec!["N".to_owned()];
    }
    headers
}

fn ours(response: &TestResponse) -> Headers {
    let names = response.headers().keys();
    comparable(names.map(|name| {
        let values = response.headers().get_all(name).iter();
        let values = values.map(|value| value.to_str().unwrap().to_owned());
        (name.to_string(), values.collect())
    }))
}

/// A text without the clock, a token or a wait.
fn normal(text: &str) -> String {
    let rules = [
        (r"is -?\d+s away", "is Ns away"),
        (r#""skew_seconds":-?\d+"#, r#""skew_seconds":"N""#),
        (r#""server_unix_second":\d+"#, r#""server_unix_second":"N""#),
        (r#""access_token":"abeds_at_[^"]*""#, r#""access_token":"T""#),
        (r"try again in \d+ seconds", "try again in N seconds"),
    ];
    rules.iter().fold(text.to_owned(), |text, (pattern, with)| {
        Regex::new(pattern).unwrap().replace_all(&text, *with).into_owned()
    })
}

fn signature((key, secret): (&str, &str), at: &str) -> String {
    hex::encode(Sha512::digest(format!("{key}{secret}{at}")))
}

fn signed(scheme: &str, pair: (&str, &str), at: &str) -> String {
    let (key, signature) = (pair.0, signature(pair, at));
    format!("{scheme} apikey={key},signature={signature},timestamp={at}")
}

fn signed_now(pair: (&str, &str)) -> String {
    signed("ABEDS", pair, &Timestamp::now().as_second().to_string())
}

fn basic((key, secret): (&str, &str)) -> String {
    format!("Basic {}", STANDARD.encode(format!("{key}:{secret}")))
}

/// Every situation of the reference by its name, with the values that are sent.
fn situations() -> Vec<(&'static str, Vec<String>)> {
    let now = Timestamp::now().as_second();
    let at = |seconds: i64| (now + seconds).to_string();
    let stamp = &*at(0);
    let valid = signed("ABEDS", LIVE, stamp);
    let wrong = signed("ABEDS", (LIVE.0, "abeds_live_sk_wrong"), stamp);
    let hash = signature(LIVE, stamp);
    let one = |name, value: String| (name, vec![value]);
    vec![
        ("no header", vec![]),
        one("empty value", String::new()),
        one("only spaces", "   ".to_owned()),
        one("live key", valid.clone()),
        one("test key", signed("ABEDS", TEST, stamp)),
        one("one-module key", signed("ABEDS", CONTENT, stamp)),
        one("issued key", signed("ABEDS", ISSUED, stamp)),
        one("lower-case scheme", signed("abeds", LIVE, stamp)),
        one("upper-case signature", valid.replace(&hash, &hash.to_uppercase())),
        one("unknown extra field", format!("{valid},nonce=abc")),
        one(
            "zero-padded timestamp signed as sent",
            signed("ABEDS", LIVE, &format!("0{stamp}")),
        ),
        one("stale by an hour", signed("ABEDS", LIVE, &at(-3600))),
        one("an hour in the future", signed("ABEDS", LIVE, &at(3600))),
        one("timestamp is not a number", signed("ABEDS", LIVE, "now")),
        one(
            "missing signature",
            format!("ABEDS apikey={},timestamp={stamp}", LIVE.0),
        ),
        one("missing timestamp", format!("ABEDS apikey={},signature={hash}", LIVE.0)),
        one("missing key", format!("ABEDS signature={hash},timestamp={stamp}")),
        one("unknown key", signed("ABEDS", ("abeds_live_pk_nobody", LIVE.1), stamp)),
        one("wrong secret", wrong.clone()),
        one("scheme only", "ABEDS".to_owned()),
        one("fields without a scheme", valid.replacen("ABEDS ", "", 1)),
        one("EAN dialect", signed("EAN", LIVE, stamp)),
        one("Bearer with HMAC fields", signed("Bearer", LIVE, stamp)),
        one("Bearer scheme only", "Bearer".to_owned()),
        one("Bearer with nothing after it", "Bearer ".to_owned()),
        one(
            "Bearer Internal API token",
            "Bearer abeds_int_reference_not_a_real_token".to_owned(),
        ),
        one(
            "Bearer some other token",
            "Bearer eyJhbGciOiJIUzI1NiJ9.e30.reference".to_owned(),
        ),
        one("Bearer short prefix", "Bearer abeds_a".to_owned()),
        one("Basic with the real pair", basic(LIVE)),
        ("valid first, wrong second", vec![valid.clone(), wrong.clone()]),
        ("wrong first, valid second", vec![wrong, valid]),
        one("access token shape, malformed", "Bearer abeds_at_".to_owned()),
        one("access token shape, unsigned", "Bearer abeds_at_e30.AAAA".to_owned()),
        one(
            "access token shape, lower-case scheme",
            "bearer abeds_at_e30.AAAA".to_owned(),
        ),
    ]
}

#[derive(Deserialize)]
struct Reference {
    answers: Vec<Known>,
    rows: BTreeMap<String, usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Known {
    status: u16,
    headers: BTreeMap<String, Vec<String>>,
    body: String,
    grpc_code: String,
    grpc_message: String,
}

struct Partners {
    app: Application,
    content: ContentServiceClient<Channel>,
    search: SearchServiceClient<Channel>,
}

impl Partners {
    async fn open(app: Application) -> laravel::Result<Self> {
        start().await?;
        let grpc = listen(app.clone()).await?.unwrap();
        tokio::spawn(grpc.serving);
        let address = format!("http://{}", grpc.address);
        Ok(Self {
            app,
            content: ContentServiceClient::connect(address.clone()).await.unwrap(),
            search: SearchServiceClient::connect(address).await.unwrap(),
        })
    }

    async fn stats(&mut self, values: &[String]) -> Result<(), Status> {
        self.content.get_stats(call(GetStatsRequest {}, values)).await.map(drop)
    }

    async fn stream(&mut self, values: &[String]) -> Result<(), Status> {
        let answer = self
            .search
            .search_stream(call(SearchRequest::default(), values))
            .await?;
        answer.into_inner().message().await.map(drop)
    }

    /// The status, the headers and the body. A second value of one header only gets to the router itself.
    async fn rest(
        &self,
        method: &str,
        path: &str,
        values: &[String],
    ) -> laravel::Result<(u16, Option<Headers>, String)> {
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let body = if method == Method::POST { "{}" } else { "" };
        if let [_, _, ..] = values {
            let mut request = axum::http::Request::builder()
                .method(method)
                .uri(path)
                .header("host", "localhost");
            for value in values {
                request = request.header("authorization", value);
            }
            let request = request
                .header("content-type", "application/json")
                .body(Body::from(body));
            let router = self.app.resolve::<Rest>().await.0.clone();
            let answer = router.oneshot(request.unwrap()).await.unwrap();
            let status = answer.status().as_u16();
            let body = axum::body::to_bytes(answer.into_body(), 1 << 20).await.unwrap();
            return Ok((status, None, normal(&String::from_utf8_lossy(&body))));
        }
        let mut request = self.app.request(method, path).body(body);
        if !body.is_empty() {
            request = request.header("content-type", "application/json");
        }
        if let [value] = values {
            request = request.header("authorization", value);
        }
        let answer = request.await;
        Ok((answer.status().as_u16(), Some(ours(&answer)), normal(&answer.text())))
    }
}

fn call<Message>(message: Message, values: &[String]) -> Call<Message> {
    let mut call = Call::new(message);
    for value in values {
        call.metadata_mut().append("authorization", value.parse().unwrap());
    }
    call
}

/// Whether a call got past the check of its credentials.
fn is_let_in(answer: &Result<(), Status>) -> bool {
    let refusals = [Code::Unauthenticated, Code::PermissionDenied, Code::Unavailable];
    answer
        .as_ref()
        .err()
        .is_none_or(|status| !refusals.contains(&status.code()))
}

/// Sends every situation everywhere and names what is answered in another way than before there were tokens.
async fn compare(app: Application, takes_tokens: bool) -> laravel::Result<()> {
    let mut partners = Partners::open(app).await?;
    let reference: Reference = golden("reference.json.gz");
    let known = |row: &str| &reference.answers[reference.rows[row]];
    let mut differences = Vec::new();
    let mut compared = 0;

    let clients = partners.app.resolve::<Clients>().await;
    for (name, values) in situations() {
        let is_new = takes_tokens && name.starts_with("access token shape");

        for (row, answer) in [
            (format!("gRPC unary | {name}"), partners.stats(&values).await),
            (format!("gRPC stream | {name}"), partners.stream(&values).await),
        ] {
            let theirs = known(&row);
            let is_same = match &answer {
                _ if theirs.grpc_code == "NotFound" => is_let_in(&answer),
                Err(status) if is_new => {
                    let is_told = status
                        .message()
                        .starts_with("token_invalid: the access token is not valid; ");
                    status.code() == Code::Unauthenticated && is_told
                }
                Err(status) => {
                    format!("{:?}", status.code()) == theirs.grpc_code && status.message() == theirs.grpc_message
                }
                Ok(()) => false,
            };
            compared += 1;
            if !is_same {
                differences.push(format!(
                    "{row}: {answer:?}, not {} {}",
                    theirs.grpc_code, theirs.grpc_message
                ));
            }
        }

        let theirs = known(&format!("REST principal | {name}"));
        let header = values.first().map(String::as_str);
        let (status, body) = match partner::authenticate(&clients, header, Timestamp::now()) {
            Ok(client) => (200, principal(&client)),
            Err(Refusal::Denied(refused)) => (401, String::from_utf8(refused.to_body()).unwrap()),
            Err(other) => panic!("{other:?}"),
        };
        compared += 1;
        if !is_new && (status, normal(&body)) != (theirs.status, theirs.body.clone()) {
            differences.push(format!(
                "principal of {name}: {status} {body}, not {} {}",
                theirs.status, theirs.body
            ));
        }

        for place in [
            "GET /client/v1/fx-rates",
            "GET /api/v1/fx-rates",
            "POST /client/v1/search/by-location",
            "POST /client/v1/webhooks/simulate",
            "GET /internal/v1/suppliers",
        ] {
            let (method, path) = place.split_once(' ').unwrap();
            // The router alone does not have it.
            let is_internal = path.starts_with("/internal/");
            if values.len() > 1 && is_internal {
                continue;
            }
            let theirs = known(&format!("REST {place} | {name}"));
            let (status, headers, body) = partners.rest(method, path, &values).await?;
            compared += 1;
            if is_new && !is_internal {
                let challenge = headers.and_then(|headers| headers.get("www-authenticate").cloned());
                let is_told = body.contains(r#""reason":"token_invalid""#)
                    && challenge.is_some_and(|value| value == [r#"Bearer error="invalid_token""#]);
                if status != 401 || !is_told {
                    differences.push(format!("{place} | {name}: {status} {body}"));
                }
                continue;
            }
            let mut wanted = comparable(theirs.headers.clone());
            // The recorder had no exchange rates.
            let (status, body) = if theirs.status == 500 && status == 200 {
                wanted.insert("content-type".to_owned(), vec!["application/json".to_owned()]);
                (500, theirs.body.clone())
            } else {
                (status, body)
            };
            if (status, &body) != (theirs.status, &theirs.body) {
                let (code, text) = (theirs.status, &theirs.body);
                differences.push(format!("{place} | {name}: {status} {body}, not {code} {text}"));
            } else if !is_internal && headers.as_ref().is_some_and(|headers| *headers != wanted) {
                differences.push(format!("{place} | {name}: {headers:?}, not {wanted:?}"));
            }
        }
    }
    assert!(compared > 260, "only {compared} were compared");
    let count = differences.len();
    assert!(count == 0, "{count} of {compared} differ:\n{}", differences.join("\n"));
    Ok(())
}

/// Whom the Go service has seen, as its recorder writes them.
fn principal(client: &Client) -> String {
    let modules = client.modules.to_names();
    let principal = json!({
        "Kind": "partner", "ID": client.key, "Name": client.name, "Mode": client.mode, "Role": "", "Modules": modules,
        "OrganizationID": client.organization_id, "SelectedOrganizationID": 0, "IsPlatformOwner": false,
    });
    let order = [
        "Kind",
        "ID",
        "Name",
        "Mode",
        "Role",
        "Modules",
        "OrganizationID",
        "SelectedOrganizationID",
        "IsPlatformOwner",
    ];
    let fields = order.map(|name| format!("\"{name}\":{}", principal[name]));
    format!("{{{}}}\n", fields.join(","))
}

#[laravel::test(app = without_tokens)]
async fn signed_requests_are_answered_as_before(app: Application) -> laravel::Result<()> {
    compare(app, false).await
}

#[laravel::test(app = with_tokens)]
async fn tokens_change_nothing_for_signed_requests(app: Application) -> laravel::Result<()> {
    compare(app, true).await
}

#[derive(Deserialize)]
struct Exchanges {
    calls: Vec<Exchange>,
    /// One after the other from one address.
    row: Vec<Exchange>,
}

#[derive(Deserialize)]
struct Exchange {
    server: String,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
    status: u16,
    answer: String,
    answered: BTreeMap<String, Vec<String>>,
}

impl Exchange {
    async fn repeat(&self, app: &Application, address: Ipv4Addr) -> Option<String> {
        let method = Method::from_bytes(self.method.as_bytes()).unwrap();
        let mut request = app
            .request(method, &*self.path)
            .with_ip(address)
            .body(self.body.clone());
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let answer = request.await;
        let ours = (answer.status().as_u16(), normal(&answer.text()), ours(&answer));
        // A HEAD request has no body on the wire.
        let body = if self.method == "HEAD" { "" } else { &self.answer };
        let theirs = (self.status, body.to_owned(), comparable(self.answered.clone()));
        let Self {
            method,
            path,
            headers,
            body,
            ..
        } = self;
        (ours != theirs)
            .then(|| format!("{method} {path} {headers:?} {body:.150}\n  ours   {ours:?}\n  theirs {theirs:?}"))
    }
}

/// Repeats what was sent to one kind of server, each from an address of its own.
async fn repeat(app: Application, server: &str, least: usize) -> laravel::Result<()> {
    let Exchanges { calls, .. } = golden("oauth.json.gz");
    // The framework takes a slash at the end of any path away.
    let is_here = |call: &Exchange| call.server == server && !call.path.ends_with('/');
    let calls: Vec<Exchange> = calls.into_iter().filter(is_here).collect();
    assert!(calls.len() >= least, "only {} were recorded", calls.len());
    let mut differences = Vec::new();
    for (at, call) in (1..).zip(&calls) {
        differences.extend(call.repeat(&app, Ipv4Addr::new(203, 0, 113, at)).await);
    }
    assert!(
        differences.is_empty(),
        "{} differ:\n{}",
        differences.len(),
        differences.join("\n")
    );
    Ok(())
}

#[laravel::test(app = with_tokens)]
async fn a_token_is_given_and_refused_like_there(app: Application) -> laravel::Result<()> {
    start().await?;
    repeat(app, "on", 70).await
}

#[laravel::test(app = without_tokens)]
async fn tokens_can_be_switched_off(app: Application) -> laravel::Result<()> {
    start().await?;
    repeat(app, "off", 8).await
}

/// A key may be good that this server has not loaded, so its partner is not told that it is wrong.
#[laravel::test(app = with_tokens)]
async fn without_keys_nobody_is_told_that_theirs_is_wrong(app: Application) -> laravel::Result<()> {
    app::prepare().await?;
    repeat(app.clone(), "empty", 9).await?;

    let grpc = listen(app).await?.unwrap();
    tokio::spawn(grpc.serving);
    let mut content = ContentServiceClient::connect(format!("http://{}", grpc.address))
        .await
        .unwrap();
    let message =
        "the Partner API is not available on this server right now: no partner key is loaded; try again later";
    for value in [signed_now(LIVE), "Bearer abeds_at_e30.AAAA".to_owned()] {
        let refused = content.get_stats(call(GetStatsRequest {}, &[value])).await.unwrap_err();
        assert_eq!((refused.code(), refused.message()), (Code::Unavailable, message));
    }
    let refused = content.get_stats(GetStatsRequest {}).await.unwrap_err();
    assert_eq!(refused.code(), Code::Unauthenticated, "nothing was sent");
    Ok(())
}

/// Eight wrong secrets, and the caller waits, with the right one too. Somebody else does not, although all of them reach
/// us through the same proxy.
#[laravel::test(app = with_tokens)]
async fn guessing_a_secret_is_slow(app: Application) -> laravel::Result<()> {
    start().await?;
    let Exchanges { row, .. } = golden("oauth.json.gz");
    let mut differences = Vec::new();
    for call in &row {
        differences.extend(call.repeat(&app, Ipv4Addr::new(203, 0, 113, 1)).await);
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));

    let ask = |secret: &str, caller: &str| {
        let form = format!("{GRANT}&client_id={}&client_secret={secret}", LIVE.0);
        let request = app.post(TOKENS).with_ip(Ipv4Addr::new(10, 0, 1, 2)).body(form);
        let request = request.header("content-type", "application/x-www-form-urlencoded");
        request.header("x-forwarded-for", caller)
    };
    for _ in 0..8 {
        ask("wrong", "198.51.100.1").await.assert_status(401);
    }
    ask(LIVE.1, "198.51.100.1").await.assert_status(429);
    ask(LIVE.1, "198.51.100.2").await.assert_ok();
    // A success starts the count again.
    for secret in ["wrong"; 7]
        .into_iter()
        .chain([LIVE.1])
        .chain(["wrong"; 7])
        .chain([LIVE.1])
    {
        let status = if secret == LIVE.1 { 200 } else { 401 };
        ask(secret, "198.51.100.3").await.assert_status(status);
    }
    Ok(())
}

async fn token(app: &Application, pair: (&str, &str)) -> laravel::Result<String> {
    let answer = app.post(TOKENS).header("authorization", basic(pair)).body(GRANT);
    let answer = answer.header("content-type", "application/x-www-form-urlencoded").await;
    let answer: Value = serde_json::from_str(&answer.text())?;
    Ok(answer["access_token"].as_str().expect("a token").to_owned())
}

/// A token names the key and nothing it may do, so it opens what the key opens at that moment.
#[laravel::test(app = with_tokens)]
async fn a_token_is_as_good_as_its_key(app: Application) -> laravel::Result<()> {
    let mut partners = Partners::open(app.clone()).await?;
    let clients = app.resolve::<Clients>().await;
    let bearer = |token: &str| format!("Bearer {token}");

    for pair in [LIVE, TEST, CONTENT, ISSUED] {
        let token = bearer(&token(&app, pair).await?);
        for place in [
            "GET /client/v1/stats",
            "POST /client/v1/search/by-location",
            "POST /api/v1/webhooks/simulate",
        ] {
            let (method, path) = place.split_once(' ').unwrap();
            let with_token = partners.rest(method, path, std::slice::from_ref(&token)).await?;
            let with_signature = partners.rest(method, path, &[signed_now(pair)]).await?;
            assert_eq!(with_token.0, with_signature.0, "{place} {}", pair.0);
            assert_eq!(with_token.1, with_signature.1, "{place} {}", pair.0);
        }
        assert!(
            is_let_in(&partners.stats(std::slice::from_ref(&token)).await),
            "{}",
            pair.0
        );
        let refused = partners.stream(&[token]).await.unwrap_err().code();
        let is_limited = pair == CONTENT;
        assert_eq!(refused == Code::PermissionDenied, is_limited, "{}", pair.0);
    }

    let live = bearer(&token(&app, LIVE).await?);
    let ended = clients.signer().unwrap();
    let past = Timestamp::now() - SignedDuration::from_hours(2);
    let ended = bearer(&ended.issue(LIVE.0, &Secret::new(LIVE.1), past, None).token);
    let (status, _, body) = partners
        .rest("GET", "/client/v1/stats", std::slice::from_ref(&ended))
        .await?;
    assert_eq!(status, 401);
    assert!(body.contains(r#""reason":"token_expired""#), "{body}");
    let refused = partners.stats(&[ended]).await.unwrap_err();
    let message = "token_expired: the access token has expired; request a new one from POST /client/v1/oauth/token";
    assert_eq!((refused.code(), refused.message()), (Code::Unauthenticated, message));

    db::query!("UPDATE own_portal.api_credentials SET status = 'revoked' WHERE api_key = {LIVE.0}")
        .update()
        .await?;
    clients.reload().await?;
    assert_eq!(
        partners
            .rest("GET", "/client/v1/stats", std::slice::from_ref(&live))
            .await?
            .0,
        401
    );
    assert_eq!(partners.stats(&[live]).await.unwrap_err().code(), Code::Unauthenticated);
    Ok(())
}

fn with_no_key_of_its_own() -> Application {
    configure().with_env("PARTNER_TOKEN_SIGNING_KEY", "").create()
}

/// So the other service takes these tokens too, without another setting.
#[laravel::test(app = with_no_key_of_its_own)]
async fn the_key_of_the_tokens_follows_from_the_shared_one(app: Application) -> laravel::Result<()> {
    start().await?;
    let token = token(&app, LIVE).await?;
    let signer = Signer::new(&[7; 32], SignedDuration::from_hours(1)).unwrap();
    let clients = app.resolve::<Clients>().await;
    let client = signer.check(&clients, &token, Timestamp::now()).unwrap();
    assert_eq!(client.key, LIVE.0);
    Ok(())
}

fn with_a_short_key() -> Application {
    configure().with_env("PARTNER_TOKEN_SIGNING_KEY", "too short").create()
}

fn with_a_long_life() -> Application {
    configure().with_env("PARTNER_TOKEN_TTL", "25h").create()
}

fn with_an_unclear_switch() -> Application {
    configure().with_env("PARTNER_OAUTH", "maybe").create()
}

#[laravel::test(app = with_a_short_key)]
async fn a_key_that_can_be_guessed_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(
        error.contains("PARTNER_TOKEN_SIGNING_KEY") && !error.contains("too short"),
        "{error}"
    );
}

#[laravel::test(app = with_a_long_life)]
async fn tokens_that_live_for_days_stop_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("PARTNER_TOKEN_TTL"), "{error}");
}

#[laravel::test(app = with_an_unclear_switch)]
async fn an_unclear_switch_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("PARTNER_OAUTH"), "{error}");
}
