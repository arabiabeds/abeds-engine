//! The places on the open map where a traveller can stay, and which places on a map our properties are.
//!
//! The open map is that of the Overture Maps Foundation, as it was exported some time ago. Of Google's places we may keep the
//! ids and nothing else, so there is no table of them.

use std::collections::BTreeMap;

use abeds_foundation::json;
use jiff::Timestamp;
use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::text_array::TextArray;

/// A place, as the export has it. An empty text is one that the map does not know.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    pub place_id: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    /// The first one of its numbers.
    pub phone: String,
    pub website: String,
    pub brand: String,
    pub category: String,
    /// How sure the map is that the place exists, from 0 to 1.
    pub confidence: Option<f64>,
    /// All its other names and numbers, and what else the export says, as [`near`] reads it.
    pub raw: Raw,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Raw {
    /// In other languages, for the most part.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub phones: Vec<String>,
    pub extra: BTreeMap<String, String>,
}

/// Adds these places, and overwrites those that are there already.
pub async fn import(places: &[Place]) -> Result<()> {
    let places = json::to_raw(&places)?.get().to_owned();
    db::query!(
        "INSERT INTO own_portal.external_places
             (source, place_id, name, lat, lng, phone, website, brand, category, confidence, raw)
         SELECT 'overture', p.place_id, p.name, p.latitude, p.longitude, nullif(p.phone, ''), nullif(p.website, ''),
                nullif(p.brand, ''), nullif(p.category, ''), p.confidence, p.raw
         FROM jsonb_to_recordset({places}::text::jsonb) AS p (
             place_id text, name text, latitude float8, longitude float8, phone text, website text, brand text,
             category text, confidence real, raw jsonb)
         ON CONFLICT (source, place_id) DO UPDATE
            SET name = excluded.name, lat = excluded.lat, lng = excluded.lng, phone = excluded.phone,
                website = excluded.website, brand = excluded.brand, category = excluded.category,
                confidence = excluded.confidence, raw = excluded.raw, imported_at = now()"
    )
    .statement()
    .await?;
    Ok(())
}

/// When the last place was added. `None` when there is none.
pub async fn newest() -> Result<Option<Timestamp>> {
    db::query!("SELECT imported_at FROM own_portal.external_places ORDER BY imported_at DESC LIMIT 1")
        .scalar()
        .await
}

/// What a property is looked up by. An empty text is one that its supplier does not tell.
#[derive(Clone, Debug, db::FromRow)]
pub struct Subject {
    pub property_id: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub phone: String,
    /// Both 0 when the supplier does not tell.
    pub latitude: f64,
    pub longitude: f64,
}

/// The first `limit` of these properties that nobody has looked up on a map `since` then, by their ids.
pub async fn subjects<T: AsRef<str> + Sync>(
    map: &str,
    property_ids: &[T],
    since: Option<Timestamp>,
    limit: Option<usize>,
) -> Result<Vec<Subject>> {
    let property_ids = TextArray(property_ids);
    let limit = limit.and_then(|limit| i64::try_from(limit).ok());
    db::query!(
        "SELECT p.property_id, p.name, coalesce(p.city, '') AS city, coalesce(p.country_code, '') AS country_code,
                coalesce(p.phone, '') AS phone,
                CASE WHEN p.longitude IS NULL THEN 0 ELSE coalesce(p.latitude, 0) END::float8 AS latitude,
                CASE WHEN p.latitude IS NULL THEN 0 ELSE coalesce(p.longitude, 0) END::float8 AS longitude
         FROM own_portal.properties p
         WHERE p.property_id = ANY({property_ids}::text[])
           AND NOT EXISTS (
               SELECT 1
               FROM own_portal.property_places o
               WHERE o.property_id = p.property_id AND o.source = {map} AND o.resolved_at >= {since})
         ORDER BY p.property_id
         LIMIT {limit}"
    )
    .select_as()
    .await
}

/// A place on the open map in the neighbourhood of a property.
#[derive(Clone, Debug, db::FromRow)]
pub struct Neighbour {
    pub property_id: String,
    pub place_id: String,
    pub name: String,
    #[db(json)]
    pub other_names: Vec<String>,
    #[db(json)]
    pub phones: Vec<String>,
    pub category: String,
    /// The kinds of place that the category belongs to, as the export has written them.
    pub taxonomy: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// Everything on the open map around these properties, by property. It reaches `metres` to the north, south, east and west,
/// so what stands in a corner is farther away.
pub async fn near<T: AsRef<str> + Sync>(property_ids: &[T], metres: f64) -> Result<Vec<Neighbour>> {
    let property_ids = TextArray(property_ids);
    // A degree of latitude is a little more than this.
    let degrees = metres / 111_000.0;
    db::query!(
        "SELECT p.property_id, e.place_id, e.name, coalesce(e.raw->'names', '[]') AS other_names,
                coalesce(e.raw->'phones', '[]') AS phones, coalesce(e.category, '') AS category,
                coalesce(e.raw->'extra'->>'taxonomy', '') AS taxonomy, e.lat AS latitude, e.lng AS longitude
         FROM own_portal.properties p
         CROSS JOIN LATERAL (
             SELECT p.latitude::float8 AS latitude, p.longitude::float8 AS longitude,
                    {degrees} / greatest(cosd(p.latitude), 0.01) AS degrees
         ) here
         JOIN own_portal.external_places e
           ON e.source = 'overture'
          AND e.lat BETWEEN here.latitude - {degrees} AND here.latitude + {degrees}
          AND e.lng BETWEEN here.longitude - here.degrees AND here.longitude + here.degrees
         WHERE p.property_id = ANY({property_ids}::text[]) AND NOT (p.latitude = 0 AND p.longitude = 0)
         ORDER BY p.property_id"
    )
    .select_as()
    .await
}

/// A place on the open map, by itself.
#[derive(Clone, Debug, db::FromRow)]
pub struct Somewhere {
    pub name: String,
    #[db(json)]
    pub other_names: Vec<String>,
    #[db(json)]
    pub phones: Vec<String>,
    pub latitude: f64,
    pub longitude: f64,
}

/// Everything on the open map in some countries, by id. No index helps, so this is for jobs only.
pub async fn in_countries(countries: &[String]) -> Result<Vec<Somewhere>> {
    let countries = TextArray(countries);
    db::query!(
        "SELECT e.name, coalesce(e.raw->'names', '[]') AS other_names, coalesce(e.raw->'phones', '[]') AS phones,
                e.lat AS latitude, e.lng AS longitude
         FROM own_portal.external_places e
         WHERE e.source = 'overture' AND e.raw->'extra'->>'country' = ANY({countries}::text[])
         ORDER BY e.place_id"
    )
    .select_as()
    .await
}

/// A place that a property may be. One without a place says that the map has none for it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Match {
    pub property_id: String,
    pub place_id: String,
    /// 1 is the best one, and 0 is none.
    pub rank: i16,
    pub score: Option<f64>,
    pub distance_m: Option<f64>,
    /// What Google was asked for.
    pub query: Option<String>,
    pub status: &'static str,
}

/// Writes down what a map says about some properties, in place of what it said before.
pub async fn replace(map: &str, matches: &[Match]) -> Result<()> {
    let matches = json::to_raw(&matches)?.get().to_owned();
    db::transaction(async |tx| {
        db::query!(
            tx,
            "DELETE FROM own_portal.property_places
             WHERE source = {map}
               AND property_id IN (SELECT m->>'property_id' FROM jsonb_array_elements({matches}::text::jsonb) m)"
        )
        .delete()
        .await?;
        db::query!(
            tx,
            "INSERT INTO own_portal.property_places
                 (property_id, source, place_id, rank, match_score, distance_m, query, status)
             SELECT m.property_id, {map}, m.place_id, m.rank, m.score, m.distance_m, m.query, m.status
             FROM jsonb_to_recordset({matches}::text::jsonb) AS m (
                 property_id text, place_id text, rank smallint, score real, distance_m real, query text, status text)"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await
}
