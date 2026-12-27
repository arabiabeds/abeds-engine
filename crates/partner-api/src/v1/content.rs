//! Hotel content: `/content/properties`.
//!
//! Everything about one hotel comes from one supplier property; content of two suppliers is never
//! mixed.

pub use abeds_content::{Amenity, CheckinTerms, CheckoutTerms, Image, Property, PropertySummary, Room};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PropertyList {
    pub total: i64,
    pub returned: i64,
    pub limit: i64,
    pub offset: i64,
    /// Where the next page starts; left out on the last one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub next_cursor: String,
    pub properties: Vec<PropertySummary>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RoomList {
    pub property_id: String,
    pub total: i64,
    pub rooms: Vec<Room>,
}
