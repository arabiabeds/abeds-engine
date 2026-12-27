//! Our own content, as far as one search needs it.
//!
//! An offer is thin: it names a supplier's property, room and price. What the hotel and the room
//! are is looked up here.
//!
//! The [`Candidates`] are complete before a supplier is asked. The rest of the [`Catalogue`] is read
//! afterwards and only for what was offered: most properties of a large destination have no offer,
//! and a hotel sells a few of the rooms we know.

use std::sync::Arc;

use hashbrown::HashMap;
use serde::{Deserialize, Serialize};

use crate::Text;
use crate::offer::Offer;

/// The hotels a search looks at and the supplier properties behind them.
#[derive(Default)]
pub struct Candidates {
    /// A [`Pool`](crate::Pool) knows a hotel by its place in this list.
    pub hotels: Arc<[Candidate]>,
    /// The place in `hotels` of every supplier property's hotel. An offer for a property that is
    /// missing here is dropped.
    pub hotel_of: HashMap<Text, u32>,
    /// The property a hotel shows when no member wins its price, or when we hold no content of the
    /// winner.
    pub fallback_of: HashMap<Text, Text>,
}

/// Our own content for one search, looked up per hotel.
#[derive(Clone, Default)]
pub struct Catalogue {
    pub candidates: Arc<Candidates>,
    /// By supplier property.
    pub properties: HashMap<Text, Property>,
    /// By the supplier's own room id.
    pub rooms: HashMap<Text, Room>,
    /// The canonical room of a supplier's room id. Only the best-price view reads it: there, the
    /// suppliers of one canonical room compete for one row. A room that is missing here competes
    /// with nobody.
    pub canonical_room_of: HashMap<Text, Text>,
}

impl Catalogue {
    /// What an offered room is called: our own name of it, when it is a room of this property that
    /// we know by name, else the supplier's. A supplier often sends a code or a name in capitals.
    pub(crate) fn room_name<'a>(&'a self, offer: &Offer<'a>) -> &'a str {
        let room = self.rooms.get(offer.source_room_id);
        let room = room.filter(|room| *room.property_id == *offer.property_id && !room.name.is_empty());
        room.map_or(offer.room_name, |room| &room.name)
    }
}

/// A canonical hotel; its own fields only fill what the winning property leaves empty.
#[derive(Clone, Debug, Default)]
pub struct Candidate {
    pub hotel_id: Text,
    pub name: Text,
    pub city: Text,
    pub country_code: Text,
    /// 0 and 0 together mean that the position is unknown.
    pub latitude: f64,
    pub longitude: f64,
    /// 0 means unknown.
    pub star_rating: f64,
}

/// A supplier property's own content, shown as that supplier sent it.
#[derive(Clone, Debug, Default)]
pub struct Property {
    pub property_id: Text,
    pub name: Text,
    pub category_name: Text,
    pub address: Text,
    pub city: Text,
    pub country_code: Text,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub star: Option<f64>,
    /// In the supplier's wording; a hotel is built with the vocabulary's.
    pub amenity_names: Vec<Text>,
    pub images: Vec<Image>,
}

/// A supplier room's own content.
#[derive(Clone, Debug, Default)]
pub struct Room {
    pub property_id: Text,
    pub name: Text,
    pub category: Text,
    pub bed_summary: Text,
    /// 0 means unknown.
    pub max_occupancy: u32,
    pub view_type: Text,
    pub tags: Vec<Text>,
    pub amenity_names: Vec<Text>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Image {
    pub url: Text,
    #[serde(skip_serializing_if = "crate::offer::is_empty")]
    pub caption: Text,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hero: bool,
    #[serde(skip_serializing_if = "crate::offer::is_empty")]
    pub category: Text,
}
