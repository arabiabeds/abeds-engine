//! What we say about a hotel, in the field order of the partner API's contract.
//!
//! The partner API sends these as they are, and what Go leaves out when it is empty is skipped here in the
//! same way. The retail site takes from them what its pages show.

use std::collections::BTreeMap;

use abeds_foundation::json::Any;
use abeds_search::{answer, catalogue};
use serde::{Deserialize, Serialize};

/// One hotel of the list, and the first part of [`Property`].
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PropertySummary {
    pub property_id: String,
    pub name: String,
    pub category_id: String,
    pub category_name: String,
    pub address: String,
    pub city: String,
    pub state_province: String,
    pub postal_code: String,
    pub country_code: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// 0 means the star is unknown.
    pub star_rating: f64,
    pub hero_image: String,
    pub phone: String,
    pub checkin_begin: String,
    pub checkin_end: String,
    pub checkout_time: String,
    pub chain_name: String,
    pub brand_name: String,
}

/// One property with everything we hold about it.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Property {
    #[serde(flatten)]
    pub summary: PropertySummary,
    pub images: Vec<Image>,
    /// Under the supplier's own codes and names; `icon` is the key by which a client picks an icon.
    pub amenities: Vec<Amenity>,
    pub themes: Vec<String>,
    pub property_tags: Vec<String>,
    pub rooms: Vec<Room>,
    /// As one text, which can be a sentence of ours. `checkin.instructions` has only what the
    /// supplier states.
    pub checkin_instructions: String,
    /// Lists of plain text under the supplier's own keys, as are the `fees`.
    pub policies: BTreeMap<String, Any>,
    pub fees: BTreeMap<String, Any>,
    pub spoken_languages: Vec<String>,
    /// Always null; kept for the contract.
    pub catalog_hotel_id: Option<String>,
    pub execution_time_ms: i64,
    /// This and `checkout` are always sent, with empty lists when the supplier states nothing.
    pub checkin: CheckinTerms,
    pub checkout: CheckoutTerms,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct CheckinTerms {
    pub begin_time: String,
    pub end_time: String,
    /// In years; `null` when the supplier states none.
    pub min_age: Option<i64>,
    pub instructions: Vec<String>,
    pub special_instructions: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct CheckoutTerms {
    pub time: String,
    pub instructions: Vec<String>,
}

/// A room of our own content, not an offer.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Room {
    pub room_id: String,
    pub name: String,
    pub overview: String,
    pub bed_group: String,
    pub bed_summary: String,
    pub max_occupancy: i64,
    pub max_adults: i64,
    pub max_children: i64,
    pub area_sq_m: Option<f64>,
    pub area_sq_ft: Option<f64>,
    pub room_category: String,
    pub view_type: String,
    pub bathroom_type: String,
    pub amenities: Vec<Amenity>,
    pub tags: Vec<String>,
    pub images: Vec<Image>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Image {
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub caption: String,
    /// The hotel's main photo.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hero: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub category: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Amenity {
    /// The key of the shared vocabulary, `dot` for a name outside it. On a property page it is the
    /// supplier's own code.
    pub code: String,
    pub name: String,
    pub icon: String,
}

/// One entry of the list a destination field opens: a region, a city or a hotel.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Suggestion {
    /// `region`, `city` or `property`; it says what `id` is the id of.
    pub r#type: String,
    pub id: String,
    pub label: String,
    pub sublabel: String,
    pub country_code: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub property_count: i64,
}

impl From<&answer::Amenity<'_>> for Amenity {
    fn from(amenity: &answer::Amenity) -> Self {
        Self {
            code: amenity.code.to_owned(),
            name: amenity.name.to_owned(),
            icon: amenity.icon.to_owned(),
        }
    }
}

impl From<&catalogue::Image> for Image {
    fn from(image: &catalogue::Image) -> Self {
        Self {
            url: image.url.to_string(),
            caption: image.caption.to_string(),
            hero: image.hero,
            category: image.category.to_string(),
        }
    }
}
