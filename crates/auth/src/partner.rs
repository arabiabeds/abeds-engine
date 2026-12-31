//! The partner API's check, for REST and gRPC. The two refuse the same requests with different
//! words, and in a different order.
//!
//! The API is frozen: the wording, the order of the checks and the `field` and `details` of each
//! refusal are part of it. What both share is the credential table, the signature, the time
//! window and the access tokens.
//!
//! ```text
//! an access token   -> the token alone
//! anything else     -> the signature:
//!   REST            envelope and fields -> timestamp -> signature
//!   gRPC            envelope -> timestamp a number? -> fields -> timestamp fresh? -> signature
//! refused, and no partner's key is loaded -> not available
//! ```
//!
//! A value names its own scheme, and a refusal by one is final: the other is not tried.

use std::sync::Arc;

use abeds_foundation::error::{ApiError, Code};
use jiff::Timestamp;
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;

use crate::access_token::{Refused, Signer};
use crate::client::{Client, Clients};
use crate::signature::{Claim, HeaderError, Scheme, TOLERANCE_SECONDS, is_fresh};
use crate::{Refusal, Secret};

const BAD_CREDENTIALS: &str = "invalid api key or signature";

/// The REST check, for a request without a portal session. `header` is `None` or empty when the
/// request has no `Authorization`.
///
/// A request without credentials gets 401 even where the partner API is not available. The portal calls
/// the same routes, and it sends a user whose session ended to the sign-in page on a 401 only.
///
/// Without any partner's key a refusal says 503. The key may be a good one that this server has not loaded, and a 401 would
/// tell the partner that it is wrong.
pub fn authenticate(clients: &Clients, header: Option<&str>, now: Timestamp) -> Result<Arc<Client>, Refusal> {
    let header = header.filter(|header| !header.is_empty()).ok_or_else(|| {
        ApiError::unauthorized(
            "authentication required: send 'Authorization: ABEDS apikey=<key>,signature=<sha512 hex of \
             key+secret+timestamp>,timestamp=<unix_seconds>' or sign in to the operator portal",
        )
    })?;
    verify(clients, header, now).map_err(|refused| {
        if clients.has_partner() {
            return Refusal::Denied(refused);
        }
        Refusal::Disabled(ApiError::new(
            Code::Internal,
            "the Partner API is not available on this server right now: no partner key is loaded. Try again later, or sign \
             in to the operator portal to use these routes as an operator.",
        ))
    })
}

/// The same check once a header is there.
///
/// A broken header and a missing field get one message, which does not tell an unknown caller how
/// far they came. A stale timestamp is explained in full, because a partner's wrong clock is the
/// usual reason and they cannot see ours.
pub fn verify(clients: &Clients, header: &str, now: Timestamp) -> Result<Arc<Client>, ApiError> {
    if let Some((signer, token)) = clients.token(header) {
        return with_token(clients, signer, token, now).map_err(|(reason, message)| {
            let message = format!("{message}; request a new one from POST /client/v1/oauth/token");
            ApiError::unauthorized(message).with_detail("reason", &reason)
        });
    }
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

    let second = now.as_second();
    if !is_fresh(second, sent) {
        let skew = second.wrapping_sub(sent);
        return Err(ApiError::unauthorized(format!(
            "stale timestamp: request timestamp is {skew}s away from server time, outside the \
             ±{TOLERANCE_SECONDS}s tolerance"
        ))
        .with_field("timestamp")
        .with_detail("skew_seconds", &skew)
        .with_detail("tolerance_seconds", &TOLERANCE_SECONDS)
        .with_detail("server_unix_second", &second));
    }

    signed_by(clients, &claim, now).ok_or_else(|| ApiError::unauthorized(BAD_CREDENTIALS))
}

/// The gRPC check. `value` is the `authorization` metadata, empty when there is none.
///
/// It also takes Expedia's scheme name, `EAN`, for partners whose client writes that one. REST does
/// not. A timestamp that is not a number is reported before a missing field, unlike in REST. A status has no details, so
/// for an access token the reason leads the message.
pub fn authenticate_grpc(clients: &Clients, value: &str, now: Timestamp) -> Result<Arc<Client>, ApiError> {
    if let Some((signer, token)) = clients.token(value) {
        return with_token(clients, signer, token, now).map_err(|(reason, message)| {
            let message = format!("{reason}: {message}; request a new one from POST /client/v1/oauth/token");
            ApiError::unauthorized(message).with_detail("code", &reason)
        });
    }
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

    signed_by(clients, &claim, now).ok_or_else(|| ApiError::unauthorized(BAD_CREDENTIALS))
}

/// The client, when it signed the claim. An unknown key is checked against an empty secret before
/// it is refused: neither the time nor the message says whether the key exists.
fn signed_by(clients: &Clients, claim: &Claim<'_>, now: Timestamp) -> Option<Arc<Client>> {
    let Some(client) = clients.find(claim.key) else {
        let _ = claim.is_signed_with("");
        return None;
    };
    let is_theirs = client
        .secrets(now)
        .any(|(secret, _)| claim.is_signed_with(secret.expose()));
    is_theirs.then_some(client)
}

/// The client of an access token, or what a program and a person are told about it.
fn with_token(
    clients: &Clients,
    signer: &Signer,
    token: &str,
    now: Timestamp,
) -> Result<Arc<Client>, (&'static str, &'static str)> {
    signer.check(clients, token, now).map_err(|refused| match refused {
        Refused::Expired => ("token_expired", "the access token has expired"),
        Refused::Invalid => ("token_invalid", "the access token is not valid"),
    })
}

/// The client whose key and secret these are, with the moment the secret stops working when it is the one before the last
/// change.
///
/// Digests of one length are compared, so the time does not tell how long a secret is. An unknown key takes as long and
/// matches nothing.
#[must_use]
pub fn with_secret(
    clients: &Clients,
    key: &str,
    secret: &Secret,
    now: Timestamp,
) -> Option<(Arc<Client>, Option<Timestamp>)> {
    let sent = Sha256::digest(secret.expose());
    let is_sent = |known: &Secret| bool::from(Sha256::digest(known.expose()).ct_eq(&sent));
    let Some(client) = clients.find(key) else {
        is_sent(&Secret::new(""));
        return None;
    };
    let found = client.secrets(now).find(|(known, _)| is_sent(known));
    let until = found.map(|(_, until)| until)?;
    Some((client, until))
}
