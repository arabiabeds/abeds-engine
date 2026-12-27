//! Raw requests over a real connection, answered like the Go service answers them:
//! `parity/goldens/v1/http_behaviour.jsonl`.
//!
//! The endpoints here are stand-ins. What is compared is everything around them: which path meets
//! which endpoint, sign-in, headers, refusals, the reading of a body, compression.

use std::io::Read as _;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::portal::Portal;
use abeds_auth::session::SessionKey;
use abeds_auth::{Client, Clients, Mode, Module, Modules, Secret};
use abeds_foundation::error::ApiError;
use abeds_partner_api::rest::gateway;
use abeds_partner_api::rest::guard::{Caller, Guard};
use abeds_partner_api::rest::input::{Query, read_body, read_json};
use abeds_partner_api::rest::output::{Failure, answer};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, RawQuery};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post, put};
use flate2::read::GzDecoder;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest as _, Sha512};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

const GOLDEN: &str = include_str!("../../../parity/goldens/v1/http_behaviour.jsonl");

/// What stays different on purpose: the status given here, and the reason.
const DIFFERENT: [(&str, u16, &str); 7] = [
    ("bad_request_line", 400, "refused by the HTTP library, without a text"),
    ("bad_header", 400, "refused by the HTTP library, without a text"),
    ("unknown_transfer_encoding", 400, "Go answers 501"),
    (
        "header_too_large",
        431,
        "the HTTP library takes 400 KB of headers, Go 1 MB",
    ),
    ("both_lengths", 400, "the connection is ended too, which is safer"),
    (
        "path_bad_utf8",
        404,
        "the replacement character is written out and not escaped",
    ),
    (
        "body_unknown_field",
        200,
        "a stand-in: Go answers 201 to the first subscription",
    ),
];
/// Searches are compared on their own.
const SEARCHES: [&str; 2] = ["gzip_stream", "gzip_search"];

#[tokio::test]
async fn odd_requests_are_answered_like_in_go() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, gateway::serve(routes(), false)).await });

    let mut differences = Vec::new();
    let mut compared = 0;
    for line in GOLDEN.lines() {
        let case: Value = serde_json::from_str(line).unwrap();
        let name = case["name"].as_str().unwrap();
        if SEARCHES.contains(&name) {
            continue;
        }
        let mut stream = TcpStream::connect(address).await.unwrap();
        // The server may stop reading a body it refuses, so a failed write is no failure here.
        let _ = stream.write_all(&request(&case)).await;
        let mut raw = Vec::new();
        let reading = read_answer(
            &mut stream,
            &mut raw,
            case["request"].as_str().unwrap().starts_with("HEAD"),
        );
        tokio::time::timeout(Duration::from_secs(5), reading).await.expect(name);

        if let Some((_, status, reason)) = DIFFERENT.iter().find(|(different, ..)| *different == name) {
            assert_eq!(received(&raw).0, *status, "{name}: {reason}");
            continue;
        }
        compared += 1;
        let (go, rust) = (expected(&case), received(&raw));
        if go != rust {
            differences.push(format!("{name}\n    go   {go:?}\n    rust {rust:?}"));
        }
    }
    assert!(compared > 80);
    let count = differences.len();
    assert!(count == 0, "{count} of {compared} differ:\n{}", differences.join("\n"));
}

/// The status, the headers by lower-case name in order, and the plain body.
type Seen = (u16, Vec<(String, String)>, String);

fn expected(case: &Value) -> Seen {
    let (status, headers) = head(case["head"].as_str().unwrap());
    seen(status, headers, case["body"].as_str().unwrap().to_owned())
}

fn received(raw: &[u8]) -> Seen {
    let end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a whole head");
    let (status, headers) = head(std::str::from_utf8(&raw[..end]).unwrap());
    let mut body = raw[end + 4..].to_vec();
    if headers.contains(&("content-encoding".to_owned(), "gzip".to_owned())) && !body.is_empty() {
        let mut plain = Vec::new();
        GzDecoder::new(&body[..]).read_to_end(&mut plain).unwrap();
        body = plain;
    }
    seen(status, headers, String::from_utf8(body).unwrap())
}

fn head(text: &str) -> (u16, Vec<(String, String)>) {
    let mut lines = text.lines();
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers = lines.map(|line| {
        let (name, value) = line.split_once(": ").unwrap();
        (name.to_lowercase(), value.to_owned())
    });
    (status, headers.collect())
}

fn seen(status: u16, mut headers: Vec<(String, String)>, body: String) -> Seen {
    // Whether the end of a body is told by its length or by a last chunk, and how small another gzip
    // makes it, is nothing a client sees.
    let closes = headers.contains(&("connection".to_owned(), "close".to_owned())) && status == 400;
    let is_packed = headers.iter().any(|(name, _)| name == "content-encoding");
    let any_length = is_packed || closes || body.contains("not valid JSON");
    headers
        .retain(|(name, _)| name != "date" && name != "transfer-encoding" && !(name == "content-length" && any_length));
    // A session is made by the endpoints, which are stand-ins.
    headers.retain(|(name, _)| name != "x-abeds-session");
    headers.sort();
    // Go names its own types at the end of this message.
    let body = match body.split_once("is not valid JSON: ") {
        Some((before, _)) => before.to_owned(),
        None => body,
    };
    (status, headers, body)
}

async fn read_answer(stream: &mut TcpStream, raw: &mut Vec<u8>, is_head: bool) {
    let mut buffer = [0; 16 * 1024];
    loop {
        if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            let (status, headers) = head(std::str::from_utf8(&raw[..end]).unwrap());
            let length = headers.iter().find(|(name, _)| name == "content-length");
            let length = length.map_or(0, |(_, length)| length.parse::<usize>().unwrap());
            if is_head || status == 204 || raw.len() >= end + 4 + length {
                return;
            }
        }
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => raw.extend_from_slice(&buffer[..read]),
        }
    }
}

/// The recorded request as Go's recorder sends it: `\n` in the head stands for a line end, and a
/// missing length is filled in.
fn request(case: &Value) -> Vec<u8> {
    let raw = match case["request_hex"].as_str() {
        Some(hex) => hex::decode(hex).unwrap(),
        None => case["request"].as_str().unwrap().as_bytes().to_vec(),
    };
    let end = raw.windows(2).position(|window| window == b"\n\n").unwrap();
    let mut head = String::from_utf8(raw[..end].to_vec()).unwrap();
    let mut body = raw[end + 2..].to_vec();
    for (name, size) in [("{1MiB}", 1 << 20), ("{1MiB+1}", (1 << 20) + 1)] {
        if body == name.as_bytes() {
            body = vec![b' '; size];
        }
        head = head.replace(name, &" ".repeat(size));
    }
    for (mark, key, secret) in [
        ("{LIVE}", "live_key", "live_secret"),
        ("{TEST}", "test_key", "test_secret"),
    ] {
        head = head.replace(mark, &sign(key, secret));
    }
    let lower = head.to_lowercase();
    if !body.is_empty() && !lower.contains("content-length") && !lower.contains("transfer-encoding") {
        head.push_str(&format!("\nContent-Length: {}", body.len()));
    }
    let mut bytes = head.replace('\n', "\r\n").into_bytes();
    bytes.extend_from_slice(b"\r\n\r\n");
    bytes.extend_from_slice(&body);
    bytes
}

fn sign(key: &str, secret: &str) -> String {
    let now = Timestamp::now().as_second();
    let signature = hex::encode(Sha512::digest(format!("{key}{secret}{now}")));
    format!("ABEDS apikey={key},signature={signature},timestamp={now}")
}

fn client(key: &str, secret: &str, mode: Mode) -> Client {
    Client {
        key: key.to_owned(),
        secret: Secret::new(secret),
        mode,
        name: key.to_owned(),
        modules: Modules::default(),
        organization_id: 1,
    }
}

fn routes() -> Router {
    let guard = Arc::new(Guard {
        clients: Arc::new(Clients::new([
            client("live_key", "live_secret", Mode::Live),
            client("test_key", "test_secret", Mode::Test),
        ])),
        portal: Arc::new(Portal::new(SessionKey::new("a test secret"), false)),
    });
    let content = Some(Module::Content);
    let booking = Some(Module::Booking);
    let webhooks = Some(Module::Webhooks);
    Router::new()
        .route(
            "/client/v1/health",
            get(async || (StatusCode::SERVICE_UNAVAILABLE, recorded("health"))),
        )
        .route(
            "/client/v1/stats",
            guard.protect(None, get(async || recorded("gzip_small"))),
        )
        .route("/client/v1/content/properties", guard.protect(content, get(list)))
        .route(
            "/client/v1/content/properties/{id}",
            guard.protect(content, get(property)),
        )
        .route(
            "/client/v1/content/properties/{id}/rooms",
            guard.protect(content, get(property)),
        )
        .route(
            "/client/v1/search/by-property",
            guard.protect(Some(Module::Search), post(search)),
        )
        .route(
            "/client/v1/bookings/quote",
            guard.protect(booking, post(quote).get(broken)),
        )
        .route(
            "/client/v1/bookings",
            guard.protect(booking, get(async || "").post(async || "")),
        )
        .route(
            "/client/v1/bookings/{id}",
            guard.protect(booking, get(broken).put(async || "").delete(async || "")),
        )
        .route(
            "/client/v1/webhooks/subscription",
            guard.protect(webhooks, put(subscribe)),
        )
}

/// The body Go gave in the named case, or the health answer the recorder's `HEAD` leaves out.
fn recorded(name: &str) -> Response {
    let text = if name == "health" {
        let length = "{\"db\":\"down\",\"service\":\"\",\"status\":\"degraded\",\"version\":\"\"}\n".len();
        format!("{}\n", " ".repeat(82.max(length) - 1))
    } else {
        let mut cases = GOLDEN.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
        let case = cases.find(|case| case["name"] == name).unwrap();
        case["body"].as_str().unwrap().to_owned()
    };
    ([(header::CONTENT_TYPE, "application/json")], Body::from(text)).into_response()
}

async fn broken(_: Caller) -> Response {
    panic!("a handler that fails")
}

async fn list(RawQuery(raw): RawQuery) -> Response {
    let query = Query::parse(raw.as_deref());
    let (limit, offset) = (query.number("limit", 50), query.number("offset", 0));
    if offset > 10_000 {
        let message = "offset must not exceed 10000; use the cursor parameter to page further";
        return Failure::from(ApiError::invalid(message).with_field("offset")).into_response();
    }
    let page = |body: String| {
        body.replace(
            "\"limit\":50,\"offset\":0",
            &format!("\"limit\":{limit},\"offset\":{offset}"),
        )
    };
    let Value::String(body) = case_body("query_semicolon") else {
        unreachable!()
    };
    ([(header::CONTENT_TYPE, "application/json")], page(body)).into_response()
}

fn case_body(name: &str) -> Value {
    let mut cases = GOLDEN.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    cases.find(|case| case["name"] == name).unwrap()["body"].take()
}

async fn property(Path(id): Path<String>) -> Response {
    if id == "P1" {
        return recorded("gzip_star");
    }
    Failure::from(ApiError::not_found(format!("property {id} was not found"))).into_response()
}

async fn search(body: Body) -> Result<Response, Failure> {
    read_body(body).await?;
    Err(ApiError::invalid("request body is empty; send a JSON search request").into())
}

async fn quote(body: Body) -> Result<Response, Failure> {
    read_body(body).await?;
    unreachable!("the recorded quote is too large to be read")
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Subscription {
    url: String,
    events: Vec<String>,
}

/// Refuses what Go refuses while it reads, and gives every readable subscription Go's answer.
async fn subscribe(body: Body) -> Result<Response, Failure> {
    let subscription: Subscription = read_json(&read_body(body).await?)?;
    if subscription.url.is_empty() {
        return Err(ApiError::invalid("url is required").with_field("url").into());
    }
    let mut cases = GOLDEN.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    let is_answer = |case: &Value| {
        let body = case["body"].as_str().unwrap();
        match subscription.events.first() {
            Some(event) if event.contains('\u{fffd}') => body.contains("unknown event type"),
            Some(_) => body.contains("\"events\":[\"booking.created\"]"),
            None => {
                body.contains(&format!("\"url\":\"{}\",\"events\":[]", subscription.url)) && !body.contains("whsec")
            }
        }
    };
    let Some(case) = cases.find(is_answer) else {
        return Ok(answer(StatusCode::OK, &()));
    };
    let status = head(case["head"].as_str().unwrap()).0;
    let status = StatusCode::from_u16(status).unwrap();
    let body = case["body"].as_str().unwrap().to_owned();
    Ok((status, [(header::CONTENT_TYPE, "application/json")], body).into_response())
}
