//! What an operator corrects of the map: the names and the centre of a region, more spellings of it, and the outline of a
//! destination.
//!
//! A correction stands beside what the supplier sent, because every sync writes that again. Taking the correction back
//! shows the supplier's value again.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Builder, col};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::pattern;

/// A region: what is shown of it, what the supplier sent, and what an operator made of it.
#[derive(Debug, Serialize, db::FromRow)]
pub struct Region {
    pub region_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub name_full: String,
    pub country_code: String,
    pub center_latitude: Option<f64>,
    pub center_longitude: Option<f64>,
    pub property_count: i64,
    pub source_name: String,
    pub source_name_full: String,
    pub source_country_code: String,
    pub source_center_latitude: Option<f64>,
    pub source_center_longitude: Option<f64>,
    /// Where a search for the region goes. A new region has none before the next migration of the map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_id: Option<String>,
    /// The outline of the destination that a search uses, as GeoJSON.
    #[db(json)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Box<RawValue>>,
    /// Whether an operator drew the outline.
    #[serde(rename = "geometry_override")]
    pub has_drawn_outline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry_updated_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry_updated_at: Option<Timestamp>,
    #[db(json)]
    #[serde(rename = "override", skip_serializing_if = "Option::is_none")]
    pub correction: Option<StoredCorrection>,
    #[db(json)]
    pub aliases: Vec<Alias>,
}

/// What an operator says about a region. What is missing is shown as the supplier sent it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Correction {
    pub name: Option<String>,
    pub name_full: Option<String>,
    pub country_code: Option<String>,
    pub center_latitude: Option<f64>,
    pub center_longitude: Option<f64>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoredCorrection {
    #[serde(flatten)]
    pub correction: Correction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Timestamp>,
}

/// Another spelling that finds a region. It belongs to one region only.
#[derive(Debug, Serialize, Deserialize)]
pub struct Alias {
    pub id: i64,
    pub region_id: String,
    pub alias: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    pub created_at: Timestamp,
}

const NAME: &str = "coalesce(o.name, g.name)";
const REGION: &str = "g.region_id, coalesce(g.type, '') AS kind, coalesce(o.name, g.name) AS name,
    coalesce(o.name_full, g.name_full, o.name, g.name) AS name_full,
    coalesce(o.country_code, g.country_code, '') AS country_code,
    coalesce(o.center_latitude, g.center_latitude)::float8 AS center_latitude,
    coalesce(o.center_longitude, g.center_longitude)::float8 AS center_longitude,
    (SELECT count(*) FROM own_portal.region_properties p WHERE p.region_id = g.region_id) AS property_count,
    g.name AS source_name, coalesce(g.name_full, g.name) AS source_name_full,
    coalesce(g.country_code, '') AS source_country_code, g.center_latitude::float8 AS source_center_latitude,
    g.center_longitude::float8 AS source_center_longitude,
    coalesce((SELECT jsonb_agg(to_jsonb(a) - 'alias_norm' ORDER BY a.alias)
              FROM own_portal.region_aliases a WHERE a.region_id = g.region_id), '[]') AS aliases";
/// A list says who corrected a region and why. What was corrected is on the page of the region.
const IN_A_LIST: &str = "NULL AS destination_id, NULL::json AS geometry, FALSE AS has_drawn_outline,
    NULL AS geometry_updated_by, NULL::timestamptz AS geometry_updated_at,
    CASE WHEN o.region_id IS NOT NULL THEN jsonb_build_object('notes', nullif(o.notes, ''), 'updated_by', o.updated_by)
    END AS correction";
const ALONE: &str = "d.destination_id, ST_AsGeoJSON(e.geom::geometry)::json AS geometry,
    d.geometry_override IS NOT NULL AS has_drawn_outline, d.geometry_updated_by, d.geometry_updated_at,
    CASE WHEN o.region_id IS NOT NULL THEN to_jsonb(o) END AS correction";

/// What a list of regions is narrowed by. An empty text filters nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    /// A part of a name or of an alias, or the whole id.
    pub text: &'a str,
    pub kind: &'a str,
    pub country_code: &'a str,
    /// Only what an operator corrected or gave an alias.
    pub is_customized: bool,
}

impl Filter<'_> {
    fn regions(&self) -> Builder {
        let mut query = with_corrections();
        if !self.text.is_empty() {
            let (text, part) = (self.text, pattern::containing(self.text));
            query = query.filter(db::raw!(
                "g.name ILIKE {part} OR g.name_full ILIKE {part} OR o.name ILIKE {part} OR o.name_full ILIKE {part}
                 OR g.region_id = {text}
                 OR EXISTS (SELECT 1 FROM own_portal.region_aliases a
                            WHERE a.region_id = g.region_id AND a.alias ILIKE {part})"
            ));
        }
        if !self.kind.is_empty() {
            let kind = self.kind;
            query = query.filter(db::raw!("lower(g.type) = lower({kind})"));
        }
        if !self.country_code.is_empty() {
            let country_code = self.country_code;
            query = query.filter(db::raw!(
                "upper(coalesce(o.country_code, g.country_code, '')) = upper({country_code})"
            ));
        }
        if self.is_customized {
            query = query.filter(db::raw!(
                "o.region_id IS NOT NULL
                 OR EXISTS (SELECT 1 FROM own_portal.region_aliases a WHERE a.region_id = g.region_id)"
            ));
        }
        query
    }
}

pub async fn count(filter: &Filter<'_>) -> Result<u64> {
    filter.regions().count().await
}

/// One page of the regions. One that is called exactly what was asked for comes first, then those with the most hotels:
/// a city stands in the full name of hundreds of its neighbours.
pub async fn page(filter: &Filter<'_>, offset: u64, limit: u64) -> Result<Vec<Region>> {
    let mut query = filter
        .regions()
        .select([db::raw!(AssertSqlSafe(REGION)), db::raw!(AssertSqlSafe(IN_A_LIST))]);
    if !filter.text.is_empty() {
        let text = filter.text;
        let is_called_so = db::raw!(
            "(lower(coalesce(o.name, g.name)) = lower({text})
              OR EXISTS (SELECT 1 FROM own_portal.region_aliases a
                         WHERE a.region_id = g.region_id AND a.alias_norm = lower(btrim({text}))))"
        );
        query = query.order_by(is_called_so.desc());
    }
    query
        .order_by(col("property_count").desc())
        .order_by(db::raw!(AssertSqlSafe(format!("length({NAME})"))))
        .order_by(db::raw!(AssertSqlSafe(NAME)))
        .order_by("g.region_id")
        .offset(offset)
        .limit(limit)
        .get()
        .await
}

/// `None` when there is no such region.
pub async fn region(region_id: &str) -> Result<Option<Region>> {
    with_corrections()
        .left_join(
            "own_portal.destination_members as m",
            col("m.region_id").eq(col("g.region_id")),
        )
        .left_join(
            "own_portal.destinations as d",
            col("d.destination_id").eq(col("m.destination_id")),
        )
        .left_join(
            "own_portal.destination_effective as e",
            col("e.destination_id").eq(col("m.destination_id")),
        )
        .filter(col("g.region_id").eq(region_id))
        .select([db::raw!(AssertSqlSafe(REGION)), db::raw!(AssertSqlSafe(ALONE))])
        .first()
        .await
}

fn with_corrections() -> Builder {
    db::table("own_portal.regions as g").left_join(
        "own_portal.region_overrides as o",
        col("o.region_id").eq(col("g.region_id")),
    )
}

/// Writes the whole correction: what is missing in it is no longer corrected. It breaks a foreign key when there is no such
/// region.
pub async fn correct(region_id: &str, correction: &Correction, by: &str) -> Result<()> {
    let Correction {
        name,
        name_full,
        country_code,
        center_latitude,
        center_longitude,
        notes,
    } = correction;
    db::query!(
        "INSERT INTO own_portal.region_overrides
             (region_id, name, name_full, country_code, center_latitude, center_longitude, notes, updated_by, updated_at)
         VALUES ({region_id}, {name}, {name_full}, {country_code}, {center_latitude}::float8, {center_longitude}::float8,
             {notes}, {by}, now())
         ON CONFLICT (region_id) DO UPDATE
            SET name = excluded.name, name_full = excluded.name_full, country_code = excluded.country_code,
                center_latitude = excluded.center_latitude, center_longitude = excluded.center_longitude,
                notes = excluded.notes, updated_by = excluded.updated_by, updated_at = excluded.updated_at"
    )
    .statement()
    .await?;
    Ok(())
}

/// Shows a region as the supplier sent it again. `false` when nobody had corrected it.
pub async fn forget_correction(region_id: &str) -> Result<bool> {
    let deleted = db::query!("DELETE FROM own_portal.region_overrides WHERE region_id = {region_id}")
        .delete()
        .await?;
    Ok(deleted > 0)
}

/// It breaks a unique key when the spelling already finds a region, and a foreign key when there is no such region.
pub async fn add_alias(region_id: &str, alias: &str, by: &str) -> Result<()> {
    db::query!(
        "INSERT INTO own_portal.region_aliases (region_id, alias, created_by) VALUES ({region_id}, {alias}, {by})"
    )
    .insert()
    .await?;
    Ok(())
}

pub async fn forget_alias(id: i64) -> Result<bool> {
    let deleted = db::query!("DELETE FROM own_portal.region_aliases WHERE id = {id}")
        .delete()
        .await?;
    Ok(deleted > 0)
}

/// Lets a search use this outline instead of the supplier's. A trigger forgets the pieces the old one was cut into.
///
/// PostGIS repairs a broken outline instead of refusing it, so the caller has to check the GeoJSON. `false` when there is
/// no such destination.
pub async fn draw_outline(destination_id: &str, geojson: &str, by: &str) -> Result<bool> {
    let updated = db::query!(
        "UPDATE own_portal.destinations
         SET geometry_override = ST_Multi(ST_GeomFromGeoJSON({geojson}::text))::geography, geometry_updated_by = {by},
             geometry_updated_at = now()
         WHERE destination_id = {destination_id}"
    )
    .update()
    .await?;
    Ok(updated > 0)
}

/// Lets a search use the supplier's outline again. `false` when nobody had drawn one: the supplier's outline has its stamp
/// in the same columns, which must stay then.
pub async fn forget_outline(destination_id: &str) -> Result<bool> {
    let updated = db::query!(
        "UPDATE own_portal.destinations
         SET geometry_override = NULL, geometry_updated_by = NULL, geometry_updated_at = NULL
         WHERE destination_id = {destination_id} AND geometry_override IS NOT NULL"
    )
    .update()
    .await?;
    Ok(updated > 0)
}
