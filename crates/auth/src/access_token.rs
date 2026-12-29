//! The access tokens of partners (OAuth 2.0), in the Go service's format: either service takes what the other issued.
//!
//! ```text
//! Authorization: Bearer abeds_at_<payload>.<mac>
//! payload = base64url(JSON: version, api key, issued at, expires at, random id)
//! mac     = base64url(HMAC-SHA256(client key, "abeds_at_" + payload))
//! client key = HMAC-SHA256(master key, length of the api key + api key + secret)
//! ```
//!
//! Nothing is stored: no table, and no read for a request. A token names an API key and an end, never what the key may do.
//! Mode, modules and organization are the live credential's on every call, so a change of the key counts at once.
//!
//! The client key has the secret of the credential in it. Once a secret is not accepted any more, neither is any token
//! issued under it. A partner knows their own secret but not our master key, and cannot sign a token.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use std::sync::Arc;

use hmac::{Hmac, KeyInit as _, Mac as _};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::client::{Client, Clients};
use crate::{ConfigError, Secret};

/// Starts every token, and tells one from a token of the Internal Control API, which is a `Bearer` value as well.
const PREFIX: &str = "abeds_at_";
const VERSION: u32 = 1;
/// A real token has less than 300 bytes. Longer ones are not even decoded.
const MAX_LENGTH: usize = 2048;

const SHORTEST: SignedDuration = SignedDuration::from_mins(1);
const LONGEST: SignedDuration = SignedDuration::from_hours(24);
/// Every partner holds a value signed with the key, so one that can be guessed could be searched for without us.
const SHORTEST_KEY: usize = 32;

/// Issues and checks the tokens. It has no `Debug`, because it holds the master key.
#[derive(Clone)]
pub struct Signer {
    master: [u8; 32],
    lifetime: SignedDuration,
}

/// Why a token was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// We have not signed it, or not for a credential that works now.
    Invalid,
    /// Only ever said of a token that we have signed.
    Expired,
}

/// A new token, and how many seconds it lives.
#[derive(Debug, PartialEq, Eq)]
pub struct Issued {
    pub token: String,
    pub seconds: i64,
}

#[derive(Serialize, Deserialize)]
struct Claims {
    #[serde(rename = "v")]
    version: u32,
    key: String,
    iat: i64,
    exp: i64,
    #[serde(default)]
    jti: String,
}

impl Signer {
    /// `secret` is what the master key is derived from, so that the same secret never signs two kinds of things.
    pub fn new(secret: &[u8], lifetime: SignedDuration) -> Result<Self, ConfigError> {
        if secret.len() < SHORTEST_KEY {
            let message = format!(
                "PARTNER_TOKEN_SIGNING_KEY must be at least {SHORTEST_KEY} characters, got {}",
                secret.len()
            );
            return Err(ConfigError(message));
        }
        if !(SHORTEST..=LONGEST).contains(&lifetime) {
            let message = format!("PARTNER_TOKEN_TTL must be between 1m and 24h, got {lifetime:#}");
            return Err(ConfigError(message));
        }
        Ok(Self {
            master: mac(secret, &[b"abeds partner access token v1"])
                .finalize()
                .into_bytes()
                .into(),
            lifetime,
        })
    }

    /// Without a secret of its own it takes the shared one (`SUPPLIER_CREDENTIALS_KEY`). Never that of the sessions: when it
    /// is not set it is random, and every restart would end every token.
    pub fn with_shared_key(base64_key: &str, lifetime: SignedDuration) -> Result<Self, ConfigError> {
        let shared = STANDARD.decode(base64_key.trim());
        let shared =
            shared.map_err(|_| ConfigError("SUPPLIER_CREDENTIALS_KEY must be 32 bytes in base64".to_owned()))?;
        Self::new(&shared, lifetime)
    }

    /// A token for a credential whose secret was checked. It does not outlive `until`, the moment that this secret stops
    /// being accepted.
    #[must_use]
    pub fn issue(&self, key: &str, secret: &Secret, now: Timestamp, until: Option<Timestamp>) -> Issued {
        let now = now.as_second();
        let end = now + self.lifetime.as_secs();
        let end = until.map_or(end, |until| end.min(until.as_second()));
        let claims = Claims {
            version: VERSION,
            key: key.to_owned(),
            iat: now,
            exp: end,
            jti: hex::encode(rand::random::<[u8; 8]>()),
        };
        let claims = serde_json::to_vec(&claims).expect("texts and numbers are always JSON");
        let signed = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(claims));
        let mac = self.sign(key, secret.expose(), &signed).finalize().into_bytes();
        Issued {
            token: format!("{signed}.{}", URL_SAFE_NO_PAD.encode(mac)),
            seconds: end - now,
        }
    }

    /// The credential a token was issued for.
    ///
    /// Its end is looked at after the signature, so that `Expired` tells nothing to somebody who never had a real one. An
    /// unknown key costs a signature too.
    pub fn check(&self, clients: &Clients, token: &str, now: Timestamp) -> Result<Arc<Client>, Refused> {
        let (signed, mac, claims) = parse(token).ok_or(Refused::Invalid)?;
        let is_signed_with = |secret: &str| self.sign(&claims.key, secret, signed).verify_slice(&mac).is_ok();
        let Some(client) = clients.find(&claims.key) else {
            is_signed_with("");
            return Err(Refused::Invalid);
        };
        let is_ours = client.secrets(now).any(|(secret, _)| is_signed_with(secret.expose()));
        if !is_ours || claims.version != VERSION {
            return Err(Refused::Invalid);
        }
        if now.as_second() >= claims.exp {
            return Err(Refused::Expired);
        }
        Ok(client)
    }

    /// The length of the key goes in as well, so that no two pairs of key and secret have one client key.
    fn sign(&self, key: &str, secret: &str, text: &str) -> Hmac<Sha256> {
        let length = (key.len() as u64).to_be_bytes();
        let client = mac(&self.master, &[&length, key.as_bytes(), secret.as_bytes()]);
        mac(&client.finalize().into_bytes(), &[text.as_bytes()])
    }
}

/// The token of an `Authorization` value that has one. Everything else is for the signature, another `Bearer` value too.
#[must_use]
pub fn from_header(value: &str) -> Option<&str> {
    let (scheme, token) = value.trim().split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("Bearer") && token.starts_with(PREFIX)).then_some(token)
}

/// Takes a token apart and believes none of it: what is signed, the signature, and what it says.
fn parse(token: &str) -> Option<(&str, Vec<u8>, Claims)> {
    if token.len() > MAX_LENGTH {
        return None;
    }
    let (signed, mac) = token.split_once('.')?;
    let claims = URL_SAFE_NO_PAD.decode(signed.strip_prefix(PREFIX)?).ok()?;
    let claims: Claims = serde_json::from_slice(&claims).ok()?;
    let mac = URL_SAFE_NO_PAD.decode(mac).ok()?;
    (!claims.key.is_empty()).then_some((signed, mac, claims))
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    parts.iter().fold(mac, |mac, part| mac.chain_update(part))
}
