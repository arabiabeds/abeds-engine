//! Regions and suggestions: `/geography`.

pub use abeds_content::Suggestion;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RegionList {
    pub total: i64,
    pub returned: i64,
    pub limit: i64,
    pub offset: i64,
    pub regions: Vec<Region>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Region {
    pub region_id: String,
    pub r#type: String,
    pub name: String,
    pub name_full: String,
    pub country_code: String,
    pub country_subdivision_code: String,
    pub iata_airport_code: String,
    /// `null` when the region has no known centre.
    pub center_latitude: Option<f64>,
    pub center_longitude: Option<f64>,
    pub property_count: i64,
    /// The stored GeoJSON, sent when asked for with `include`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub polygon: Option<Box<RawValue>>,
    /// Sent when asked for with `include`, at most 5,000 of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub property_ids: Vec<String>,
    /// The regions above this one as stored, sent when asked for with `include`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ancestors: Option<Box<RawValue>>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SuggestionList {
    pub items: Vec<Suggestion>,
}
