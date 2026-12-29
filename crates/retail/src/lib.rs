//! The booking product for travel agencies. [`RetailService`] is all its web site needs.
//!
//! An agency sells to its own customers and may have agencies below it, which may have their own. What an agency
//! pays goes up that chain: every level owes the one above it, and the root owes us.
//!
//! Two rules hold everywhere:
//!
//! - An agency sees itself and what is below it. Anything else does not exist for it: the answer is the same as for
//!   an id nobody has, or any agency could find out who else is a customer.
//! - What the agency above earns on it is hidden from it.
//!
//! Every function takes the signed-in user and checks what they may do before it changes or tells anything. Our own staff
//! sees the agencies from the other side, through an [`OperatorDesk`].
//!
//! A refusal is an [`ApiError`] inside the error, with its own status; everything else is a fault on our side, and the
//! caller is not told what it is.

mod agencies;
mod api_bookings;
mod bookings;
mod cases;
mod client_link;
mod clients;
mod credit;
mod disputes;
mod documents;
mod input;
mod invoices;
mod letters;
mod logos;
mod offers;
mod on_behalf;
mod operator;
mod partner_keys;
mod payments;
mod pricing;
mod quote;
mod reports;
mod search;
mod settings;
mod support;
mod taxes;
mod terms;
mod users;
mod wording;

use std::sync::Arc;

use abeds_auth::client::{Clients, Mode};
use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_booking::BookingService;
use abeds_db::retail_agencies::{self, Agency, Reach};
use abeds_db::{Error, Result};
use abeds_foundation::error::ApiError;
use abeds_foundation::shelf::Shelf;
use abeds_payments::Gateway;
use abeds_search::SearchService;
use jiff::Timestamp;
use laravel::container::Registrar;

pub use agencies::{AgencyChange, NewAgency, OperatedAgency};
pub use api_bookings::{
    ApiAccess, ApiAvailability, ApiBooking, ApiBookingList, ApiCancelTerms, ApiCancelled, ApiChange, ApiChangeRequests,
    ApiCounts, ApiGuest, ApiRoom, ApiRoomLine, ApiRoomTerms, ApiSummary, ApiTotal,
};
pub use bookings::{
    BookedRoom, BookingList, BookingPage, CancelPage, CancelRequest, CancelledByRoom, ChainLevel, ChangePage,
    LeadGuest, NewBooking, NewStay, Remaining, RoomLine, Settlement,
};
pub use cases::{CaseOwners, Cases};
pub use client_link::{Candidates, LinkForm, LinkView, Preview};
pub use clients::{ClientAccount, ClientForm, ClientPaymentForm};
pub use credit::NewPayment;
pub use disputes::{Complaint, DisputePage, FollowedDispute, NewEvidence, WantedDisputes};
pub use documents::{Document, Paper, Placed, Sheet, Text, Upload};
pub use invoices::{INVOICE_DUE_AFTER, InvoiceForm, InvoicedBooking, MAX_INVOICE};
pub use letters::{OfferDelivery, VoucherShare};
pub use offers::{LineTerms, NewLines, OfferPage, OfferText};
pub use on_behalf::{
    BookedFor, BookedOnBehalf, BookingOnBehalf, BookingOwner, CreditLevel, QuoteOnBehalf, QuotedOnBehalf,
};
pub use operator::OperatorDesk;
pub use partner_keys::{KeyForm, KeyView, NewKeyForm};
pub use payments::{CardPage, CardToken, NewCardPayment, PaymentOptions, PaymentPage};
pub use pricing::Price;
pub use quote::{CreditCheck, NewQuote, QuotePage};
pub use reports::{AgencyReport, Balance, CurrencyTotal, Export, Period, Report};
pub use search::{
    BedOption, Destination, Event, Found, Hotel, HotelPage, HotelPolicies, HotelRooms, MapBox, NearbyPlace, Occupancy,
    Rate, Reading, Room, RoomPhotos, SearchInput, SearchResult, UnavailableRoom, Updates, session_summary,
};
pub use settings::{SettingsChange, SettingsPage};
pub use support::{Action, Assistant, ChatAnswer, ChatMessage, ConversationPage, HOURLY_LIMIT, TicketForm, TicketPage};
pub use taxes::{TaxItem, Taxes};
pub use terms::CancelStep;
pub use users::{NewUser, UserChange};

pub struct RetailService {
    /// Has the exchange rates, and has to know a new agency before that agency can search.
    pub search: Arc<SearchService>,
    /// Quotes and books as the agency.
    pub bookings: Arc<BookingService>,
    clock: fn() -> Timestamp,
    searches: search::Runs,
    /// What operators searched as an agency, and can quote for it.
    adopted: search::Runs,
    /// By the user who asked for them.
    quotes: Shelf<quote::Kept>,
    /// `None` when no card can be taken here.
    cards: Option<payments::Cards>,
    /// The keys of the partner API. They tell whether the client linked to an agency can buy, and our staff looks after
    /// them.
    clients: Arc<Clients>,
    /// `None` when questions only become tickets.
    assistant: Option<Assistant>,
    /// `None` when somebody else brings the disputes and tickets to our staff, or nobody.
    cases: Option<Cases>,
    /// Where our staff opens a Case. Empty when we do not know.
    case_site: String,
}

/// How many quotes can wait for their booking. They are in memory, and each is good for some minutes.
const MAX_QUOTES: usize = 500;

impl RetailService {
    /// `clock` tells the time for everything but how long something takes.
    #[must_use]
    pub fn new(search: Arc<SearchService>, bookings: Arc<BookingService>, clock: fn() -> Timestamp) -> Self {
        Self {
            searches: search::Runs::of_agents(search.kept_offers()),
            adopted: search::Runs::of_operators(search.kept_offers()),
            search,
            bookings,
            clock,
            quotes: Shelf::new(MAX_QUOTES),
            cards: None,
            clients: Arc::default(),
            assistant: None,
            cases: None,
            case_site: String::new(),
        }
    }

    /// Takes cards too. `site` is the address of the retail site, for a bank that sends the browser back.
    #[must_use]
    pub fn with_cards(mut self, gateway: Arc<dyn Gateway>, site: &str) -> Self {
        self.cards = Some(payments::Cards::new(gateway, site));
        self
    }

    /// Knows the credentials of the partner API.
    #[must_use]
    pub fn with_clients(mut self, clients: Arc<Clients>) -> Self {
        self.clients = clients;
        self
    }

    /// Whether a client with this key can buy here: the key works, and is not for trying things out.
    pub(crate) fn has_live_key(&self, key: &str) -> bool {
        let credential = self.clients.find(key);
        credential.is_some_and(|credential| credential.mode == Mode::Live)
    }

    #[must_use]
    pub fn with_assistant(mut self, assistant: Assistant) -> Self {
        self.assistant = Some(assistant);
        self
    }

    /// Brings the disputes and tickets to our staff.
    #[must_use]
    pub fn with_cases(mut self, cases: Cases) -> Self {
        self.cases = Some(cases);
        self
    }

    /// Knows where our staff opens a Case, whoever brought it there.
    #[must_use]
    pub fn with_case_site(mut self, site: &str) -> Self {
        site.trim_end_matches('/').clone_into(&mut self.case_site);
        self
    }
}

/// Brings the texts of what we write to agencies and their guests, in every language but English, and the look of our
/// e-mails.
pub fn register(services: &mut Registrar) {
    services.views().namespace("retail", laravel::embed!("views"));
    services.translations(laravel::embed!("lang"));
}

fn refused(error: ApiError) -> Error {
    Error::new(error.code.status(), error)
}

fn require(who: &RetailPrincipal, permission: Permission) -> Result<()> {
    if who.can(permission) {
        Ok(())
    } else {
        Err(lacks(permission))
    }
}

fn lacks(permission: Permission) -> Error {
    refused(ApiError::forbidden(format!(
        "your role does not allow this ({permission})"
    )))
}

/// An agency that is `who`'s own or below it.
async fn reach(who: &RetailPrincipal, agency_id: i64) -> Result<Agency> {
    let agency = retail_agencies::find_below(who.user.agency_id, agency_id).await?;
    agency.ok_or_else(|| no_such("agency"))
}

/// Everything of the agency and of those below it, or only what `who` made.
fn reach_of(who: &RetailPrincipal) -> Reach {
    Reach {
        above: who.user.agency_id,
        user_id: (!who.can(Permission::ViewAllBookings)).then_some(who.user.id),
    }
}

fn no_such(what: &str) -> Error {
    refused(ApiError::not_found(format!("no such {what}")))
}
