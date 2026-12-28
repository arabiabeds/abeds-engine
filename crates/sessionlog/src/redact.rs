//! Cuts credentials and card data out of everything the log keeps.
//!
//! - [`headers`] and [`url`] go by the name of the header or the parameter.
//! - [`body`] goes by patterns over the text: JSON keys, card fields, XML attributes and elements.
//!
//! The rule for a new supplier: if its credentials travel under a name that is not in
//! `SENSITIVE_WORDS`, the log would keep them, so it needs a pattern here before its first call.

use std::borrow::Cow;
use std::sync::LazyLock;

use abeds_foundation::url::query_escape;
use http::HeaderMap;
use regex::bytes::{Captures, Regex};
use serde_json::Value;

use crate::Meta;

pub const REDACTED: &str = "[REDACTED]";

/// A name that contains one of these holds a secret. The patterns below repeat the list, because a
/// pattern has to be one literal: change both.
const SENSITIVE_WORDS: [&str; 10] = [
    "password",
    "secret",
    "token",
    "signature",
    "apikey",
    "api_key",
    "api-key",
    "authorization",
    "credential",
    "hmac",
];

/// Keys that contain "token" and authenticate nothing: the correlation id and the rate's handle
/// that iOL's support asks for.
const HARMLESS_KEYS: [&str; 2] = ["tokennumber", "contracttokenid"];

// Bodies need not be UTF-8, so every class that means "any other byte" is written `(?-u:…)`: the
// Unicode form skips bytes that are not valid text, and the secret beside them would stay...
macro_rules! pattern {
    ($name:ident, $($part:expr),+) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(concat!($($part),+)).expect("the pattern is a constant"));
    };
}

pattern!(
    // Most bodies hold no secret at all, and one can be megabytes long. This one cheap search
    // decides whether the patterns with captures run.
    SENSITIVE,
    "(?i)password|secret|token|signature|api[_-]?key|authorization|credential|hmac"
);
pattern!(
    // A string value under a key with one of the words. `[\t\n\f\r ]` here and below is what Go's
    // patterns call `\s`; the `\s` of this crate matches more.
    JSON_SECRET,
    r#"(?i)("(?-u:[^"])*(?:password|secret|token|signature|apikey|api_key|api-key|authorization|credential|hmac)"#,
    r#"(?-u:[^"])*"[\t\n\f\r ]*:[\t\n\f\r ]*)"(?-u:[^"\\]|\\[^\n])*""#
);
pattern!(
    // A hotel paid by card gets the agency's card in the booking request. Only 12 to 19 digits
    // count, because a room or a house also has a "number".
    CARD_NUMBER,
    r#"(?i)("(?:number|card_?number|pan)"[\t\n\f\r ]*:[\t\n\f\r ]*)"[0-9]{12,19}""#
);
pattern!(
    CARD_CODE,
    r#"(?i)("(?:cvv|cvv2|cvc|security_?code)"[\t\n\f\r ]*:[\t\n\f\r ]*)"(?-u:[^"])*""#
);
pattern!(
    // iOL's agency code. It is the account's name and belongs to the password beside it.
    PROFILE_CODE,
    r#"("[Pp]rofile"[\t\n\f\r ]*:[\t\n\f\r ]*\{(?-u:[^}])*?"Code"[\t\n\f\r ]*:[\t\n\f\r ]*)"(?-u:[^"])*""#
);
pattern!(
    XML_ATTRIBUTE,
    r#"(?i)(?-u:\b)(password|token|secret|signature|apikey|api_key)[\t\n\f\r ]*="#,
    r#"[\t\n\f\r ]*"(?-u:[^"])*""#
);
pattern!(
    XML_ELEMENT,
    r"(?i)<((?:[a-z0-9_.-]+:)?(?:password|token|secret|apikey|api_key))",
    r"([\t\n\f\r ](?-u:[^>])*)?>(?-u:[^<])*</"
);

/// Whether a parameter, key or header of this name holds a secret. Any name that contains one of
/// the words counts, so a harmless value is sometimes cut too.
#[must_use]
pub fn is_sensitive(name: &str) -> bool {
    let name = name.to_lowercase();
    SENSITIVE_WORDS.iter().any(|word| name.contains(word))
}

/// The headers as the log keeps them, under their usual spelling (`Content-Type`), which is how the
/// Go service writes them. `null` without any.
#[must_use]
pub fn headers(headers: &HeaderMap) -> Value {
    let mut kept = Meta::new();
    for name in headers.keys() {
        let is_secret = matches!(name.as_str(), "cookie" | "set-cookie" | "proxy-authorization");
        let value = if is_secret || is_sensitive(name.as_str()) {
            REDACTED.to_owned()
        } else {
            let values = headers.get_all(name).iter();
            values
                .map(|value| String::from_utf8_lossy(value.as_bytes()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        kept.insert(canonical(name.as_str()), value.into());
    }
    if kept.is_empty() {
        Value::Null
    } else {
        Value::Object(kept)
    }
}

fn canonical(name: &str) -> String {
    let mut starts_word = true;
    name.chars()
        .map(|letter| {
            let letter = if starts_word {
                letter.to_ascii_uppercase()
            } else {
                letter
            };
            starts_word = letter == '-';
            letter
        })
        .collect()
}

/// A URL without the values of its secret parameters. Expedia's follow-up links carry a token that
/// books or cancels by itself.
///
/// A URL without secrets stays exactly as it was. One with a secret is put together again the way
/// Go does it: parameters sorted by name, and those Go cannot read left out.
#[must_use]
pub fn url(url: &str) -> Cow<'_, str> {
    let (rest, fragment) = url
        .split_once('#')
        .map_or((url, None), |(rest, tail)| (rest, Some(tail)));
    let Some((path, query)) = rest.split_once('?') else {
        return Cow::Borrowed(url);
    };

    let mut parameters: Vec<(String, String)> = query
        .split('&')
        .filter(|pair| !pair.is_empty() && !pair.contains(';'))
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            Some((query_unescape(name)?, query_unescape(value)?))
        })
        .collect();
    if !parameters.iter().any(|(name, _)| is_sensitive(name)) {
        return Cow::Borrowed(url);
    }

    parameters.sort_by(|(left, _), (right, _)| left.cmp(right));
    let query = parameters
        .iter()
        .map(|(name, value)| {
            let value = if is_sensitive(name) { REDACTED } else { value };
            format!("{}={}", query_escape(name), query_escape(value))
        })
        .collect::<Vec<_>>()
        .join("&");
    let fragment = fragment.map(|fragment| format!("#{fragment}")).unwrap_or_default();
    Cow::Owned(format!("{path}?{query}{fragment}"))
}

/// `None` for a broken escape, whose parameter is then left out.
fn query_unescape(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut plain = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        plain.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digits = [bytes.next()?, bytes.next()?];
                let mut decoded = [0];
                hex::decode_to_slice(digits, &mut decoded).ok()?;
                decoded[0]
            }
            _ => byte,
        });
    }
    Some(String::from_utf8_lossy(&plain).into_owned())
}

/// A body without its secrets. It is matched as text, not parsed, so a broken body is cut too. What
/// it looks like counts more than an unknown content type: iOL answers JSON as `text/html`.
///
/// A body that is neither JSON nor XML, a form for example, is kept as it is.
#[must_use]
pub fn body<'a>(body: &'a [u8], content_type: &str) -> Cow<'a, [u8]> {
    let content_type = content_type.to_lowercase();
    let start = body[..body.len().min(64)].trim_ascii_start().first();
    let looks_like_json = matches!(start, Some(b'{' | b'['));
    let looks_like_xml = start == Some(&b'<');

    if content_type.contains("xml") {
        xml(body)
    } else if content_type.contains("json") || looks_like_json {
        json(body)
    } else if looks_like_xml {
        xml(body)
    } else {
        Cow::Borrowed(body)
    }
}

fn xml(body: &[u8]) -> Cow<'_, [u8]> {
    if !SENSITIVE.is_match(body) {
        return Cow::Borrowed(body);
    }
    let body = replace(&XML_ATTRIBUTE, Cow::Borrowed(body), |found| {
        [&found[1], b"=\"", REDACTED.as_bytes(), b"\""].concat()
    });
    replace(&XML_ELEMENT, body, |found| {
        let attributes = found.get(2).map_or(&b""[..], |attributes| attributes.as_bytes());
        [b"<", &found[1], attributes, b">", REDACTED.as_bytes(), b"</"].concat()
    })
}

fn json(body: &[u8]) -> Cow<'_, [u8]> {
    let mut body = Cow::Borrowed(body);
    if SENSITIVE.is_match(&body) {
        body = replace(&JSON_SECRET, body, |found| {
            let key = found[1][1..].split(|byte| *byte == b'"').next().unwrap_or_default();
            if HARMLESS_KEYS
                .iter()
                .any(|harmless| key.eq_ignore_ascii_case(harmless.as_bytes()))
            {
                return found[0].to_vec();
            }
            blanked(found)
        });
    }
    // On every body: the names of these fields hold none of the words searched for above.
    for pattern in [&CARD_NUMBER, &CARD_CODE, &PROFILE_CODE] {
        body = replace(pattern, body, blanked);
    }
    body
}

/// The key as it was, and nothing of its value.
fn blanked(found: &Captures<'_>) -> Vec<u8> {
    [&found[1], b"\"", REDACTED.as_bytes(), b"\""].concat()
}

fn replace<'a>(pattern: &Regex, body: Cow<'a, [u8]>, replacement: impl Fn(&Captures<'_>) -> Vec<u8>) -> Cow<'a, [u8]> {
    match pattern.replace_all(&body, |found: &Captures<'_>| replacement(found)) {
        Cow::Borrowed(_) => body,
        Cow::Owned(replaced) => Cow::Owned(replaced),
    }
}
