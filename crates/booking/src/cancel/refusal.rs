//! Why a cancellation is refused, in words that are the same wherever it was asked for: at the platform, or on the site
//! of an agency, which checks its own booking first.

use abeds_foundation::error::{ApiError, Code};

use crate::cancel::answer::numbered;

/// The detail that says whether a supplier may have cancelled although the answer is an error.
const OUTCOME: &str = "cancellation_outcome";

/// A refusal with a reason that a program can read.
pub(super) fn refused(code: Code, message: impl Into<String>, reason: &str) -> ApiError {
    ApiError::new(code, message).with_detail("reason", &reason)
}

/// Another cancellation was faster than this one. `message` says what that means for the caller.
#[must_use]
pub fn overtaken(message: &str) -> ApiError {
    refused(Code::Conflict, message, "cancellation_in_progress")
}

/// As long as the hotel has not confirmed, there is nothing it could keep a part of.
#[must_use]
pub fn awaits_confirmation() -> ApiError {
    let message = "a booking that awaits the hotel's confirmation cannot be partly cancelled; cancel the whole \
                   booking instead";
    refused(Code::Conflict, message, "booking_pending_confirmation")
}

/// The booking is one price for all its rooms, or its supplier takes no single room back.
#[must_use]
pub fn not_by_room() -> ApiError {
    let message = "cancelling only some rooms is not supported for this booking";
    refused(Code::NotSupported, message, "partial_cancellation_not_supported").with_field("room_indexes")
}

#[must_use]
pub fn already_cancelled(rooms: &[i64]) -> ApiError {
    let message = format!(
        "{} already cancelled; nothing was changed",
        numbered(rooms, "is", "are")
    );
    refused(Code::Conflict, message, "already_cancelled").with_detail("room_indexes", &rooms)
}

/// An error after which nobody must believe that nothing happened.
pub(super) fn may_be_cancelled(error: ApiError) -> ApiError {
    error.with_detail(OUTCOME, &"unknown")
}

/// Whether the supplier may have cancelled although this is the answer.
#[must_use]
pub fn is_outcome_unknown(error: &ApiError) -> bool {
    error.has_detail(OUTCOME)
}
