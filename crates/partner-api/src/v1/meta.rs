//! Health, counters and exchange rates.
//!
//! Go writes [`Health`] and [`FxRates`] from maps, whose keys come out sorted, so the fields of
//! these two are in alphabetical order.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Health {
    /// `up` or `down`.
    pub db: String,
    pub service: String,
    /// `healthy` or `degraded`; it follows `db`.
    pub status: String,
    pub version: String,
}

/// How much of each currency one unit of `base` buys.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FxRates {
    pub base: String,
    pub rates: BTreeMap<String, f64>,
    /// When the rates were last refreshed; left out when that is unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub updated_at: String,
}

/// Row counts of the catalogue, and the caller's own bookings.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Stats {
    pub total_properties: i64,
    pub total_rooms: i64,
    pub total_room_tags: i64,
    pub total_regions: i64,
    /// Always 0; kept for the contract.
    pub total_hotel_mappings: i64,
    pub total_bookings: i64,
}
