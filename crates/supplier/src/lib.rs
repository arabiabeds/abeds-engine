//! The boundary between the engine and every hotel supplier: what a supplier can do, the values
//! that cross the boundary, and how a failure is classified.
//!
//! No supplier protocol is implemented in this repository: the integrations live in a library of
//! their own. The engine calls [`Supplier`] and sees only the types of this crate, whatever stands
//! behind it.
//!
//! # A booking, step by step
//!
//! ```text
//! search              offers, each with a State
//!   -> revalidate     the offer's State in, a Quote with its own State out
//!   -> create         the quote's State in, a Booking with a Reference out
//!   -> retrieve       the booking as the supplier sees it now
//!   -> cancellation_quote, cancel
//! ```
//!
//! # State
//!
//! Offers, quotes and references carry a State: the supplier's own JSON for the next step
//! (price-check links, availability context, booking ids). It is opaque to every other crate and it
//! is plain text, so whoever stores it or hands it to a client seals it first. Its format only
//! grows: a booking sealed years ago must still open, and as long as the Go service runs, both
//! services open what the other one sealed.
//!
//! # Several rooms
//!
//! [`SearchRequest::occupancy`] is the party, one entry per requested room. Suppliers answer it in
//! two ways:
//!
//! - Rapid prices the whole party at once: every offer books every room and
//!   [`Offer::room_indexes`] is empty.
//! - HyperGuest prices each requested room on its own: an offer names its room in
//!   [`Offer::room_indexes`], and [`MultiRoomBooker::revalidate_selection`] turns one offer per room
//!   into one quote that books as one reservation.
//!
//! # Failures
//!
//! [`Error`] says what a failure means for the caller, whichever supplier it came from. The one that
//! costs money when it is misread is [`ErrorKind::Ambiguous`]: the booking may exist, so it is
//! looked up and never simply made again. A failed create therefore always hands back what is known
//! about the booking ([`CreateFailure::reference`]).

mod booking;
mod cancel;
mod error;
mod offer;
mod status;
mod supplier;

pub use booking::{
    Address, Booking, BookingRequest, CreateFailure, Guest, Price, Reference, RoomDetailsChange, RoomGuest, RoomGuests,
    Snapshot,
};
pub use cancel::{
    CancelQuote, CancelResult, CancelRoomsError, PartialCancel, RoomCancelOutcome, RoomCancelQuote, RoomsCancelQuote,
    RoomsCancelResult,
};
pub use error::{Error, ErrorKind, Result};
pub use offer::{
    BedChoice, BedConfiguration, BedOption, Board, CancelPenalty, Confirmation, NonrefundableRange, Offer, Quote,
    QuoteRoom, Refundability, RevalidationRequest, RoomOccupancy, SearchRequest, TaxKind, TaxLine, TermsLink,
};
pub use status::{PaymentStatus, RoomStatus, Status};
pub use supplier::{MultiRoomBooker, RoomCanceller, RoomDetailsChanger, Supplier};
