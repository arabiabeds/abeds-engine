//! The error envelope of the partner API: `{"error":{"code","message","field","details"}}`.
//!
//! Every refusal an external caller reads is an [`ApiError`]. Its [`Code`] fixes the HTTP status,
//! its message is written for that caller, and `field` and `details` carry what a program acts on.
//! The message goes out word for word, so nothing that came from a lower layer (a database error, a
//! supplier's text) may be put into one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::json;

/// The closed list of error codes. Partners branch on these words, so a new situation gets a
/// message or a detail under an existing code, never a code of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    InvalidRequest,
    Unauthorized,
    Forbidden,
    /// A commercial refusal: the customer did not buy the module. `Forbidden` is about the caller's
    /// own rights.
    NotEntitled,
    NotFound,
    /// The supplier can never do this. It must never stand for an outage: a caller gives up after
    /// this one and tries again after the other.
    NotSupported,
    /// The request is well formed but the current state forbids it, so the caller changes the state
    /// or waits, instead of changing the request.
    Conflict,
    RuleViolation,
    RateLimited,
    Internal,
}

impl Code {
    /// `NotSupported` and `Conflict` share 409, `Forbidden` and `NotEntitled` share 403: only the
    /// code in the body tells them apart.
    pub fn status(self) -> u16 {
        match self {
            Self::InvalidRequest => 400,
            Self::Unauthorized => 401,
            Self::Forbidden | Self::NotEntitled => 403,
            Self::NotFound => 404,
            Self::NotSupported | Self::Conflict => 409,
            Self::RuleViolation => 422,
            Self::RateLimited => 429,
            Self::Internal => 500,
        }
    }
}

/// A refusal as the caller reads it. An empty `field` and empty `details` are left out of the body.
#[derive(Clone, Debug, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct ApiError {
    pub code: Code,
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub field: String,
    // Sorted, because Go writes a map's keys in order, and finished JSON, because the values have
    // different types.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    details: BTreeMap<String, Box<RawValue>>,
}

/// The error as it stands in an answer.
#[derive(Serialize)]
pub struct Envelope<'a> {
    pub error: &'a ApiError,
}

impl ApiError {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: String::new(),
            details: BTreeMap::new(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidRequest, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(Code::Unauthorized, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(Code::Forbidden, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(Code::NotFound, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(Code::Conflict, message)
    }

    /// A fault on our side. The text is fixed: the reader is outside the company, and a raw error
    /// can name tables and columns. The cause belongs in the log.
    pub fn internal() -> Self {
        Self::new(
            Code::Internal,
            "an internal error occurred; check the server logs for details",
        )
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = field.into();
        self
    }

    /// Adds one detail.
    ///
    /// # Panics
    ///
    /// If `value` cannot be written as JSON, which only a map without string keys causes.
    pub fn with_detail(mut self, key: impl Into<String>, value: &impl Serialize) -> Self {
        let value = json::to_raw(value).expect("an error detail is plain data");
        self.details.insert(key.into(), value);
        self
    }

    pub fn has_detail(&self, key: &str) -> bool {
        self.details.contains_key(key)
    }

    /// The seconds of the `Retry-After` header. They come from the detail `retry_after_sec`, so
    /// that header and body cannot disagree. Zero, or anything but a whole number, gives no header.
    pub fn retry_after(&self) -> Option<u64> {
        let seconds = self.details.get("retry_after_sec")?.get().parse().ok()?;
        (seconds > 0).then_some(seconds)
    }

    /// The answer body, ending with the newline Go's encoder writes.
    pub fn to_body(&self) -> Vec<u8> {
        json::to_body(&Envelope { error: self }).expect("an error is plain data")
    }
}
