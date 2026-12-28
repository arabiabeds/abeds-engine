//! The partner API's check, for REST and gRPC. The two refuse the same requests with different
//! words, and in a different order.
//!
//! The API is frozen: the wording, the order of the checks and the `field` and `details` of each
//! refusal are part of it. What both share is the credential table, the signature and the time
//! window.
//!
//! ```text
//! REST   header there? -> any credential at all? -> envelope and fields -> timestamp -> signature
//! gRPC   envelope -> timestamp a number? -> fields -> timestamp fresh? -> signature
//! ```

use std::sync::Arc;

use abeds_foundation::error::{ApiError, Code};
use jiff::Timestamp;

use crate::Refusal;
use crate::client::{Client, Clients};
use crate::signature::{Claim, HeaderError, Scheme, TOLERANCE_SECONDS, is_fresh};

const BAD_CREDENTIALS: &str = "invalid api key or signature";

/// The REST check, for a request without a portal session. `header` is `None` or empty when the
/// request has no `Authorization`.
///
/// A request without credentials gets 401 even where the partner API is disabled. The portal calls
/// the same routes, and it sends a user whose session ended to the sign-in page on a 401 only.
pub fn authenticate(clients: &Clients, header: Option<&str>, now: Timestamp) -> Result<Arc<Client>, Refusal> {
    let header = header.filter(|header| !header.is_empty()).ok_or_else(|| {
        ApiError::unauthorized(
            "authentication required: send 'Authorization: ABEDS apikey=<key>,signature=<sha512 hex of \
             key+secret+timestamp>,timestamp=<unix_seconds>' or sign in to the operator portal",
        )
    })?;
    if clients.is_empty() {
        return Err(Refusal::Disabled(ApiError::new(
            Code::Internal,
            "the Partner API is disabled: API_CLIENTS is empty. Set \
             API_CLIENTS=key:secret:mode:name[:modules][;...] to enable it, or sign in to the operator portal to use \
             these routes as an operator.",
        )));
    }
    Ok(verify(clients, header, now)?)
}

/// The same check once a header is there.
///
/// A broken header and a missing field get one message, which does not tell an unknown caller how
/// far they came. A stale timestamp is explained in full, because a partner's wrong clock is the
/// usual reason and they cannot see ours.
pub fn verify(clients: &Clients, header: &str, now: Timestamp) -> Result<Arc<Client>, ApiError> {
    let claim = Claim::parse(header, &[Scheme::Abeds])
        .ok()
        .filter(Claim::is_complete)
        .ok_or_else(|| {
            ApiError::unauthorized(
                "missing or malformed Authorization header; expected 'ABEDS \
                 apikey=<key>,signature=<hex>,timestamp=<unix_seconds>'",
            )
        })?;
    let sent = claim
        .unix_second()
        .ok_or_else(|| ApiError::unauthorized("timestamp must be unix seconds").with_field("timestamp"))?;

    let now = now.as_second();
    if !is_fresh(now, sent) {
        let skew = now.wrapping_sub(sent);
        return Err(ApiError::unauthorized(format!(
            "stale timestamp: request timestamp is {skew}s away from server time, outside the \
             ±{TOLERANCE_SECONDS}s tolerance"
        ))
        .with_field("timestamp")
        .with_detail("skew_seconds", &skew)
        .with_detail("tolerance_seconds", &TOLERANCE_SECONDS)
        .with_detail("server_unix_second", &now));
    }

    signed_by(clients, &claim).ok_or_else(|| ApiError::unauthorized(BAD_CREDENTIALS))
}

/// The gRPC check. `value` is the `authorization` metadata, empty when there is none.
///
/// It also takes Expedia's scheme name, `EAN`, for partners whose client writes that one. REST does
/// not. A timestamp that is not a number is reported before a missing field, unlike in REST.
pub fn authenticate_grpc(clients: &Clients, value: &str, now: Timestamp) -> Result<Arc<Client>, ApiError> {
    let claim = Claim::parse(value, &[Scheme::Abeds, Scheme::Ean]).map_err(|error| {
        ApiError::unauthorized(match error {
            HeaderError::Empty => "missing authorization metadata".to_owned(),
            HeaderError::Malformed => "malformed authorization value".to_owned(),
            HeaderError::Scheme(scheme) => format!("unsupported authorization scheme {scheme:?}"),
        })
    })?;

    let sent = claim.unix_second();
    if claim.timestamp.is_some() && sent.is_none() {
        return Err(ApiError::unauthorized("timestamp is not a unix second value"));
    }
    let sent = sent
        .filter(|_| claim.is_complete())
        .ok_or_else(|| ApiError::unauthorized("authorization must carry apikey, signature and timestamp"))?;
    if !is_fresh(now.as_second(), sent) {
        return Err(
            ApiError::unauthorized("stale_timestamp: authorization timestamp is outside the ±300s window")
                .with_detail("code", &"stale_timestamp"),
        );
    }

    signed_by(clients, &claim).ok_or_else(|| ApiError::unauthorized(BAD_CREDENTIALS))
}

/// The client, when it signed the claim. An unknown key is checked against an empty secret before
/// it is refused: neither the time nor the message says whether the key exists.
fn signed_by(clients: &Clients, claim: &Claim<'_>) -> Option<Arc<Client>> {
    let client = clients.find(claim.key);
    let secret = client.as_ref().map_or("", |client| client.secret.expose());
    claim.is_signed_with(secret).then_some(client).flatten()
}
