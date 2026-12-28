//! Price terms shared by search, quote and booking answers.

pub use abeds_db::booking_room::{CancelPenalty, TaxLine, TermsLink};
use serde::{Deserialize, Serialize};

/// One bed choice of a rate. Quoting its `rate_id` prices the rate with that bed. A bed is a
/// request to the property, not a guarantee.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BedOption {
    pub rate_id: String,
    pub description: String,
}
