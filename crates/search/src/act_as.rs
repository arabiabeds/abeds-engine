//! An operator who searches as one of our API clients or retail agencies, to see what they see.
//!
//! ```text
//! Subject::take_over   the search is theirs: their settings, their suppliers, their currency
//! ActingAs             the answer stays the operator's, still names the suppliers, and adds what they would pay
//! ```
//!
//! The offers are the subject's too. So the operator can neither quote nor book them: that needs a way that knows for
//! whom it is.
//!
//! What an agency pays is worked out in `retail`, which has its prices.

use std::collections::BTreeMap;

use abeds_sessionlog::Meta;
use serde::Serialize;
use serde_json::json;

use crate::answer::Hotel;
use crate::request::Request;
use crate::service::Seeker;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectKind {
    Client,
    Agency,
}

impl SubjectKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Agency => "agency",
        }
    }
}

/// Somebody an operator can search as.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Subject {
    pub kind: SubjectKind,
    pub id: i64,
    pub name: String,
    /// The names from the root agency down to this one; empty for a root and for a client.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    /// An agency's. Empty for a client.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub default_currency: String,
    /// Whose rules count. For a client it is the key, which nobody may be shown.
    #[serde(skip)]
    pub tenant: String,
}

impl Subject {
    /// Makes a search theirs. What the operator may see of it has to be settled before: a client gets the best rate only,
    /// and the operator who asked for all of them still sees the suppliers.
    pub fn take_over(&self, seeker: &mut Seeker, request: &mut Request) {
        seeker.tenant.clone_from(&self.tenant);
        match self.kind {
            SubjectKind::Client => request.best_rate_only = true,
            SubjectKind::Agency if request.currency.is_empty() => {
                request.currency = self.default_currency.as_str().into()
            }
            SubjectKind::Agency => {}
        }
    }

    /// What the list of sessions shows about it.
    #[must_use]
    pub fn summary(&self, operator: &str) -> Meta {
        Meta::from_iter([
            (
                "acting_as".to_owned(),
                json!(format!("{}:{}", self.kind.as_str(), self.id)),
            ),
            ("acting_as_name".to_owned(), json!(self.name)),
            ("operator".to_owned(), json!(operator)),
        ])
    }
}

/// The part of an answer that says for whom the operator searched.
#[derive(Debug, Serialize)]
pub struct ActingAs<'a> {
    kind: &'static str,
    id: i64,
    name: &'a str,
    currency: &'a str,
    best_rate_only: bool,
    /// By offer id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rates: BTreeMap<&'a str, ClientRate>,
}

/// What a client pays for an offer: exactly the price its own search shows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ClientRate {
    pub net_nightly: f64,
    pub net_total: f64,
}

impl<'a> ActingAs<'a> {
    /// `id` and `name` are the client's. Its key never gets here, because the block is shown.
    pub fn client(id: i64, name: &'a str, currency: &'a str, hotels: &[Hotel<'a>]) -> Self {
        let rooms = hotels.iter().flat_map(|hotel| &hotel.rooms);
        let rates = rooms.flat_map(|room| &room.rates);
        let rates = rates.filter(|rate| !rate.offer_id.is_empty()).map(|rate| {
            let price = ClientRate {
                net_nightly: rate.nightly_rate,
                net_total: rate.total_rate,
            };
            (rate.offer_id, price)
        });
        Self {
            kind: "client",
            id,
            name,
            currency,
            best_rate_only: true,
            rates: rates.collect(),
        }
    }
}
