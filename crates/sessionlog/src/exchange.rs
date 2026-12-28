//! One supplier call in the log: its request and its answer, tied by an exchange id.
//!
//! The caller passes the bytes as they go over the wire and goes on using them: decoding and
//! redaction change copies only.

use std::error::Error;
use std::io::Read as _;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use flate2::read::{DeflateDecoder, MultiGzDecoder};
use http::header::{CONTENT_ENCODING, CONTENT_TYPE};
use http::{HeaderMap, StatusCode, request, response};
use serde_json::json;

use crate::{Entry, EntryKind, Meta, Recorder, redact};

/// The supplier a client speaks to, and the account it uses there.
#[derive(Clone, Debug)]
pub struct SupplierAccount {
    pub supplier: String,
    /// `None` for the supplier's main account.
    pub account: Option<String>,
}

/// One supplier call: the request is recorded when it starts, and the answer or the failure when it
/// ends. Both carry the same exchange id, because identical calls run at the same time.
///
/// Recording the request first means that a call that never comes back still shows what was sent.
pub struct Exchange {
    recorder: Recorder,
    account: SupplierAccount,
    name: String,
    method: String,
    url: String,
    id: String,
    started: Instant,
}

impl Exchange {
    /// Records the request. Call it right before sending: the duration counts from here.
    pub async fn start(recorder: Recorder, account: SupplierAccount, request: &request::Parts, body: &[u8]) -> Self {
        let exchange = Self {
            recorder,
            account,
            name: label(operation_name(request), body),
            method: request.method.to_string(),
            url: redact::url(&request.uri.to_string()).into_owned(),
            id: next_id(),
            started: Instant::now(),
        };

        let mut meta = exchange.meta();
        meta.insert("request_headers".to_owned(), redact::headers(&request.headers));
        let content_type = text(&request.headers, CONTENT_TYPE);
        let mut entry = Entry::new(EntryKind::SupplierRequest, &exchange.name, meta)
            .with_body(redact::body(body, content_type).into_owned(), content_type);
        entry.size = body.len();
        exchange.record(entry).await;
        exchange
    }

    /// `body` as it came over the wire. `error` when it broke off, with what had arrived until
    /// then.
    ///
    /// The log keeps the decoded text, and its size is the decoded one. A body that cannot be
    /// decoded is kept as it came.
    pub async fn answered(self, response: &response::Parts, body: &[u8], error: Option<&(dyn Error + Sync)>) {
        let mut meta = self.meta();
        meta.insert("response_headers".to_owned(), redact::headers(&response.headers));
        if let Some(error) = error {
            meta.insert("error".to_owned(), error.to_string().into());
        }

        let decoded = decode(body, text(&response.headers, CONTENT_ENCODING));
        let body = decoded.as_deref().unwrap_or(body);
        let content_type = text(&response.headers, CONTENT_TYPE);
        let mut entry = Entry::new(EntryKind::SupplierResponse, &self.name, meta)
            .with_body(redact::body(body, content_type).into_owned(), content_type);
        entry.size = body.len();
        self.finish(entry, response.status).await;
    }

    /// The call ended without an answer. The entry has no status, which is what tells it from an
    /// answer that reports an error.
    pub async fn failed(self, error: &(dyn Error + Sync)) {
        let mut meta = self.meta();
        // Like the Go service, whose failures leave the method to the request's entry.
        meta.remove("method");
        meta.insert("error".to_owned(), error.to_string().into());
        let mut entry = Entry::new(EntryKind::SupplierResponse, &self.name, meta);
        entry.duration_ms = self.elapsed();
        self.record(entry).await;
    }

    async fn finish(&self, mut entry: Entry, status: StatusCode) {
        entry.status = status.as_u16();
        entry.duration_ms = self.elapsed();
        self.record(entry).await;
    }

    async fn record(&self, mut entry: Entry) {
        entry.supplier.clone_from(&self.account.supplier);
        self.recorder.record(entry).await;
    }

    fn elapsed(&self) -> i64 {
        self.started.elapsed().as_millis().try_into().unwrap_or(i64::MAX)
    }

    fn meta(&self) -> Meta {
        let mut meta = Meta::from_iter([
            ("method".to_owned(), json!(self.method)),
            ("url".to_owned(), json!(self.url)),
            ("exchange".to_owned(), json!(self.id)),
        ]);
        if let Some(account) = &self.account.account {
            meta.insert("supplier_account".to_owned(), json!(account));
        }
        meta
    }
}

/// The SOAP action's last part ("HotelAvail"), or method and path ("POST /v3/itineraries").
#[must_use]
pub fn operation_name(request: &request::Parts) -> String {
    let action = text(&request.headers, "soapaction").trim().trim_matches('"');
    if action.is_empty() {
        return format!("{} {}", request.method, request.uri.path());
    }
    match action.rsplit_once(['/', '#']) {
        Some((_, name)) if !name.is_empty() => name.to_owned(),
        _ => action.to_owned(),
    }
}

/// Marks a call that cancels nothing, or not everything, although its operation is a cancellation.
///
/// Juniper asks for the fees with the operation that cancels, and HyperGuest simulates one with the
/// same path. Without the mark the log would read as if the booking had been cancelled.
fn label(name: String, body: &[u8]) -> String {
    let contains = |part: &str| find(body, part).is_some();
    if contains(r#"OnlyCancellationFees="true""#) {
        name + " (fees only)"
    } else if contains(r#""simulation":true"#) {
        name + " (simulation)"
    } else if names_a_room(body) {
        name + " (room)"
    } else {
        name
    }
}

/// iOL names the room when it cancels one, and leaves the value empty or out for the whole booking.
fn names_a_room(body: &[u8]) -> bool {
    const KEY: &str = r#""subResNo":""#;
    find(body, KEY)
        .and_then(|start| body.get(start + KEY.len()))
        .is_some_and(|next| *next != b'"')
}

fn find(body: &[u8], part: &str) -> Option<usize> {
    body.windows(part.len()).position(|window| window == part.as_bytes())
}

/// `None` when the body is not encoded, or cannot be decoded: it is kept as it came.
fn decode(body: &[u8], encoding: &str) -> Option<Vec<u8>> {
    let mut decoded = Vec::new();
    match encoding.trim().to_ascii_lowercase().as_str() {
        "gzip" => MultiGzDecoder::new(body).read_to_end(&mut decoded),
        "deflate" => DeflateDecoder::new(body).read_to_end(&mut decoded),
        _ => return None,
    }
    .ok()?;
    Some(decoded)
}

fn text(headers: &HeaderMap, name: impl http::header::AsHeaderName) -> &str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

/// Unique across processes, because a session can go on after a deployment.
fn next_id() -> String {
    static PROCESS: LazyLock<String> = LazyLock::new(|| hex::encode(rand::random::<[u8; 4]>()));
    static CALLS: AtomicU64 = AtomicU64::new(1);

    let mut call = CALLS.fetch_add(1, Ordering::Relaxed);
    let mut digits = Vec::new();
    while call > 0 {
        digits.push(char::from_digit((call % 36) as u32, 36).expect("a remainder of 36 is a digit"));
        call /= 36;
    }
    format!("{}-{}", *PROCESS, digits.iter().rev().collect::<String>())
}
