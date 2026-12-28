//! What a cancellation costs, and what became of it.
//!
//! An amount the supplier did not state is `None` and never 0: "we do not know" shown as "nothing
//! comes back", or as "free", is a wrong promise to a customer.

use std::fmt;

use jiff::Timestamp;

use crate::Error;

/// The price of cancelling now.
#[derive(Clone, Debug, PartialEq)]
pub struct CancelQuote {
    pub penalty_amount: f64,
    /// `None` when the supplier stated a penalty and the refund cannot be derived from it.
    pub refund_amount: Option<f64>,
    pub currency: String,
    /// The end of free cancellation.
    pub deadline: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CancelResult {
    pub cancelled: bool,
    pub refund_amount: Option<f64>,
    /// What the supplier kept. `None` when it does not say, which is not the same as free.
    pub penalty_amount: Option<f64>,
    pub currency: String,
}

/// The price of cancelling one room now.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomCancelQuote {
    /// The room's place in the booking as it was made. Cancelling room 0 does not renumber room 1.
    pub room_index: usize,
    pub quote: CancelQuote,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoomsCancelQuote {
    /// The named rooms together: the refund is unknown as soon as one room's is, and the deadline is
    /// the earliest.
    pub total: CancelQuote,
    /// In the order of the rooms.
    pub rooms: Vec<RoomCancelQuote>,
}

/// What became of one named room.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomCancelOutcome {
    pub room_index: usize,
    /// It was cancelled before this call, so no money of this call belongs to it.
    pub already_cancelled: bool,
    pub result: CancelResult,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoomsCancelResult {
    /// The named rooms together.
    pub total: CancelResult,
    /// The supplier shows no live room left. `false` also when the booking was not read again.
    pub booking_cancelled: bool,
    pub rooms: Vec<RoomCancelOutcome>,
}

/// A cancellation of some rooms was sent and did not end cleanly. Every list holds places of rooms
/// as booked, in ascending order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartialCancel {
    /// Named rooms the supplier shows as cancelled.
    pub cancelled: Vec<usize>,
    /// Named rooms known to be live still.
    pub not_cancelled: Vec<usize>,
    /// Named rooms nobody has read back.
    pub unknown: Vec<usize>,
    /// Rooms nobody named, which were live before and are cancelled now.
    pub unexpected: Vec<usize>,
    /// For the log.
    pub cause: Option<Error>,
}

impl PartialCancel {
    /// The four lists in words, without the cause.
    #[must_use]
    pub fn rooms(&self) -> String {
        let list = |rooms: &[usize]| {
            let rooms: Vec<String> = rooms.iter().map(usize::to_string).collect();
            format!("[{}]", rooms.join(" "))
        };
        format!(
            "cancelled {}, not cancelled {}, unknown {}, unexpected {}",
            list(&self.cancelled),
            list(&self.not_cancelled),
            list(&self.unknown),
            list(&self.unexpected)
        )
    }
}

impl fmt::Display for PartialCancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rooms = self.rooms();
        write!(
            f,
            "supplier: result ambiguous: partial cancellation incomplete ({rooms})"
        )?;
        match &self.cause {
            Some(cause) => write!(f, ": {cause}"),
            None => Ok(()),
        }
    }
}

/// Why some rooms could not be cancelled.
///
/// [`Incomplete`](Self::Incomplete) is a variant of its own and not an [`Error`], so that it cannot
/// be taken for a refusal, whatever its cause was: a caller frees the rooms for another attempt
/// after a refusal, and must never do that for a booking this call may have changed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CancelRoomsError {
    #[error("{0}")]
    Incomplete(Box<PartialCancel>),
    #[error(transparent)]
    Failed(#[from] Error),
}
