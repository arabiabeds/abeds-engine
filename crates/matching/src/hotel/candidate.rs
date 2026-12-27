//! What the matcher is given of one property of a supplier.

use std::collections::BTreeMap;

use crate::geo::Point;

/// One supplier property. An empty text is one the supplier did not state.
#[derive(Clone, Debug, Default)]
pub struct Candidate {
    /// The canonical hotel this property is a member of.
    pub hotel_id: String,
    /// The key of its evidence in [`PageEvidence`](super::PageEvidence).
    pub property_id: String,
    pub supplier: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub postal_code: String,
    pub address: String,
    pub position: Option<Point>,
    /// 0 is an unknown rating.
    pub star_rating: f64,
    pub phone: String,
    pub giata_code: String,
    /// The codes this property is, by supplier: its own, and any another supplier declares for it.
    pub external_codes: BTreeMap<String, String>,
    /// The codes this property refers to, by supplier, read out of its content. Kept apart from
    /// `external_codes` because they are inferred, not declared.
    pub source_refs: BTreeMap<String, String>,
}
