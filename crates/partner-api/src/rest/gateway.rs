//! What surrounds every REST answer: the reading of the path, the headers, compression, the log.
//!
//! It stands in front of the router and not inside it, because it decides what the router sees. The
//! router matches escaped text, while the Go service matches resolved text: `/st%61ts` is `/stats`.
//! So the path is resolved and written again in one canonical form before it is routed.

use std::fmt::Write as _;
use std::io::Write as _;
use std::panic::AssertUnwindSafe;
use std::time::Instant;

use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::metrics;
use axum::body::{Body, HttpBody as _, to_bytes};
use axum::extract::{MatchedPath, Request};
use axum::http::header::{
    ACCEPT_ENCODING, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE, ALLOW, CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH,
    CONTENT_SECURITY_POLICY, CONTENT_TYPE, HOST, LOCATION, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, VARY,
    X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, Version};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse as _, Response};
use axum::{Extension, Router};
use flate2::Compression;
use flate2::write::GzEncoder;
use futures_util::FutureExt as _;
use tower::ServiceExt as _;

use super::guard::SignedInAs;
use super::input::percent_decode;
use super::oauth;
use super::output::Failure;

/// Below this a compressed body saves nothing worth its work.
const COMPRESS_FROM: u64 = 1024;
/// From here on compressing takes long enough to hold up the other requests of the thread.
const COMPRESS_ASIDE_FROM: usize = 64 * 1024;

const PORTAL_POLICY: HeaderValue = HeaderValue::from_static(
    "default-src 'self'; script-src 'self' https://static.cloudflareinsights.com https://challenges.cloudflare.com; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self'; connect-src 'self' \
     https://cloudflareinsights.com; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; object-src 'none'",
);

/// The path of the request with its escapes resolved, as an answer repeats it.
#[derive(Clone, Debug)]
pub(super) struct ResolvedPath(pub String);

/// Puts the gateway in front of `routes`. `https` says whether browsers reach the service that way.
pub fn serve(routes: Router, https: bool) -> Router {
    // The last one is for a known path with a wrong method, which v1 does not tell apart. Both come after the layer, so
    // that they answer without a route: whoever makes up methods would get a count for each of them.
    let routes = routes
        .layer(from_fn(with_route))
        .fallback(no_such_endpoint)
        .method_not_allowed_fallback(no_such_endpoint);
    Router::new().fallback(move |request: Request| handle(routes.clone(), https, request))
}

/// Says on the answer which route has made it, for the counting in [`handle`].
async fn with_route(route: Option<MatchedPath>, request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if let Some(route) = route {
        response.extensions_mut().insert(route);
    }
    response
}

async fn no_such_endpoint(method: Method, Extension(path): Extension<ResolvedPath>) -> Failure {
    ApiError::not_found(format!("no such endpoint: {method} {}", path.0)).into()
}

async fn handle(routes: Router, https: bool, request: Request) -> Response {
    if request.version() == Version::HTTP_11 && !request.headers().contains_key(HOST) {
        return bad_request("400 Bad Request: missing required Host header");
    }
    let Some(path) = percent_decode(request.uri().path()).map(|path| String::from_utf8_lossy(&path).into_owned())
    else {
        return bad_request("400 Bad Request");
    };

    let started = Instant::now();
    let method = request.method().clone();
    let compress = accepts_gzip(request.headers());
    // A web page of a partner may call all of it but the one address that takes the secret.
    let is_v1 = (path.starts_with("/client/v1/") || path.starts_with("/api/v1/")) && path != oauth::PATH;

    let mut response = if is_v1 && method == Method::OPTIONS {
        // A browser asks this before it sends a credential, so none is needed.
        StatusCode::NO_CONTENT.into_response()
    } else if let Some(clean) = clean_path(request.uri().path()) {
        moved_permanently(&method, &clean, request.uri().query())
    } else {
        without_panic(route(routes, request, &path)).await
    };
    add_headers(response.headers_mut(), &path, is_v1, https);
    if compress {
        response = compressed(response).await;
    }
    log(&method, &path, &response, started);
    let route = response.extensions_mut().remove::<MatchedPath>();
    let route = route.map_or_else(
        || "unmatched".to_owned(),
        |route| format!("{method} {}", route.as_str()),
    );
    metrics::request(&route, response.status().as_u16(), started.elapsed());
    response
}

async fn route(routes: Router, mut request: Request, path: &str) -> Response {
    let Some(uri) = canonical(request.uri()) else {
        return bad_request("400 Bad Request");
    };
    *request.uri_mut() = uri;
    request.extensions_mut().insert(ResolvedPath(path.to_owned()));
    let mut response = routes.oneshot(request).await.unwrap_or_else(|never| match never {});
    // The router adds it to a wrong method. v1 says that there is no such endpoint, and leaves it at that.
    response.headers_mut().remove(ALLOW);
    response
}

/// The answer, or a 500 when making it panicked. What the panic said goes to the log only: it can
/// carry paths, SQL and ids.
pub(super) async fn without_panic(answer: impl Future<Output = Response>) -> Response {
    AssertUnwindSafe(answer).catch_unwind().await.unwrap_or_else(|panic| {
        let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned());
        let text = text.or_else(|| panic.downcast_ref::<String>().cloned());
        tracing::error!(panic = text.as_deref().unwrap_or("not a text"), "a request panicked");
        Failure::from(ApiError::new(Code::Internal, "internal server error")).into_response()
    })
}

/// A request so broken that it gets a plain text and the end of its connection.
fn bad_request(text: &'static str) -> Response {
    let headers = [(CONTENT_TYPE, "text/plain; charset=utf-8"), (CONNECTION, "close")];
    (StatusCode::BAD_REQUEST, headers, text).into_response()
}

/// The path with every segment resolved and escaped again in the same way, so that two spellings of
/// one path meet the same route. An escaped slash stays part of its segment.
fn canonical(uri: &Uri) -> Option<Uri> {
    let mut target = String::with_capacity(uri.path().len());
    for (at, segment) in uri.path().split('/').enumerate() {
        if at > 0 {
            target.push('/');
        }
        for byte in String::from_utf8_lossy(&percent_decode(segment)?).bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                target.push(char::from(byte));
            } else {
                write!(target, "%{byte:02X}").expect("a String takes every write");
            }
        }
    }
    if let Some(query) = uri.query() {
        target.push('?');
        target.push_str(query);
    }
    target.parse().ok()
}

/// The path without empty, `.` and `..` segments, or `None` when it has none. An escaped dot is no
/// such segment.
fn clean_path(path: &str) -> Option<String> {
    let mut segments = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let mut clean = format!("/{}", segments.join("/"));
    if path.ends_with('/') && clean != "/" {
        clean.push('/');
    }
    (clean != path).then_some(clean)
}

/// Go's redirect to a cleaned path. The path is escaped once more on the way, so an escape in it
/// comes out doubled; a client that follows the redirect asks for what Go would have sent it to.
fn moved_permanently(method: &Method, path: &str, query: Option<&str>) -> Response {
    let mut location = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~$&+,/:;=@".contains(&byte) {
            location.push(char::from(byte));
        } else {
            write!(location, "%{byte:02X}").expect("a String takes every write");
        }
    }
    if let Some(query) = query.filter(|query| !query.is_empty()) {
        write!(location, "?{query}").expect("a String takes every write");
    }

    let mut response = StatusCode::MOVED_PERMANENTLY.into_response();
    if method == Method::GET || method == Method::HEAD {
        let href = location
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&#34;")
            .replace('\'', "&#39;");
        *response.body_mut() = Body::from(format!("<a href=\"{href}\">Moved Permanently</a>.\n\n"));
        let html = HeaderValue::from_static("text/html; charset=utf-8");
        response.headers_mut().insert(CONTENT_TYPE, html);
    }
    if let Ok(location) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(LOCATION, location);
    }
    response
}

fn add_headers(headers: &mut HeaderMap, path: &str, is_v1: bool, https: bool) {
    let mut set = |name: HeaderName, value: &'static str| headers.insert(name, HeaderValue::from_static(value));
    set(X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(REFERRER_POLICY, "strict-origin-when-cross-origin");
    set(X_FRAME_OPTIONS, "DENY");
    if https {
        set(STRICT_TRANSPORT_SECURITY, "max-age=31536000; includeSubDomains");
    }
    if is_v1 {
        set(ACCESS_CONTROL_ALLOW_ORIGIN, "*");
        set(ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, PUT, DELETE, OPTIONS");
        set(
            ACCESS_CONTROL_ALLOW_HEADERS,
            "Authorization, Content-Type, Accept, X-Requested-With, X-Abeds-Session",
        );
        set(ACCESS_CONTROL_EXPOSE_HEADERS, "X-Abeds-Mode, X-Abeds-Session");
        set(ACCESS_CONTROL_MAX_AGE, "600");
    }
    // The policy is for the portal's pages. The answers under `/client/` have always carried it too.
    if !path.starts_with("/api/") {
        headers.insert(CONTENT_SECURITY_POLICY, PORTAL_POLICY);
    }
    headers.append(VARY, HeaderValue::from_static("Accept-Encoding"));
}

/// Whether the first `Accept-Encoding` header names gzip. Its weight is ignored, `q=0` included.
fn accepts_gzip(headers: &HeaderMap) -> bool {
    let accepted = headers.get(ACCEPT_ENCODING).and_then(|value| value.to_str().ok());
    accepted.unwrap_or_default().split(',').any(|encoding| {
        let name = encoding.split(';').next().unwrap_or_default();
        name.trim().eq_ignore_ascii_case("gzip")
    })
}

/// Compresses a finished text answer. A stream passes through as it is: its events must reach the
/// client one by one.
async fn compressed(response: Response) -> Response {
    let is_large = response
        .body()
        .size_hint()
        .exact()
        .is_some_and(|size| size >= COMPRESS_FROM);
    let headers = response.headers();
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok());
    if !is_large || headers.contains_key(CONTENT_ENCODING) || !is_text(content_type.unwrap_or_default()) {
        return response;
    }

    let (mut head, body) = response.into_parts();
    // The size is known, so the body is in memory already and reading it cannot fail.
    let plain = to_bytes(body, usize::MAX).await.unwrap_or_default();
    let is_long = plain.len() >= COMPRESS_ASIDE_FROM;
    let gzip = move || {
        let mut encoder = GzEncoder::new(Vec::with_capacity(plain.len() / 4), Compression::default());
        encoder.write_all(&plain).and_then(|()| encoder.finish())
    };
    let packed = if is_long {
        tokio::task::spawn_blocking(gzip)
            .await
            .unwrap_or_else(|error| Err(error.into()))
    } else {
        gzip()
    };
    match packed {
        Ok(packed) => {
            head.headers.remove(CONTENT_LENGTH);
            head.headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            Response::from_parts(head, Body::from(packed))
        }
        Err(error) => {
            tracing::error!(%error, "an answer could not be compressed");
            Failure::from(ApiError::internal()).into_response()
        }
    }
}

fn is_text(content_type: &str) -> bool {
    let name = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    name == "application/json" || (name.starts_with("text/") && name != "text/event-stream")
}

fn log(method: &Method, path: &str, response: &Response, started: Instant) {
    let status = response.status().as_u16();
    let milliseconds = started.elapsed().as_millis();
    let caller = response.extensions().get::<SignedInAs>();
    let caller = caller.map_or("anonymous", |caller| caller.0.as_str());
    if status >= 500 {
        tracing::error!(%method, path, status, milliseconds, caller, "http");
    } else {
        tracing::info!(%method, path, status, milliseconds, caller, "http");
    }
}
