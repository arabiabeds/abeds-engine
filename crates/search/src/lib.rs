//! A search, from the request to the priced page.
//!
//! [`SearchService`] runs it and is all a transport needs. This is what happens to the offers on the
//! way:
//!
//! ```text
//! supplier call -> PoolBuilder -> Pool     one compact row per offer
//! Pools -> Answers                         every call of one search; a later answer replaces its earlier one
//! Answers -> page -> hotel       every hotel once, to count, filter and rank it
//!                      -> rooms      its rooms and rate plans, all prices or the best ones
//!                      -> cheapest   its price for the party and the supplier property behind it
//!                 -> filtered    its rates and itself, as the request's filters leave them
//!                 -> hotel       the hotels of the page again, to answer with
//!                      -> show_to    without the suppliers, for whoever may not see them
//! ```
//!
//! [`Answers`] keep a search's offers small; [`page()`] prices its hotels when they are asked for.
//! Built hotels are never kept. Four things live on top of that:
//!
//! - [`Runs`] keeps the answers of a portal search, so that its next page, order or filter asks no
//!   supplier again.
//! - [`SentPage`] finds what changed since the last page of a streamed search.
//! - [`OfferRegistry`] keeps the offers of every search for a quarter of an hour, so that a client
//!   can quote one, or one of its bed options, by its id.
//! - [`Outcome`] owns what a finished search found and makes its [`Answer`].
//!
//! A page is a pure function of the answers and of [`Search`]. So a page from a kept run equals the
//! one a new search would give, and the last page of a stream equals the ordinary answer.
//!
//! A mapping finds the price, never the product: a hotel shows the content of the supplier property
//! whose rates make up its price. A wrong mapping may cost a better price, but it never puts wrong
//! content in front of a customer.

pub mod access;
pub mod act_as;
pub mod amenity;
pub mod answer;
mod answers;
mod candidate_cache;
pub mod catalogue;
mod connections;
mod content;
mod distance;
pub mod facets;
pub mod fanout;
mod filter;
mod fx;
mod hotel;
mod intake;
mod live;
mod money;
pub mod offer;
mod outcome;
mod page;
pub mod paging;
mod party;
mod place;
pub mod plan;
mod pool;
mod priority;
mod rate_plan;
mod registry;
pub mod request;
mod rooms;
pub mod run;
pub mod sandbox;
mod service;
mod stream;
mod tax_labels;
mod text;
mod vocabulary;

use std::fmt::Display;
use std::sync::Arc;

use abeds_foundation::error::{ApiError, Code};
use jiff::Timestamp;

pub use answers::Answers;
pub use catalogue::Catalogue;
pub use connections::Connections;
pub use distance::metres;
pub use facets::Facets;
pub use fx::{FxTable, normalize as normalize_currency};
pub use live::{Revision, SearchStream};
pub use money::round2;
pub use outcome::{Answer, CandidateSet, Outcome, Timings};
pub use page::{Page, page};
pub use place::Destination;
pub use pool::{Found, Pool, PoolBuilder};
pub use priority::SupplierPriority;
pub use rate_plan::free_until;
pub use registry::{LiveOffer, OfferRegistry, RegistryStats, SearchedStay, Seller};
pub use request::Request;
pub use run::Runs;
pub use service::{Kept, SearchService, Seeker, Settings, Setup};
pub use stream::{Changes, SentPage};
pub use tax_labels::{TaxLabel, TaxLabels, TaxText};
pub use text::lower_case;

/// Text of our own content.
pub type Text = Arc<str>;

/// Everything a hotel is priced and shown with, besides its offers.
#[derive(Clone, Copy)]
pub struct Search<'a> {
    pub catalogue: &'a Catalogue,
    /// Its currency must be set: an empty one leaves every price in its supplier's currency, and
    /// the hotels are then compared across currencies.
    pub request: &'a Request,
    /// One table for all pages of a search, so that a price does not move between two of them.
    pub fx: &'a FxTable,
    pub priority: &'a SupplierPriority,
    pub audience: Audience,
    /// Decides which free cancellation windows are still open. It is one moment for the whole
    /// search, so a hotel that is ranked and then built again carries the same tags.
    pub now: Timestamp,
}

/// Who reads an answer. It decides how much of the suppliers the answer names; the prices are the
/// same for everybody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Audience {
    /// An API client. No supplier, no property of one, and our own handle instead of the supplier's
    /// rate code.
    #[default]
    Partner,
    /// A portal user who may not see suppliers. The properties behind the hotel stay, because the
    /// portal reads their content and quotes by them.
    Viewer,
    /// A portal user who sees which supplier sells what.
    Operator,
}

impl Audience {
    /// The audience of a portal user. An operator who asks for the best prices only gets the answer
    /// without suppliers.
    ///
    /// `request` is what the user asked for. An operator who searches as a client is asked about
    /// before that sets the best-price view, because there the operator keeps seeing the suppliers.
    pub fn of_portal_user(sees_suppliers: bool, request: &Request) -> Self {
        if sees_suppliers && !request.best_rate_only {
            Self::Operator
        } else {
            Self::Viewer
        }
    }
}

/// Logs what went wrong and tells the caller only which step it was.
pub(crate) fn failed(step: &str, error: &dyn Display) -> ApiError {
    tracing::error!(%error, "search: {step}");
    ApiError::new(Code::Internal, format!("{step}; check the server logs for details"))
}
