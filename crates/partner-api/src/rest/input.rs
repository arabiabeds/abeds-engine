//! What a request carries besides its path: the query string and the JSON body.

use std::borrow::Cow;
use std::time::Duration;

pub use abeds_foundation::decode::read_json;
use abeds_foundation::error::ApiError;
use axum::body::{Body, Bytes, to_bytes};

/// The largest request body: 1 MiB.
const MAX_BODY: usize = 1 << 20;
/// How long a caller may take to send it. Without an end, a slow one could hold connections open.
const BODY_TIME: Duration = Duration::from_secs(30);

/// Reads a whole request body.
pub async fn read_body(body: Body) -> Result<Bytes, ApiError> {
    match tokio::time::timeout(BODY_TIME, to_bytes(body, MAX_BODY)).await {
        Ok(Ok(bytes)) => Ok(bytes),
        _ => Err(ApiError::invalid("could not read the request body")),
    }
}

/// A query string. A name that is sent twice counts once, the first time. A pair with a semicolon
/// or a broken escape is skipped.
#[derive(Debug, Default)]
pub struct Query(Vec<(String, String)>);

impl Query {
    pub fn parse(raw: Option<&str>) -> Self {
        let pairs = raw.unwrap_or_default().split('&').filter(|pair| !pair.is_empty());
        let pairs = pairs.filter(|pair| !pair.contains(';')).filter_map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            Some((unescape(name)?, unescape(value)?))
        });
        Self(pairs.collect())
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let (_, value) = self.0.iter().find(|(key, _)| key == name)?;
        Some(value)
    }

    /// Every value of a name that can be sent several times.
    pub fn all(&self, name: &str) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value, empty when it was not sent.
    pub fn text(&self, name: &str) -> &str {
        self.get(name).unwrap_or_default()
    }

    /// A whole number, or `default` when there is none that can be read.
    pub fn number(&self, name: &str, default: i64) -> i64 {
        self.text(name).trim().parse().unwrap_or(default)
    }

    /// A decimal number, or `None` when there is none that can be read.
    pub fn decimal(&self, name: &str) -> Option<f64> {
        self.text(name).trim().parse().ok()
    }

    /// The entries of a list that is separated by commas, without the blank ones.
    pub fn list(&self, name: &str) -> Vec<&str> {
        let entries = self.text(name).split(',').map(str::trim);
        entries.filter(|entry| !entry.is_empty()).collect()
    }
}

fn unescape(text: &str) -> Option<String> {
    percent_decode(&text.replace('+', " ")).map(|text| String::from_utf8_lossy(&text).into_owned())
}

/// Resolves every `%XX`, or gives `None` when a `%` starts no such escape.
pub(super) fn percent_decode(text: &str) -> Option<Cow<'_, [u8]>> {
    if !text.contains('%') {
        return Some(Cow::Borrowed(text.as_bytes()));
    }
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(if byte == b'%' {
            let mut digit = || char::from(rest.next()?).to_digit(16);
            (digit()? * 16 + digit()?) as u8
        } else {
            byte
        });
    }
    Some(Cow::Owned(bytes))
}
