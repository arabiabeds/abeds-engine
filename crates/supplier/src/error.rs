//! What a failed supplier call means for the caller.

use std::fmt;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// How a caller reacts to a failure, whichever supplier it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The offer, room or rate no longer exists: search again.
    OfferUnavailable,
    /// The offer exists, at another price or on other terms.
    OfferChanged,
    /// The supplier took the request and has not decided yet.
    Pending,
    /// The supplier refused (validation, business rule, bad state). The same request will not
    /// succeed later.
    Rejected,
    /// The supplier refused to cancel only some rooms. Nothing was cancelled.
    PartialCancelNotAllowed,
    /// The outcome is unknown: a timeout after the request left, an unreadable answer. The booking
    /// may exist, so it is looked up before anything else happens.
    Ambiguous,
    /// The supplier could not be reached, or failed before the request took effect. Safe to repeat.
    Unavailable,
    /// The search named more properties than one request takes. They are never silently cut.
    BatchTooLarge,
    /// The supplier has no such operation.
    NotSupported,
    /// A read broke off or its answer cannot be read, or a call failed before it was sent (no login to
    /// be had, an unusable State). A write that ends like this changed nothing: one that broke off
    /// after it was sent is [`Ambiguous`](Self::Ambiguous).
    Interrupted,
}

impl ErrorKind {
    fn text(self) -> &'static str {
        match self {
            Self::OfferUnavailable => "supplier: offer unavailable",
            Self::OfferChanged => "supplier: offer changed",
            Self::Pending => "supplier: pending",
            Self::Rejected => "supplier: rejected",
            Self::PartialCancelNotAllowed => "supplier: rejected: partial cancellation not allowed",
            Self::Ambiguous => "supplier: result ambiguous",
            Self::Unavailable => "supplier: unavailable",
            Self::BatchTooLarge => "supplier: property code batch exceeds the supplier limit",
            Self::NotSupported => "supplier: operation not supported",
            Self::Interrupted => "supplier: interrupted",
        }
    }
}

/// A failed supplier call. Its text carries the supplier's own words: it belongs in a log, never on
/// a customer's screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

impl Error {
    /// A failure described as `<kind>: <detail>`.
    pub fn new(kind: ErrorKind, detail: impl fmt::Display) -> Self {
        Self::verbatim(kind, format!("{}: {detail}", kind.text()))
    }

    /// A failure whose whole text is `message`: a supplier's own status line, for example.
    pub fn verbatim(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn rejected(detail: impl fmt::Display) -> Self {
        Self::new(ErrorKind::Rejected, detail)
    }

    pub fn ambiguous(detail: impl fmt::Display) -> Self {
        Self::new(ErrorKind::Ambiguous, detail)
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<ErrorKind> for Error {
    fn from(kind: ErrorKind) -> Self {
        Self::verbatim(kind, kind.text())
    }
}
