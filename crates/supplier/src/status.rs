//! One vocabulary for the state of a booking. The supplier's own word always travels next to it.
//!
//! | Status | Juniper reservation | Juniper item | HyperGuest | Rapid room |
//! |---|---|---|---|---|
//! | quoted | QUO | AV | | |
//! | pending payment | TAR, unpaid | | | held itinerary (resume link, no rooms) |
//! | pending | | | Pending | pending |
//! | on request | PRE, PDI | RQ | on_request | |
//! | confirmed | PAG, CON | OK | Confirmed | booked |
//! | rejected | | SO | Rejected | |
//! | failed | | | Failed | |
//! | cancelled | CAN, CAC | CA | Cancelled | canceled |
//! | replaced | | RP | | |
//!
//! A penalty is an amount and not a state: Juniper's "cancelled with charges" (CAC) is cancelled,
//! with a penalty above zero.

/// The state of a booking, or of one room of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    /// A priced option. Nothing is held.
    Quoted,
    /// Inventory is held until we pay or resume.
    PendingPayment,
    /// Sent, outcome not known yet. Only the supplier's system has to decide.
    Pending,
    /// A person at the hotel or the supplier has to accept it.
    OnRequest,
    /// Binding, paid or not.
    Confirmed,
    /// The supplier declined. Nothing is held.
    Rejected,
    /// A technical failure. There is no booking.
    Failed,
    CancellationPending,
    /// The cancellation failed and the supplier's state is uncertain: a person has to look.
    CancellationFailed,
    Cancelled,
    /// Rooms only: another room took its place.
    Replaced,
    /// A word we do not know. It may well be a live booking under a new name.
    Unknown,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quoted => "quoted",
            Self::PendingPayment => "pending_payment",
            Self::Pending => "pending",
            Self::OnRequest => "on_request",
            Self::Confirmed => "confirmed",
            Self::Rejected => "rejected",
            Self::Failed => "failed",
            Self::CancellationPending => "cancellation_pending",
            Self::CancellationFailed => "cancellation_failed",
            Self::Cancelled => "cancelled",
            Self::Replaced => "replaced",
            Self::Unknown => "unknown",
        }
    }

    /// Holds inventory at the supplier, or may still hold it.
    pub fn is_live(self) -> bool {
        matches!(
            self,
            Self::PendingPayment
                | Self::Pending
                | Self::OnRequest
                | Self::Confirmed
                | Self::CancellationPending
                | Self::CancellationFailed
        )
    }

    /// The supplier has nothing left to do. A confirmed booking can still be cancelled later.
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Self::Confirmed | Self::Rejected | Self::Failed | Self::Cancelled | Self::Replaced
        )
    }
}

/// What the supplier says about payment, which is independent of the booking's [`Status`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaymentStatus {
    /// The supplier reports payment, and what it said is not clear.
    Unknown,
    Unpaid,
    Paid,
    Failed,
}

impl PaymentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Unpaid => "unpaid",
            Self::Paid => "paid",
            Self::Failed => "payment_failed",
        }
    }
}

/// One room of a booking, for suppliers that report rooms.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomStatus {
    /// The supplier's id of the room, empty when it has none.
    pub id: String,
    pub status: Status,
    pub supplier_status: String,
    /// The hotel's own confirmation of this room.
    pub hotel_confirmation_number: Option<String>,
    /// The bed option booked for this room (Rapid).
    pub bed_group_id: Option<String>,
}
