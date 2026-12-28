//! The buildings of the open map, and in which of them our properties stand.
//!
//! The map is that of the Overture Maps Foundation. We have only the buildings around our properties of it, as they were
//! exported some time ago.

use abeds_foundation::json;
use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::text_array::TextArray;

/// A little more than 15 metres in degrees of latitude: how far around a property the index is asked.
const REACH: f64 = 0.00015;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Footprint {
    pub building_id: String,
    /// A polygon or several ones, as well-known text.
    pub outline: String,
    /// In metres.
    pub height: Option<f64>,
    pub floors: Option<i16>,
    /// Empty when the map has none.
    pub name: String,
}

/// Adds these buildings, and overwrites those that are there already.
pub async fn import(footprints: &[Footprint]) -> Result<()> {
    let footprints = json::to_raw(&footprints)?.get().to_owned();
    db::query!(
        "INSERT INTO own_portal.external_buildings (source, building_id, geom, height, floors, name)
         SELECT 'overture', b.building_id, ST_Multi(ST_Force2D(ST_GeomFromText(b.outline, 4326))), b.height, b.floors,
                nullif(b.name, '')
         FROM jsonb_to_recordset({footprints}::text::jsonb)
              AS b (building_id text, outline text, height float8, floors smallint, name text)
         ON CONFLICT (source, building_id) DO UPDATE
            SET geom = excluded.geom, height = excluded.height, floors = excluded.floors, name = excluded.name,
                imported_at = now()"
    )
    .statement()
    .await?;
    Ok(())
}

/// When the last building was added. `None` when there is none.
pub async fn newest() -> Result<Option<Timestamp>> {
    db::query!("SELECT imported_at FROM own_portal.external_buildings ORDER BY imported_at DESC LIMIT 1")
        .scalar()
        .await
}

/// Finds the building that each of these properties stands in, and says how: `inside`, `nearest` or `none`.
///
/// It is the smallest one around the position of the property, because a building in the yard of another one is inside both.
/// Suppliers often mean the pavement in front of the door, so it can also be the nearest one that is not more than 15 metres
/// away.
///
/// Those that somebody has looked at `since` then stay as they are and are not in the answer. Of the others it takes `limit`
/// at most, by their ids.
pub async fn assign<T: AsRef<str> + Sync>(
    property_ids: &[T],
    since: Option<Timestamp>,
    limit: Option<usize>,
) -> Result<Vec<String>> {
    let property_ids = TextArray(property_ids);
    let limit = limit.and_then(|limit| i64::try_from(limit).ok());
    db::query!(
        "INSERT INTO own_portal.property_buildings (property_id, source, building_id, method, distance_m)
         SELECT p.property_id, 'overture', coalesce(b.building_id, ''),
                CASE WHEN b.metres = 0 THEN 'inside' WHEN b.metres > 0 THEN 'nearest' ELSE 'none' END,
                nullif(b.metres, 0)
         FROM (
             SELECT property_id, latitude, longitude,
                    ST_SetSRID(ST_MakePoint(longitude::float8, latitude::float8), 4326) AS point
             FROM own_portal.properties
             WHERE property_id = ANY({property_ids}::text[])
               AND NOT EXISTS (
                   SELECT 1
                   FROM own_portal.property_buildings o
                   WHERE o.property_id = properties.property_id AND o.resolved_at >= {since})
             ORDER BY property_id
             LIMIT {limit}
         ) p
         LEFT JOIN LATERAL (
             SELECT e.building_id, away.metres
             FROM own_portal.external_buildings e
             CROSS JOIN LATERAL (SELECT ST_Distance(e.geom::geography, p.point::geography) AS metres) away
             WHERE e.source = 'overture'
               AND NOT (p.latitude = 0 AND p.longitude = 0)
               AND e.geom && ST_Expand(p.point, {REACH} / greatest(cosd(p.latitude), 0.01), {REACH})
               AND away.metres <= 15
             ORDER BY away.metres, CASE WHEN away.metres = 0 THEN ST_Area(e.geom) END, e.building_id
             LIMIT 1
         ) b ON true
         ON CONFLICT (property_id, source) DO UPDATE
            SET building_id = excluded.building_id, method = excluded.method, distance_m = excluded.distance_m,
                block_key = NULL, resolved_at = now()
         RETURNING method"
    )
    .select_as()
    .await
}
