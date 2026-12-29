//! `POST /client/v1/oauth/token`: a partner gives the key and the secret and gets a short-lived access token, the client
//! credentials grant of OAuth 2.0 (RFC 6749, 4.4). Signed requests need nothing of this.
//!
//! ```text
//! a form with the grant -> the credentials, by HTTP Basic or in the form -> too many failures? -> key and secret -> token
//! ```
//!
//! The answers have the form of that standard, which the libraries of partners read, and not the envelope of the rest of
//! the API. The body is a secret and the answer a credential: neither is ever in the session log or in the server's own.
//! A web page may not call this, because it would have to carry the secret: see [`gateway`](super::gateway).

use std::sync::Arc;

use abeds_auth::throttle::{SignInRefused, Throttle};
use abeds_auth::{Client, Clients, Secret, partner};
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, PRAGMA, RETRY_AFTER, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use jiff::Timestamp;
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use tokio::time::timeout;

use super::guard::{SignedInAs, mode_of};
use super::input::{BODY_TIME, Query, form_decode};
use super::output::answer;

pub const PATH: &str = "/client/v1/oauth/token";
const MAX_BODY: usize = 8 << 10;
const FORM: &str = "application/x-www-form-urlencoded";
/// The scheme that is used here. Every 401 has to name it.
const CHALLENGE: HeaderValue = HeaderValue::from_static("Basic realm=\"ArabiaBeds Partner API\"");
/// How many counts of failures one address has.
const SLOTS: u8 = 64;

/// Where a request comes from, as the server that stands in front of the router knows it. Failures are counted by it.
#[derive(Clone, Debug)]
pub struct CallerNetwork(pub String);

struct Desk {
    clients: Arc<Clients>,
    failures: Throttle,
    /// Keeps the slots from being known outside.
    salt: [u8; 16],
}

pub fn routes(clients: &Arc<Clients>) -> Router {
    let desk = Desk {
        clients: clients.clone(),
        failures: Throttle::default(),
        salt: rand::random(),
    };
    Router::new().route(PATH, post(issue)).with_state(Arc::new(desk))
}

/// A refusal as RFC 6749 (5.2) wants it.
#[derive(Debug, Serialize)]
struct Refused {
    #[serde(skip)]
    status: StatusCode,
    error: &'static str,
    #[serde(rename = "error_description")]
    description: String,
    #[serde(skip)]
    retry_after: Option<i64>,
}

impl Refused {
    fn new(status: StatusCode, error: &'static str, description: impl Into<String>) -> Self {
        Self {
            status,
            error,
            description: description.into(),
            retry_after: None,
        }
    }

    fn request(description: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", description)
    }

    fn client(description: &str) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "invalid_client", description)
    }

    fn unavailable(description: &str) -> Self {
        let status = StatusCode::SERVICE_UNAVAILABLE;
        Self::new(status, "temporarily_unavailable", description)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let mut response = answer(self.status, &self);
        if self.status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(WWW_AUTHENTICATE, CHALLENGE);
        }
        if let Some(seconds) = self.retry_after {
            response.headers_mut().insert(RETRY_AFTER, seconds.into());
        }
        response
    }
}

#[derive(Serialize)]
struct Token {
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
}

async fn issue(State(desk): State<Arc<Desk>>, network: Option<Extension<CallerNetwork>>, request: Request) -> Response {
    let network = network.map_or_else(String::new, |Extension(network)| network.0);
    let mut response = match desk.token(&network, request).await {
        Ok((client, token)) => {
            let mut response = answer(StatusCode::OK, &token);
            response.headers_mut().extend([mode_of(client.mode)]);
            response
                .extensions_mut()
                .insert(SignedInAs(format!("partner:{}", client.key)));
            response
        }
        Err(refused) => refused.into_response(),
    };
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(PRAGMA, HeaderValue::from_static("no-cache"));
    response
}

impl Desk {
    async fn token(&self, network: &str, request: Request) -> Result<(Arc<Client>, Token), Refused> {
        let Some(signer) = self.clients.signer() else {
            let message = "access tokens are not available on this server; sign requests with HMAC instead";
            return Err(Refused::unavailable(message));
        };
        let (head, body) = request.into_parts();
        let form = read_form(head.uri.query(), &head.headers, body).await?;
        let credentials = Credentials::read(&head.headers, &form)?;

        let now = Timestamp::now();
        let count = self.count_of(network, &credentials.pairs[0].0);
        if let Err(SignInRefused::Throttled { retry_after }) = self.failures.check(&count, now) {
            tracing::warn!(network, retry_after, "a request for an access token has to wait");
            let message = format!("too many failed requests for this client; try again in {retry_after} seconds");
            let refused = Refused::new(StatusCode::TOO_MANY_REQUESTS, "temporarily_unavailable", message);
            return Err(Refused {
                retry_after: Some(retry_after),
                ..refused
            });
        }
        let found = credentials.pairs.iter().find_map(|(key, secret)| {
            let (client, until) = partner::with_secret(&self.clients, key, secret, now)?;
            Some((client, secret, until))
        });
        let Some((client, secret, until)) = found else {
            return Err(self.refuse(network, &count, &credentials, now));
        };
        self.failures.succeeded(&count);

        let issued = signer.issue(&client.key, secret, now, until);
        let (key, method) = (&client.key, credentials.method);
        tracing::info!(key, method, "an access token was issued");
        let token = Token {
            access_token: issued.token,
            token_type: "Bearer",
            expires_in: issued.seconds,
        };
        Ok((client, token))
    }

    /// Where no partner's key is loaded this one may be good, so it is not counted as a failure.
    fn refuse(&self, network: &str, count: &str, credentials: &Credentials, now: Timestamp) -> Refused {
        if !self.clients.has_partner() {
            let message = "the Partner API is not available on this server right now; try again later";
            return Refused::unavailable(message);
        }
        self.failures.failed(count, now);
        // Whoever mixed the two up has sent the secret as the key, so only a key of ours is named.
        let keys = credentials.pairs.iter().map(|(key, _)| key.as_str());
        let key = keys.into_iter().find(|key| self.clients.find(key).is_some());
        let method = credentials.method;
        tracing::warn!(
            network,
            method,
            key = key.unwrap_or("unknown"),
            "no access token was issued"
        );
        Refused::client("unknown client or wrong secret")
    }

    /// What a failure is counted under: the address, and one of its slots that the key falls into.
    ///
    /// By key, so that the wrong secret of a partner's test system does not lock out their live one at the same address. By
    /// slot, so that guessed keys cannot fill the memory. A key that exists is treated like any other: a count of its own
    /// would tell which do.
    fn count_of(&self, network: &str, key: &str) -> String {
        let digest = Sha256::new().chain_update(self.salt).chain_update(key).finalize();
        format!("{network}|{}", digest[0] % SLOTS)
    }
}

/// Reads the form and refuses what the standard does not allow, up to the grant itself. A parameter we do not know is
/// skipped, and one without a value counts as not sent.
async fn read_form(query: Option<&str>, headers: &HeaderMap, body: Body) -> Result<Query, Refused> {
    let query = Query::parse(query);
    if query.get("client_id").or(query.get("client_secret")).is_some() {
        let message = "credentials must not be sent in the URL; use HTTP Basic or the form body";
        return Err(Refused::request(message));
    }
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok());
    let is_form = content_type.is_some_and(|value| {
        let mut parts = value.split(';').map(str::trim);
        let is_form = parts.next().is_some_and(|name| name.eq_ignore_ascii_case(FORM));
        is_form && parts.all(|parameter| parameter.is_empty() || parameter.contains('='))
    });
    if !is_form {
        return Err(Refused::request("the body must be application/x-www-form-urlencoded"));
    }
    let body = match timeout(BODY_TIME, Limited::new(body, MAX_BODY).collect()).await {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(error)) if error.is::<LengthLimitError>() => {
            return Err(Refused::request("the body is larger than 8 KiB"));
        }
        _ => return Err(Refused::request("the body could not be read")),
    };
    let form = Query::parse_strictly(&String::from_utf8_lossy(&body));
    let form = form.ok_or_else(|| Refused::request("the body is not a valid form"))?;
    if form.has_repeated() {
        return Err(Refused::request("a parameter is sent more than once"));
    }
    match form.text("grant_type") {
        "client_credentials" => {}
        "" => {
            let message = "grant_type is required and must be client_credentials";
            return Err(Refused::request(message));
        }
        _ => {
            let message = "grant_type must be client_credentials";
            return Err(Refused::new(StatusCode::BAD_REQUEST, "unsupported_grant_type", message));
        }
    }
    if !form.text("scope").is_empty() {
        let message = "scopes are not supported; a token can do what its api key can do";
        return Err(Refused::new(StatusCode::BAD_REQUEST, "invalid_scope", message));
    }
    Ok(form)
}

/// The key and the secret of a request, in every way they can be read. There is at least one.
struct Credentials {
    pairs: Vec<(String, Secret)>,
    /// How they were sent, for the log.
    method: &'static str,
}

impl Credentials {
    /// By HTTP Basic or in the form, never both.
    ///
    /// The standard has the two escaped like a form before Basic encodes them, and many clients do not do that. So both
    /// ways are tried: as they were sent, then unescaped when that is something else.
    fn read(headers: &HeaderMap, form: &Query) -> Result<Self, Refused> {
        let (body_key, body_secret) = (form.text("client_id"), form.text("client_secret"));
        let header = headers.get(AUTHORIZATION).filter(|header| !header.is_empty());
        let Some(header) = header else {
            if body_key.is_empty() || body_secret.is_empty() {
                let message =
                    "send the api key and secret with HTTP Basic, or as client_id and client_secret in the body";
                return Err(Refused::client(message));
            }
            return Ok(Self {
                pairs: vec![(body_key.to_owned(), Secret::new(body_secret))],
                method: "body",
            });
        };
        let (key, secret) = basic(header).ok_or_else(|| {
            Refused::client("the Authorization header must be HTTP Basic with the api key and secret")
        })?;
        let mut pairs = vec![(key.clone(), Secret::new(&*secret))];
        if let (Some(plain_key), Some(plain_secret)) = (form_decode(&key), form_decode(&secret))
            && (&plain_key, &plain_secret) != (&key, &secret)
        {
            pairs.push((plain_key, Secret::new(plain_secret)));
        }
        if !body_secret.is_empty() {
            let message = "send the credentials once: with HTTP Basic or in the body, not both";
            return Err(Refused::request(message));
        }
        if !body_key.is_empty() && body_key != key && form_decode(&key).as_deref() != Some(body_key) {
            let message = "client_id in the body is not the one in the Authorization header";
            return Err(Refused::request(message));
        }
        Ok(Self { pairs, method: "basic" })
    }
}

/// The two halves of an HTTP Basic value, when neither is empty.
fn basic(header: &HeaderValue) -> Option<(String, String)> {
    let (scheme, value) = header.to_str().ok()?.split_once(' ')?;
    let pair = String::from_utf8(STANDARD.decode(value).ok()?).ok()?;
    let (key, secret) = pair.split_once(':')?;
    let is_whole = scheme.eq_ignore_ascii_case("Basic") && !key.is_empty() && !secret.is_empty();
    is_whole.then(|| (key.to_owned(), secret.to_owned()))
}
