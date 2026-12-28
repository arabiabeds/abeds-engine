//! Making a booking and reading it back.

use crate::{BedChoice, CancelPenalty, Error, NonrefundableRange, PaymentStatus, RoomStatus, Status};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Address {
    pub line1: String,
    pub city: String,
    pub state_province: String,
    pub postal_code: String,
    pub country_code: String,
}

/// The lead guest. Title (`MR`, `MRS`, `MS`) and birth date (`YYYY-MM-DD`) may be empty; a supplier
/// that requires them has a configured default, and refuses the booking without one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guest {
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub phone: String,
    pub address: Address,
    pub title: String,
    pub birth_date: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomGuest {
    pub first_name: String,
    pub last_name: String,
    pub title: String,
    pub birth_date: String,
}

/// Who sleeps in a requested room: the adults first, then the children in the order of the ages the
/// search named.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomGuests {
    pub room_index: usize,
    pub guests: Vec<RoomGuest>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookingRequest {
    pub guest: Guest,
    pub special_instructions: String,
    /// Our booking reference. The supplier stores it, so a create with an unknown outcome can be
    /// matched to a booking later.
    pub idempotency_key: String,
    /// Occupants the caller knows by name. The names of all others are derived from the lead guest.
    pub rooms: Vec<RoomGuests>,
}

/// How a booking is found again at the supplier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reference {
    /// The supplier's booking id.
    pub id: Option<String>,
    /// Our reference as the supplier stored it.
    pub lookup_key: Option<String>,
    /// What retrieve and cancel need besides the id. Empty when the supplier never answered.
    pub state: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Price {
    pub amount: f64,
    pub currency: String,
}

/// A booking the supplier accepted, now or on request.
#[derive(Clone, Debug, PartialEq)]
pub struct Booking {
    pub reference: Reference,
    pub status: Status,
    /// The supplier's own word.
    pub supplier_status: String,
    /// `None` when the supplier does not report payment.
    pub payment_status: Option<PaymentStatus>,
    /// The hotel's own confirmation, when the supplier already has it.
    pub hotel_confirmation_number: Option<String>,
    /// The price the answer confirmed. Above the price we booked at, it is a price dispute.
    pub price: Option<Price>,
    pub bed: Option<BedChoice>,
    /// The answer as it came.
    pub raw: Vec<u8>,
}

/// A create that did not end in a booking we can rely on.
///
/// The reference is never dropped. [`Reference::lookup_key`] is always there, and once the supplier
/// named the booking so are its id and a State that retrieve and cancel can read. An
/// [ambiguous](crate::ErrorKind::Ambiguous) failure is looked up with it; a refusal with an id means
/// that the supplier itself declined the booking it named.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{error}")]
pub struct CreateFailure {
    #[source]
    pub error: Error,
    pub reference: Reference,
    /// `None` when the supplier stated no status.
    pub status: Option<Status>,
    pub supplier_status: String,
}

/// A failure before anything was sent: there is no reference to keep.
impl From<Error> for Box<CreateFailure> {
    fn from(error: Error) -> Self {
        Self::new(CreateFailure {
            error,
            reference: Reference::default(),
            status: None,
            supplier_status: String::new(),
        })
    }
}

/// A booking as the supplier sees it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub reference: Reference,
    pub status: Status,
    /// The supplier's word for the whole booking, empty when it reports only rooms.
    pub supplier_status: String,
    pub payment_status: Option<PaymentStatus>,
    /// The booking is live and some of its rooms are not.
    pub partially_cancelled: bool,
    pub rooms: Vec<RoomStatus>,
    pub hotel_confirmation_number: Option<String>,
    pub property_id: Option<String>,
    pub checkin: String,
    pub checkout: String,
    pub lead_guest: String,
    pub total_amount: f64,
    pub currency: String,
    pub cancel_penalties: Vec<CancelPenalty>,
    pub bed: Option<BedChoice>,
    pub nonrefundable_ranges: Vec<NonrefundableRange>,
    /// The answer as it came, for audit.
    pub raw: Vec<u8>,
}

/// A small change of a booked room, applied online by a supplier that can.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomDetailsChange {
    pub room_index: usize,
    /// Empty names leave the name alone.
    pub given_name: String,
    pub family_name: String,
    /// `None` leaves the request alone, an empty text removes it.
    pub special_request: Option<String>,
}
