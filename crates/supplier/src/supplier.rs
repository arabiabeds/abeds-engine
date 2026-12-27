//! What a supplier can do.

use async_trait::async_trait;

use crate::{
    Booking, BookingRequest, CancelQuote, CancelResult, CancelRoomsError, CreateFailure, Offer, Quote, Reference,
    Result, RevalidationRequest, RoomDetailsChange, RoomsCancelQuote, RoomsCancelResult, SearchRequest, Snapshot,
    TermsLink,
};

/// One account at one supplier. Every supplier can do all of this; what only some can do hangs off
/// the accessors at the end.
#[async_trait]
pub trait Supplier: Send + Sync {
    /// The supplier's stable code in our data ("hyperguest").
    fn code(&self) -> &str;

    /// How many properties one search takes. More is an error, never a shorter search.
    fn max_codes_per_request(&self) -> usize;

    /// One search takes hotels of a single country (iOL).
    fn one_country_per_request(&self) -> bool {
        false
    }

    /// The supplier answers within [`SearchRequest::engine_timeout`] with what it has by then.
    fn honours_engine_timeout(&self) -> bool {
        false
    }

    /// The cancellation windows of a [`Quote`] hold for every room of it, each room's part being its
    /// share of the price (Rapid). For all others they only sum up what the rooms state themselves, so
    /// nothing may be derived from them.
    fn quote_windows_cover_rooms(&self) -> bool {
        false
    }

    /// A create with an unknown outcome is looked up for a while before it counts as failed (Rapid finds
    /// a new booking only after a minute and a half). For all others it fails at once.
    fn follows_up_unknown_creates(&self) -> bool {
        false
    }

    /// What a booking is called at the supplier when it was made with this key. Our staff looks for it there by this name
    /// when no answer to the create ever came. Some suppliers take only a short name, which is made from the key.
    fn lookup_key(&self, idempotency_key: &str) -> String {
        idempotency_key.to_owned()
    }

    /// The documents that must be shown with this supplier's rates, in the reader's language where there is one.
    /// `language` has two letters, or is empty when it is not known.
    fn terms_links(&self, _language: &str) -> Vec<TermsLink> {
        Vec::new()
    }

    async fn search(&self, request: &SearchRequest<'_>) -> Result<Vec<Offer>>;

    /// Asks for the current price and terms of one offer. `state` is the offer's, or that of an
    /// earlier quote: a booking confirms its quote once more right before it is made.
    async fn revalidate(&self, state: &[u8], request: &RevalidationRequest) -> Result<Quote>;

    /// Books a quote. The caller writes the attempt down first and looks up every
    /// [ambiguous](crate::ErrorKind::Ambiguous) one afterwards.
    async fn create(&self, state: &[u8], request: &BookingRequest) -> Result<Booking, Box<CreateFailure>>;

    /// `None` only when the supplier says that there is no such booking. A reference it cannot be
    /// asked about is an error: silence proves nothing.
    async fn retrieve(&self, reference: &Reference) -> Result<Option<Snapshot>>;

    /// What cancelling now would cost. Changes nothing.
    async fn cancellation_quote(&self, reference: &Reference) -> Result<CancelQuote>;

    async fn cancel(&self, reference: &Reference, reason: &str) -> Result<CancelResult>;

    fn multi_room(&self) -> Option<&dyn MultiRoomBooker> {
        None
    }

    fn room_canceller(&self) -> Option<&dyn RoomCanceller> {
        None
    }

    fn room_details(&self) -> Option<&dyn RoomDetailsChanger> {
        None
    }
}

/// A supplier that prices each requested room on its own and still books them as one reservation.
#[async_trait]
pub trait MultiRoomBooker: Send + Sync {
    /// Confirms one offer per requested room in one call and adds them up to one quote, whose State
    /// books every room at once.
    ///
    /// `states` are offers' States, or the one State of an earlier selection. They must cover the
    /// requested rooms 0 to N-1 exactly once, at one hotel for one stay. Whether the selection is
    /// what the customer chose is for the caller to know.
    async fn revalidate_selection(&self, states: &[&[u8]], request: &RevalidationRequest) -> Result<Quote>;
}

/// A supplier that cancels some rooms of a booking and keeps the others.
///
/// Rooms are named by their place in the booking as it was made. No rooms, a room twice or a room
/// the booking does not have is refused before the supplier is asked. Naming every room cancels the
/// booking as [`Supplier::cancel`] does.
///
/// The reference does not change, so the caller remembers which rooms are gone already and names
/// the rest to cancel the rest.
#[async_trait]
pub trait RoomCanceller: Send + Sync {
    async fn cancellation_quote_rooms(&self, reference: &Reference, rooms: &[usize]) -> Result<RoomsCancelQuote>;

    async fn cancel_rooms(
        &self,
        reference: &Reference,
        rooms: &[usize],
        reason: &str,
    ) -> Result<RoomsCancelResult, CancelRoomsError>;
}

/// A supplier that changes a booked room's guest or special request online (Rapid). For all others
/// such a change goes by e-mail.
#[async_trait]
pub trait RoomDetailsChanger: Send + Sync {
    /// After an error nothing counts as changed.
    async fn change_room_details(&self, reference: &Reference, change: &RoomDetailsChange) -> Result<()>;
}
