//! Search answers: `/search/by-location`, `/search/by-property` and their event streams.
//!
//! A plain search answers one [`Search`]. A stream sends a [`SearchEvent`] whenever suppliers have
//! answered, each with what changed on the page, and applying them in order gives the same hotels.
//!
//! No supplier is named anywhere in these types.

use abeds_foundation::error::{ApiError, Envelope};
use abeds_foundation::json;
use serde::{Deserialize, Serialize};

use super::content::{Amenity, Image};
use super::is_default;
use super::rate::{BedOption, CancelPenalty, TaxLine};

/// The answer of a search.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Search {
    pub status: String,
    pub execution_time_ms: i64,
    pub checkin_date: String,
    pub checkout_date: String,
    pub nights: i64,
    pub currency: String,
    pub occupancy: i64,
    /// The requested rooms; left out for a single one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub occupancies: Vec<Party>,
    /// How many hotels the search found, of those it looked at: see `candidate_set`.
    pub total_matched: i64,
    pub returned: i64,
    pub limit: i64,
    pub offset: i64,
    pub sort: String,
    pub resolved_destination: Destination,
    pub facets: Facets,
    pub candidate_set: CandidateSet,
    pub timings: Timings,
    pub properties: Vec<Hotel>,
}

/// One requested room.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Party {
    pub adults: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children_ages: Vec<i64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Destination {
    /// What the place was resolved from: `region`, `geo`, `bbox`, `property_ids` or `text`.
    pub kind: String,
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub region_id: String,
}

/// How many hotels carry each value. Counted before the filters, so that a chosen filter does not
/// hide the others.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Facets {
    pub amenities: Vec<FacetValue>,
    pub themes: Vec<FacetValue>,
    pub tags: Vec<FacetValue>,
    pub categories: Vec<FacetValue>,
    pub room_tags: Vec<FacetValue>,
    pub board_types: Vec<FacetValue>,
    pub refundability: Vec<FacetValue>,
    pub price: Range,
    pub star: Range,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FacetValue {
    pub value: String,
    pub count: i64,
}

/// Both ends are 0 when there was nothing to measure.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

/// How much of the destination the search looked at. A `truncated` search stopped at `cap` hotels,
/// so the destination has more than `total_matched` can say.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct CandidateSet {
    pub examined: i64,
    pub cap: i64,
    pub truncated: bool,
}

/// Where the time of a search went. The stages are part of `execution_time_ms`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Timings {
    /// Finding out which place was meant.
    pub resolve_ms: i64,
    pub candidates_ms: i64,
    /// Waiting for the suppliers.
    pub fanout_ms: i64,
    pub pricing_ms: i64,
    pub filter_ms: i64,
}

/// One hotel with its offers. Its content is that of the supplier behind its price.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Hotel {
    /// Our canonical hotel id, not a supplier's.
    pub property_id: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub address: String,
    /// 0 means the star is unknown.
    pub star_rating: f64,
    pub category_name: String,
    pub image_url: String,
    /// At most 6; the content answer has all of them.
    pub images: Vec<Image>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// From the searched point, so only in a search around one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_km: Option<f64>,
    /// The cheapest way to book the whole party, per night: with several rooms this can be a sum of
    /// rates.
    pub min_rate_per_night: f64,
    pub total_amount: f64,
    pub currency: String,
    pub refundable: bool,
    pub amenities: Vec<Amenity>,
    pub themes: Vec<String>,
    pub property_tags: Vec<String>,
    pub room_tags: Vec<String>,
    pub rooms: Vec<HotelRoom>,
}

/// One room as a supplier sells it, cheapest rate first.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct HotelRoom {
    /// The supplier's own room id, which is the one to book.
    pub room_id: String,
    pub name: String,
    pub bed_summary: String,
    pub max_occupancy: i64,
    pub room_category: String,
    pub images: Vec<Image>,
    pub amenities: Vec<Amenity>,
    pub tags: Vec<String>,
    pub rates: Vec<RatePlan>,
}

/// One offer. `rate_id` is our own handle; the supplier's code never leaves the server. The handle
/// can be quoted for 15 minutes.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RatePlan {
    pub rate_id: String,
    pub name: String,
    pub refundable: bool,
    pub cancellation_policy: String,
    /// When cancelling starts to cost money; empty when that is not known.
    pub cancel_deadline: String,
    pub nightly_rate: f64,
    pub total_rate: f64,
    pub currency: String,
    /// Every itemised tax and fee, inside the total or paid at the property.
    pub taxes_and_fees: f64,
    /// The total plus `due_at_property`. The same as `total_rate` when no taxes are itemised.
    pub total_with_taxes: f64,
    pub includes_breakfast: bool,
    pub includes_wifi: bool,
    /// `RO`, `BB`, `HB`, `FB` or `AI`; empty when the supplier's meal plan could not be classified.
    pub board_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub board_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refundability: String,
    pub payment_type: String,
    /// `instant` or `on_request`; left out means instant.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub confirmation: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bed_type: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bed_options: Vec<BedOption>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancel_penalties: Vec<CancelPenalty>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tax_lines: Vec<TaxLine>,
    #[serde(skip_serializing_if = "is_default")]
    pub due_at_property: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
    /// The requested rooms this rate prices; empty when it prices all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_indexes: Vec<i64>,
}

/// What changed since the last event of a progressive search.
///
/// A client keeps the hotels by id: it replaces those in `properties`, drops the removed ones and
/// shows the rest in the given order. Exactly one event is `complete`; it is the last and carries
/// the summary. A stream that ends without it has failed.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SearchEvent {
    /// Always increases but can skip numbers: a slow reader gets several revisions as one.
    pub revision: i64,
    pub complete: bool,
    /// Until the last event: suppliers are still to answer. On the last one: the answer is
    /// incomplete.
    pub partial_results: bool,
    pub properties: Vec<Hotel>,
    pub removed_property_ids: Vec<String>,
    /// The whole page in display order, not only the hotels of this event.
    pub ordered_property_ids: Vec<String>,
    /// The answer of a plain search, but with `properties` empty: the events have sent them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Search>,
    /// This and the next count calls, not suppliers: one supplier can be asked in several.
    pub suppliers_total: i64,
    pub suppliers_answered: i64,
    pub total_matched: i64,
}

impl SearchEvent {
    /// The event as one frame of the stream.
    pub fn to_frame(&self) -> serde_json::Result<Vec<u8>> {
        frame(&format!("event: revision\nid: {}\n", self.revision), self)
    }
}

/// The last frame of a stream that failed after its first event. It has no `id`, because it is not
/// a revision.
pub fn error_frame(error: &ApiError) -> serde_json::Result<Vec<u8>> {
    frame("event: error\n", &Envelope { error })
}

/// One Server-Sent Event. A line break inside `data` would end the field, which is why it is
/// compact JSON on one line.
fn frame(head: &str, data: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    Ok([head.as_bytes(), b"data: ", &json::to_vec(data)?, b"\n\n"].concat())
}
