//! What a client does with a rate it found. [`BookingService`] is all a transport needs.
//!
//! ```text
//! rate id of a search -> quote    the supplier confirms the price      -> a token, good for one booking
//! token               -> create   the supplier books                   -> a booking
//! ```
//!
//! A quote goes through these steps:
//!
//! ```text
//! request -> stay        the names and dates of the request, or those of the offer behind the rate id
//!         -> selection   the offers priced together: one supplier, one hotel, every room exactly once
//!         -> confirmed   what the supplier says now, in the words of our own documents
//!         -> rooms       every room with its price and its terms, as the hold and the booking keep it
//!         -> hold        the price kept under a token
//! ```
//!
//! A create goes through these:
//!
//! ```text
//! request -> guests      the people, or "Test Test"
//!         -> retry       the answer to a create that was sent before
//!         -> live        the hold, our cost, the attempt, the supplier, the outcome
//! ```
//!
//! A test credential goes the same way up to the supplier, who is not asked: the price of the search
//! stands for the answer. Its quotes are only remembered, because nothing of a test is stored.
//!
//! Afterwards the booking is there to be read and corrected (`booked`), and to be given back as a whole or
//! room by room (`cancel`), for what our own terms leave of its price (`refund`). Moving it to another stay
//! (`change`) is a create followed by a cancellation. Smaller wishes are passed on to the supplier
//! (`change_request`), and there is a conversation about it (`messages`). What the supplier has to say of its
//! own accord changes the booking too (`supplier_notice`), and so does what our operators arrange outside of
//! the platform (`back_office`). What only they can settle with a supplier is brought to them in Salesforce
//! (`escalations`). A client whose own server listens is told about
//! everything that happens to a booking (`events`).

mod amounts;
pub mod back_office;
mod booked;
mod cancel;
mod change;
mod change_request;
mod confirmed;
mod create;
mod credit;
mod escalations;
mod events;
mod failure;
mod follow_up;
mod guests;
mod ledger;
mod live;
mod margin;
mod messages;
pub mod post;
mod price_change;
mod quote;
mod refund;
mod retry;
mod rooms;
mod selection;
mod stay;
mod supplier_notice;
mod test_bookings;
mod test_mode;

use std::sync::Arc;

use abeds_db::bookings::Booking;
use abeds_db::change_requests::ChangeRequest;
use abeds_foundation::error::ApiError;
use abeds_foundation::seal::Sealer;
use abeds_foundation::shelf::Shelf;
use abeds_search::SearchService;
use abeds_sessionlog::Recorder;
use jiff::Timestamp;
use serde_json::value::RawValue;

use crate::test_bookings::REMEMBERED;
use crate::test_mode::TestHold;

pub use amounts::{TaxTotals, tax_totals};
pub use booked::{GuestChange, Itinerary, Notice, Notices, UpdateRequest, Updated};
pub use cancel::{
    CancelTerms, Cancelled, CancelledRooms, RoomLine, SupplierRefund, listed_rooms, refusal as cancel_refusal,
    selected_rooms,
};
pub use change::{
    ChangePreview, Changed, Changes, LinkedEnding, LinkedStay, NewStay, PreviewRequest, Refusal, StayChange, rooms_left,
};
pub use change_request::{ChangeRequested, ChangeRequests, NewChangeRequest, WantedGuest};
pub use create::{CreateRequest, Created};
pub use escalations::Escalations;
pub use guests::{Address, Guest, RoomGuests};
pub use messages::{MessageSent, Messages, NewMessage};
pub use quote::{Quote, QuoteRequest, SaleCeiling};
pub use refund::{Convert, Sold, Step, active_total, schedule, share_at};
pub use stay::is_shown_in;
pub use supplier_notice::{Effect, Received, Simulation};

/// Quotes and books the offers of a search, and looks after the bookings. One per process, like the search
/// whose offers it reads.
pub struct BookingService {
    pub search: Arc<SearchService>,
    /// Seals what a supplier needs to book, because it is stored.
    pub sealer: Sealer,
    partner_view: PartnerView,
    test_holds: Shelf<TestHold>,
    test_bookings: Shelf<Itinerary>,
    /// Refuses a change that would cost the client money. Without it the preview only says so.
    pub guards_changes: bool,
    /// Where our operations read what is asked of suppliers by e-mail. Replies go to the first address.
    pub operations_mail: Vec<String>,
    /// Who is told by e-mail that a supplier charges more than it had confirmed.
    pub price_dispute_mail: Vec<String>,
    /// `None` when Salesforce is not set up. What our operations have to settle waits in the database then.
    pub escalations: Option<Escalations>,
    /// `Timestamp::now`, except in a test.
    pub clock: fn() -> Timestamp,
}

impl BookingService {
    pub fn new(search: Arc<SearchService>, sealer: Sealer, partner_view: PartnerView) -> Self {
        Self {
            search,
            sealer,
            partner_view,
            test_holds: Shelf::new(20_000),
            test_bookings: Shelf::new(REMEMBERED),
            guards_changes: false,
            operations_mail: Vec::new(),
            price_dispute_mail: Vec::new(),
            escalations: None,
            clock: Timestamp::now,
        }
    }
}

/// What we store in the words of the partner API, for the events a client is sent.
#[derive(Clone, Copy)]
pub struct PartnerView {
    pub booking: fn(&Booking) -> Box<RawValue>,
    pub change_request: fn(&ChangeRequest) -> Box<RawValue>,
}

/// Who quotes, books and looks after the bookings.
#[derive(Clone)]
pub struct Buyer {
    /// The same as in the search: another tenant's offer is not found.
    pub tenant: String,
    /// The API key, which owns the bookings and pays for them. `None` for the portal: its operators act
    /// for everybody, and what they book belongs to no client.
    pub client_id: Option<String>,
    /// The person behind a session of the portal.
    pub portal_user: Option<PortalUser>,
    /// Somebody of the agency linked to this client who acts in its place. Only our records name them.
    pub stand_in: Option<String>,
    /// A test credential. No supplier is asked and nothing is stored for it.
    pub is_test: bool,
    /// An agency of the retail site. Its whole chain is charged in the retail ledger before a create gets here, so
    /// no credit is checked again.
    pub is_agency: bool,
    pub recorder: Option<Recorder>,
}

#[derive(Clone, Debug)]
pub struct PortalUser {
    pub name: String,
    pub is_operator: bool,
}

impl Buyer {
    /// An agency of the retail site. `tenant` is what its searches run as, and its bookings belong to a client of this
    /// name.
    #[must_use]
    pub fn agency(tenant: String, recorder: Option<Recorder>) -> Self {
        Self {
            client_id: Some(tenant.clone()),
            tenant,
            portal_user: None,
            stand_in: None,
            is_test: false,
            is_agency: true,
            recorder,
        }
    }

    /// The agency that is linked to a client, as that client. `stand_in` is who acts, when something is done.
    #[must_use]
    pub fn client(key: String, stand_in: Option<String>, recorder: Option<Recorder>) -> Self {
        Self {
            stand_in,
            is_agency: false,
            ..Self::agency(key, recorder)
        }
    }

    /// A test credential and the portal book as "Test Test".
    fn books_test_guests(&self) -> bool {
        self.is_test || self.client_id.is_none()
    }
}

/// Runs work to its end, whatever the client does. When it hangs up in the middle, its request is dropped,
/// but the supplier may have booked or cancelled by then, and that has to be written down.
pub async fn to_the_end<T: Send + 'static>(
    work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
) -> Result<T, ApiError> {
    abeds_db::to_the_end(work).await.unwrap_or_else(|error| {
        tracing::error!(%error, "work that a client waits for ended without an answer");
        Err(ApiError::internal())
    })
}
