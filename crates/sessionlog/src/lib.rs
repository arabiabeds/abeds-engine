//! The session log: every request a client makes and every supplier call behind it, kept together
//! from the search to the booking and its cancellation.
//!
//! The files are the Go service's: either service reads what the other wrote.
//!
//! ```text
//! request  -> Recorder -> Exchange (one per supplier call) -> redact -> queue
//! writer   -> queue -> compress, encrypt -> day file and catalog
//! upkeep   -> Store::maintain (delete old days, keep booked sessions), Store::backup
//! ```
//!
//! A session is a series of steps, one per client request, and each step has entries: what the
//! client sent and got, what the supplier was asked and answered. The log never decides about a
//! request. A lost entry is logged and counted, and the request goes on.
//!
//! Bodies hold guest names and supplier prices. Credentials and card data are cut out before an
//! entry reaches the queue, and what is left is encrypted on disk.

use std::fmt;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::{Map, Value};

mod exchange;
mod recorder;
pub mod redact;
pub mod step;
pub mod store;

pub use exchange::{Exchange, SupplierAccount, operation_name};
pub use recorder::Recorder;
pub use store::Store;

/// The header, and the gRPC metadata key, that names a session: sent to continue one, and answered
/// with the one that was used.
pub const HEADER: &str = "x-abeds-session";

/// Free fields of an entry or a session, stored as a JSON object.
pub type Meta = Map<String, Value>;

/// What the client was doing. The names are stored, and the Go service reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Searching and quoting. It becomes `Booking` with the first booking.
    Shopping,
    Booking,
    Cancellation,
    /// Asking what a cancellation would cost. Nothing is cancelled, so it must not look like a
    /// `Cancellation` in the list.
    CancelQuote,
    Rebook,
    Change,
    Update,
    Messaging,
    Webhook,
    Backoffice,
    /// A command that records its supplier calls.
    Sweep,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Shopping,
        Self::Booking,
        Self::Cancellation,
        Self::CancelQuote,
        Self::Rebook,
        Self::Change,
        Self::Update,
        Self::Messaging,
        Self::Webhook,
        Self::Backoffice,
        Self::Sweep,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shopping => "shopping",
            Self::Booking => "booking",
            Self::Cancellation => "cancellation",
            Self::CancelQuote => "cancel_quote",
            Self::Rebook => "rebook",
            Self::Change => "change",
            Self::Update => "update",
            Self::Messaging => "messaging",
            Self::Webhook => "webhook",
            Self::Backoffice => "backoffice",
            Self::Sweep => "sweep",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// Which of the four messages of an exchange an entry is, or a note between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    ClientRequest,
    ClientResponse,
    SupplierRequest,
    SupplierResponse,
    /// A decision, without a body.
    Note,
}

impl EntryKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClientRequest => "client_request",
            Self::ClientResponse => "client_response",
            Self::SupplierRequest => "supplier_request",
            Self::SupplierResponse => "supplier_response",
            Self::Note => "note",
        }
    }
}

/// How a booking is tied to a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Created,
    /// The session acted on a booking that was there before.
    Touched,
}

impl Relation {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Touched => "touched",
        }
    }
}

/// Who starts a session, and what for.
#[derive(Clone, Debug)]
pub struct NewSession {
    pub kind: Kind,
    /// The commerce tenant. Only the same one may continue the session.
    pub principal: String,
    /// The partner client, or empty for a portal user.
    pub client_id: String,
    /// Zero when the caller works in no organization.
    pub organization_id: i64,
}

/// One line of a session. The body must already be redacted: nothing after this point looks into
/// it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub at: Timestamp,
    pub kind: EntryKind,
    pub name: String,
    pub supplier: String,
    /// The HTTP status, or zero.
    pub status: u16,
    pub duration_ms: i64,
    pub content_type: String,
    /// The length of the whole body, also when only its start is kept.
    pub size: usize,
    pub is_truncated: bool,
    pub meta: Meta,
    pub body: Vec<u8>,
}

impl Entry {
    #[must_use]
    pub fn new(kind: EntryKind, name: impl Into<String>, meta: Meta) -> Self {
        Self {
            at: Timestamp::now(),
            kind,
            name: name.into(),
            supplier: String::new(),
            status: 0,
            duration_ms: 0,
            content_type: String::new(),
            size: 0,
            is_truncated: false,
            meta,
            body: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_body(mut self, body: Vec<u8>, content_type: &str) -> Self {
        self.size = body.len();
        self.body = body;
        content_type.clone_into(&mut self.content_type);
        self
    }
}

/// `ses_<day it started>_<32 hex digits>`. The day says which file the session is in.
///
/// An id is not a secret and proves nothing. Continuing a session also takes its principal.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(String);

impl SessionId {
    #[must_use]
    pub fn mint(at: Timestamp) -> Self {
        let day = at.to_zoned_datetime(TimeZone::UTC).date().strftime("%Y%m%d");
        Self(format!("ses_{day}_{}", hex::encode(rand::random::<[u8; 16]>())))
    }

    /// Reads an id from outside, or `None` when no service made it. A client can send any text as
    /// the header, and the id picks the file that is opened, so nothing else becomes a `SessionId`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (_, random) = Self::split(text)?;
        let is_random = random.len() == 32 && random.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        is_random.then(|| Self(text.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The day the session started, in UTC. It stays the same for every later step, so a session is
    /// never spread over two day files.
    #[must_use]
    pub fn day(&self) -> Date {
        Self::split(&self.0).expect("an id is made with its day").0
    }

    fn split(text: &str) -> Option<(Date, &str)> {
        let (day, random) = text.strip_prefix("ses_")?.split_once('_')?;
        if day.len() != 8 || !day.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let date = Date::new(day[..4].parse().ok()?, day[4..6].parse().ok()?, day[6..].parse().ok()?);
        Some((date.ok()?, random))
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
