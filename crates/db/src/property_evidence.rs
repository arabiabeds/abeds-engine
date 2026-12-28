//! What is known about a property beside its own row and may show that it is the same hotel as another one: its photos, the
//! place and the building it was found in on public maps, and its rooms.
//!
//! Each of these is filled by a job of its own, so a property may well have none of them.

use laravel::Result;
use laravel::db;

use crate::text_array::TextArray;

#[derive(Clone, Debug, db::FromRow)]
pub struct Place {
    pub property_id: String,
    /// The map: `google` or `overture`.
    pub source: String,
    pub place_id: String,
    /// 1 is the best one the map has for the property.
    pub rank: i16,
    /// How sure the job was: `confident`, `ambiguous` or `ranked`.
    pub status: String,
}

#[derive(Clone, Debug, db::FromRow)]
pub struct Building {
    pub property_id: String,
    pub source: String,
    pub building_id: String,
    /// One supplier has several properties in it, so standing in it does not tell which of them a property is.
    pub is_shared: bool,
}

/// The rooms of a property that have one name.
#[derive(Clone, Debug, db::FromRow)]
pub struct NamedRoom {
    pub property_id: String,
    pub name: String,
    /// The most adults that one of them takes. 0 when nobody says.
    pub adults: i32,
    /// The size of the largest one. 0 when nobody says.
    pub area_sq_m: f64,
}

/// The hashes of the photos of these properties, by property, in the order they are shown.
pub async fn photos<T: AsRef<str> + Sync>(property_ids: &[T]) -> Result<Vec<(String, i64)>> {
    let property_ids = TextArray(property_ids);
    db::query!(
        "SELECT property_id, dhash
         FROM own_portal.property_image_hashes
         WHERE property_id = ANY({property_ids}::text[]) AND status = 'ok' AND dhash IS NOT NULL
         ORDER BY property_id, position, url_key"
    )
    .select_as()
    .await
}

/// The places where these properties were found, by property and map, the best one first.
pub async fn places<T: AsRef<str> + Sync>(property_ids: &[T]) -> Result<Vec<Place>> {
    let property_ids = TextArray(property_ids);
    db::query!(
        "SELECT property_id, source, place_id, rank, status
         FROM own_portal.property_places
         WHERE property_id = ANY({property_ids}::text[]) AND status <> 'none' AND place_id <> ''
         ORDER BY property_id, source, rank"
    )
    .select_as()
    .await
}

/// The buildings that these properties stand in.
pub async fn buildings<T: AsRef<str> + Sync>(property_ids: &[T]) -> Result<Vec<Building>> {
    let property_ids = TextArray(property_ids);
    db::query!(
        "SELECT b.property_id, b.source, b.building_id,
                EXISTS (
                    SELECT 1
                    FROM own_portal.property_buildings o
                    JOIN own_portal.properties p ON p.property_id = o.property_id
                    WHERE o.source = b.source AND o.building_id = b.building_id AND o.method <> 'none'
                    GROUP BY p.supplier_id
                    HAVING count(*) > 1) AS is_shared
         FROM own_portal.property_buildings b
         WHERE b.property_id = ANY({property_ids}::text[]) AND b.method <> 'none' AND b.building_id <> ''"
    )
    .select_as()
    .await
}

/// The rooms of these properties, by property and name.
pub async fn named_rooms<T: AsRef<str> + Sync>(property_ids: &[T]) -> Result<Vec<NamedRoom>> {
    let property_ids = TextArray(property_ids);
    db::query!(
        "SELECT property_id, name,
                coalesce(max(CASE WHEN jsonb_typeof(occupancy->'max_allowed'->'adults') = 'number'
                                  THEN (occupancy->'max_allowed'->>'adults')::numeric END), 0)::int AS adults,
                coalesce(max(area_sq_m), 0)::float8 AS area_sq_m
         FROM own_portal.rooms
         WHERE property_id = ANY({property_ids}::text[]) AND name <> ''
         GROUP BY property_id, name
         ORDER BY property_id, name"
    )
    .select_as()
    .await
}
