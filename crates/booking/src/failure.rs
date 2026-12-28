//! Why a quote or a booking did not come about, and what the client is told about it.
//!
//! The client reads fixed sentences only. What a supplier or the database said goes into the log,
//! because it can name accounts, tables and contracts.

use abeds_foundation::error::{ApiError, Code};
use abeds_supplier::ErrorKind;
use jiff::SignedDuration;

use crate::retry::UNKNOWN_RETRY;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The offer is gone, or it never was this client's. Both get the same answer.
    OfferUnavailable,
    /// The offer is there, but not as the client named it or at other terms.
    OfferChanged,
    /// Several rates that cannot be booked together. The text tells the client how to choose others.
    Selection(String),
    /// The supplier has not decided yet.
    Pending,
    /// The supplier decided against it.
    Rejected,
    /// Another create is booking the same quote. Its outcome is there to be read after a while.
    Running { retry_after: SignedDuration },
    /// The supplier was told to book and nobody knows whether it did. It is being looked up, and the
    /// client reads the outcome like that of a running create.
    Unknown,
    /// As before, but for a supplier where the create counts as failed. Whether there is a booking is
    /// settled by our operations.
    Ambiguous,
    /// The supplier or our own side did not work.
    Unavailable,
}

impl From<Failure> for ApiError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::OfferUnavailable => Self::not_found("the selected offer is no longer available"),
            Failure::OfferChanged => Self::conflict("the selected offer changed; request a new quote"),
            Failure::Selection(message) => Self::conflict(message).with_field("rate_ids"),
            Failure::Pending => Self::conflict("the supplier is still processing this request"),
            Failure::Rejected => Self::new(Code::RuleViolation, "the supplier rejected this request"),
            Failure::Running { retry_after } => running(retry_after),
            Failure::Unknown => running(UNKNOWN_RETRY),
            Failure::Ambiguous | Failure::Unavailable => Self::internal(),
        }
    }
}

/// A failure of the database, for a client that is told which step it was.
pub(crate) fn failed(step: &str, error: &abeds_db::Error) -> ApiError {
    tracing::error!(%error, "{step}");
    ApiError::new(Code::Internal, format!("{step}; check the server logs for details"))
}

fn running(retry_after: SignedDuration) -> ApiError {
    let message = "a booking with this prebook_token (hold_token) is already in progress; retry the same request \
                   later to read its outcome";
    ApiError::conflict(message)
        .with_detail("reason", &"booking_in_progress")
        .with_detail("retry_after_sec", &retry_after.as_secs().max(1))
}

impl From<abeds_supplier::Error> for Failure {
    fn from(error: abeds_supplier::Error) -> Self {
        tracing::error!(%error, "a supplier did not do what it was asked");
        match error.kind() {
            ErrorKind::OfferUnavailable => Self::OfferUnavailable,
            ErrorKind::OfferChanged => Self::OfferChanged,
            ErrorKind::Pending => Self::Pending,
            ErrorKind::Rejected | ErrorKind::PartialCancelNotAllowed => Self::Rejected,
            ErrorKind::Ambiguous => Self::Ambiguous,
            ErrorKind::Unavailable | ErrorKind::BatchTooLarge | ErrorKind::NotSupported | ErrorKind::Interrupted => {
                Self::Unavailable
            }
        }
    }
}

impl From<abeds_db::Error> for Failure {
    fn from(error: abeds_db::Error) -> Self {
        tracing::error!(%error, "the database did not do what it was asked");
        Self::Unavailable
    }
}
