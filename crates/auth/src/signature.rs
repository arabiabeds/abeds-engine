//! The signed `Authorization` header: `<scheme> apikey=…,signature=…,timestamp=…`, where the
//! signature is the hex SHA-512 of key, secret and timestamp.
//!
//! This module reads and compares; what a refusal says is up to the caller, because REST and gRPC
//! word the same problem differently and look for problems in a different order. Whatever the
//! order, a claim is worth something only when it is complete, [fresh](is_fresh) and
//! [signed](Claim::is_signed_with) with the secret of its key.

use sha2::{Digest as _, Sha512};
use subtle::ConstantTimeEq as _;

/// How far a request's timestamp may be from our clock, inclusive, in both directions. It also
/// limits how long a captured header can be replayed.
pub const TOLERANCE_SECONDS: i64 = 300;

/// The word before the pairs. The signature itself is the same for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Abeds,
    /// Expedia's name for the same signature.
    Ean,
}

impl Scheme {
    fn name(self) -> &'static str {
        match self {
            Self::Abeds => "ABEDS",
            Self::Ean => "EAN",
        }
    }
}

/// Why a header is not even a claim.
#[derive(Debug, PartialEq, Eq)]
pub enum HeaderError<'a> {
    Empty,
    Malformed,
    /// Carries the scheme as it was sent.
    Scheme(&'a str),
}

/// What a header claims. Nothing here is checked yet.
///
/// `timestamp` tells "not sent" (`None`) from "sent empty", because gRPC answers the two
/// differently.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Claim<'a> {
    pub key: &'a str,
    pub timestamp: Option<&'a str>,
    signature: &'a str,
}

impl<'a> Claim<'a> {
    /// Reads the header's shape. Names and scheme ignore case, unknown names are skipped, and of a
    /// name sent twice the last one counts. A missing field is not an error here, see
    /// [`is_complete`](Self::is_complete).
    pub fn parse(header: &'a str, accepted: &[Scheme]) -> Result<Self, HeaderError<'a>> {
        let header = header.trim();
        if header.is_empty() {
            return Err(HeaderError::Empty);
        }

        let (scheme, pairs) = header.split_once(' ').ok_or(HeaderError::Malformed)?;
        let scheme = scheme.trim();
        if !accepted.iter().any(|name| scheme.eq_ignore_ascii_case(name.name())) {
            return Err(HeaderError::Scheme(scheme));
        }

        let mut claim = Self::default();
        for (name, value) in pairs.split(',').filter_map(|pair| pair.trim().split_once('=')) {
            let value = value.trim();
            match name.trim().to_ascii_lowercase().as_str() {
                "apikey" => claim.key = value,
                "signature" => claim.signature = value,
                "timestamp" => claim.timestamp = Some(value),
                _ => {}
            }
        }
        Ok(claim)
    }

    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self.key.is_empty()
            && !self.signature.is_empty()
            && self.timestamp.is_some_and(|timestamp| !timestamp.is_empty())
    }

    /// The timestamp as unix seconds, or `None` when it is absent or not a number.
    #[must_use]
    pub fn unix_second(&self) -> Option<i64> {
        self.timestamp?.parse().ok()
    }

    /// Compares in constant time. An unknown key is checked against an empty secret, so that it
    /// costs the same as a wrong signature. The caller must still refuse it: against an empty
    /// secret anybody can sign.
    ///
    /// An upper-case signature is accepted.
    #[must_use]
    pub fn is_signed_with(&self, secret: &str) -> bool {
        let expected = sign(self.key, secret, self.timestamp.unwrap_or_default());
        let presented = self.signature.to_ascii_lowercase();
        expected.as_bytes().ct_eq(presented.as_bytes()).into()
    }
}

/// Signs the timestamp as it is written in the header, leading zeros and sign included. Signing the
/// parsed number instead would refuse a partner who pads theirs.
#[must_use]
pub fn sign(key: &str, secret: &str, timestamp: &str) -> String {
    let digest = Sha512::new()
        .chain_update(key)
        .chain_update(secret)
        .chain_update(timestamp)
        .finalize();
    hex::encode(digest)
}

/// The header for a request of our own.
#[must_use]
pub fn header(scheme: Scheme, key: &str, secret: &str, unix_second: i64) -> String {
    let timestamp = unix_second.to_string();
    let signature = sign(key, secret, &timestamp);
    format!(
        "{} apikey={key},signature={signature},timestamp={timestamp}",
        scheme.name()
    )
}

/// Exactly [`TOLERANCE_SECONDS`] away still counts. The subtraction is checked: with a timestamp at
/// the edge of `i64` it would wrap around to a small age and look fresh.
#[must_use]
pub fn is_fresh(now: i64, unix_second: i64) -> bool {
    now.checked_sub(unix_second)
        .is_some_and(|age| (-TOLERANCE_SECONDS..=TOLERANCE_SECONDS).contains(&age))
}
