//! Signed session cookies, in the Go service's format: a cut-over signs nobody out.
//!
//! The value is `<payload>.<hex HMAC-SHA-256 of the payload>`. Nothing is stored on the server, so
//! a session cannot be revoked by itself: portal and retail read the account on every request, and
//! a disabled one is out at once.
//!
//! [`SessionKey`] signs and opens, [`SessionCookie`] carries the value to the browser and back.
//! What the payload means, its expiry included, is up to [`portal`](crate::portal) and
//! [`retail`](crate::retail).

use hmac::{Hmac, KeyInit as _, Mac as _};
use http::HeaderMap;
use http::header::COOKIE;
use jiff::{SignedDuration, Timestamp};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha2::Sha256;
use subtle::ConstantTimeEq as _;

/// How long a session lasts. It is in the payload and in the cookie; the payload's is the one that
/// counts, because the browser controls the cookie's.
pub const TTL: SignedDuration = SignedDuration::from_hours(12);

/// What a path segment keeps as it is: the set of Go's `url.PathEscape`.
const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'=')
    .remove(b':')
    .remove(b'@');

/// The key that signs sessions, from `SESSION_SECRET`.
#[derive(Clone)]
pub struct SessionKey(Vec<u8>);

impl SessionKey {
    /// Without a secret the key is random, and every session ends with the process. Several
    /// processes would not accept each other's sessions either.
    #[must_use]
    pub fn new(secret: &str) -> Self {
        if secret.is_empty() {
            tracing::warn!("SESSION_SECRET is not set; sessions will not survive a restart");
            return Self(rand::random::<[u8; 32]>().to_vec());
        }
        Self(secret.as_bytes().to_vec())
    }

    /// A key of its own for another kind of session, so that neither accepts the other's. The label
    /// is part of every signature made with it: changing one signs everybody out.
    #[must_use]
    pub fn derive(&self, label: &str) -> Self {
        Self(self.mac(label).to_vec())
    }

    /// `<payload>.<hex signature>`
    #[must_use]
    pub fn seal(&self, payload: &str) -> String {
        format!("{payload}.{}", hex::encode(self.mac(payload)))
    }

    /// The payload, when this key signed it. The signature is what follows the last dot, because
    /// the payload has dots of its own.
    #[must_use]
    pub fn open<'a>(&self, value: &'a str) -> Option<&'a str> {
        let (payload, signature) = value.rsplit_once('.')?;
        let expected = hex::encode(self.mac(payload));
        bool::from(expected.as_bytes().ct_eq(signature.as_bytes())).then_some(payload)
    }

    fn mac(&self, message: &str) -> [u8; 32] {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0).expect("HMAC takes a key of any length");
        mac.update(message.as_bytes());
        mac.finalize().into_bytes().into()
    }
}

/// A session cookie by name.
///
/// `secure` is what the deployment says about itself. The forwarded scheme alone would not do: it
/// comes with the request, and a plain HTTP request could talk the server out of the `Secure` flag.
#[derive(Clone, Copy, Debug)]
pub struct SessionCookie {
    pub name: &'static str,
    pub secure: bool,
}

impl SessionCookie {
    /// The first cookie of this name whose value a cookie may hold.
    ///
    /// It reads like Go's `net/http`: one pair of quotes around the value is dropped, and a value
    /// with a quote or a backslash in it is skipped. The value comes back as sent, still escaped.
    #[must_use]
    pub fn read(self, headers: &HeaderMap) -> Option<&str> {
        headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|header| header.to_str().ok())
            .flat_map(|header| header.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .filter(|(name, _)| name.trim() == self.name)
            .map(|(_, value)| {
                value
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
                    .unwrap_or(value)
            })
            .find(|value| !value.contains(['"', '\\']))
            .filter(|value| !value.is_empty())
    }

    /// The `Set-Cookie` header that starts or renews a session.
    ///
    /// The value is escaped, because a user name can hold a space, a semicolon or letters a cookie
    /// cannot carry. Dropping them would break the signature.
    #[must_use]
    pub fn set(self, headers: &HeaderMap, value: &str, expires: Timestamp) -> String {
        self.header(headers, &escape(value), expires, TTL.as_secs())
    }

    /// The `Set-Cookie` header that ends one.
    #[must_use]
    pub fn clear(self, headers: &HeaderMap) -> String {
        self.header(headers, "", Timestamp::UNIX_EPOCH, 0)
    }

    fn header(self, headers: &HeaderMap, value: &str, expires: Timestamp, max_age: i64) -> String {
        // The header can only add `Secure`, never take it away.
        let forwarded_https = headers
            .get("x-forwarded-proto")
            .is_some_and(|scheme| scheme.as_bytes().eq_ignore_ascii_case(b"https"));
        let secure = if self.secure || forwarded_https { "; Secure" } else { "" };
        format!(
            "{}={value}; Path=/; Expires={}; Max-Age={max_age}; HttpOnly{secure}; SameSite=Lax",
            self.name,
            expires.strftime("%a, %d %b %Y %H:%M:%S GMT"),
        )
    }
}

fn escape(value: &str) -> String {
    utf8_percent_encode(value, ESCAPED).to_string()
}

/// `None` when nothing in the value is escaped, or an escape is broken. Without an escape there is
/// no second reading to try: the caller tried the value as sent already.
pub(crate) fn unescape(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let is_broken = bytes.iter().enumerate().any(|(index, byte)| {
        *byte == b'%'
            && !bytes
                .get(index + 1..index + 3)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    });
    if is_broken || !value.contains('%') {
        return None;
    }
    percent_decode_str(value).decode_utf8().ok().map(Into::into)
}

#[cfg(test)]
mod tests {
    use http::HeaderValue;

    use super::*;

    const COOKIE_OF: SessionCookie = SessionCookie {
        name: "abeds_session",
        secure: false,
    };

    fn sent(cookies: &[&'static str]) -> HeaderMap {
        cookies
            .iter()
            .map(|cookie| (COOKIE, HeaderValue::from_static(cookie)))
            .collect()
    }

    #[test]
    fn a_cookie_is_found_among_others() {
        assert_eq!(COOKIE_OF.read(&sent(&["a=1; abeds_session=x.y ;b=2"])), Some("x.y"));
        assert_eq!(COOKIE_OF.read(&sent(&["a=1", "abeds_session=\"x\""])), Some("x"));
        assert_eq!(COOKIE_OF.read(&sent(&["abeds_session2=x"])), None);
        assert_eq!(COOKIE_OF.read(&sent(&["abeds_session="])), None);
    }

    #[test]
    fn a_cookie_is_secure_behind_https() {
        let mut headers = HeaderMap::new();
        assert_eq!(
            COOKIE_OF.set(&headers, "ay şe/1.2", Timestamp::from_second(1_790_000_000).unwrap()),
            "abeds_session=ay%20%C5%9Fe%2F1.2; Path=/; Expires=Mon, 21 Sep 2026 14:13:20 GMT; Max-Age=43200; \
             HttpOnly; SameSite=Lax"
        );
        headers.insert("x-forwarded-proto", HeaderValue::from_static("HTTPS"));
        assert_eq!(
            COOKIE_OF.clear(&headers),
            "abeds_session=; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0; HttpOnly; Secure; SameSite=Lax"
        );
    }

    #[test]
    fn a_broken_escape_is_not_read() {
        assert_eq!(unescape("a%20b").as_deref(), Some("a b"));
        assert_eq!(unescape("ab"), None);
        assert_eq!(unescape("a%2"), None);
        assert_eq!(unescape("a%zz%20"), None);
    }
}
