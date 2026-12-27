//! What a destination field suggests while somebody types: regions, cities and hotels.
//!
//! Each of the three is a query of its own on an index of its own, and the caller decides how many of
//! which it shows.

use laravel::Result;
use laravel::db;

use crate::pattern;

#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Region {
    pub region_id: String,
    pub kind: String,
    pub name_full: String,
    pub country_code: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub property_count: i64,
}

/// Regions of which a name or an alias starts with `text`, those with the most properties first.
///
/// Only regions with properties: whoever picks one searches in exactly that region, so one without any
/// would be a promise of an empty answer.
pub async fn regions(text: &str, limit: u64) -> Result<Vec<Region>> {
    let (start, limit) = (pattern::starting_with(text), limit as i64);
    // Three selects and not one with OR: an OR over two tables cannot use an index.
    db::query!(
        "WITH hits AS (
             SELECT region_id FROM own_portal.regions
             WHERE lower(name) LIKE lower({start}) OR lower(name_full) LIKE lower({start})
             UNION
             SELECT region_id FROM own_portal.region_overrides
             WHERE lower(name) LIKE lower({start}) OR lower(name_full) LIKE lower({start})
             UNION
             SELECT region_id FROM own_portal.region_aliases WHERE lower(alias) LIKE lower({start})
         )
         SELECT g.region_id, coalesce(g.type, '') AS kind,
                coalesce(o.name_full, g.name_full, o.name, g.name) AS name_full,
                coalesce(o.country_code, g.country_code, '') AS country_code,
                coalesce(o.center_latitude, g.center_latitude)::float8 AS latitude,
                coalesce(o.center_longitude, g.center_longitude)::float8 AS longitude,
                c.property_count
         FROM hits h
         JOIN own_portal.regions g ON g.region_id = h.region_id
         LEFT JOIN own_portal.region_overrides o ON o.region_id = g.region_id
         JOIN LATERAL (SELECT count(*) AS property_count FROM own_portal.region_properties rp
                       WHERE rp.region_id = g.region_id) c ON c.property_count > 0
         ORDER BY c.property_count DESC, length(g.name), g.name, g.region_id
         LIMIT {limit}"
    )
    .select_as()
    .await
}

/// A city as our properties spell it.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct City {
    pub city: String,
    pub country_code: String,
    pub property_count: i64,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

/// Cities that start with `text`, those with the most properties first. Of two with the same name and number
/// the one without a country comes last.
pub async fn cities(text: &str, limit: u64) -> Result<Vec<City>> {
    let (start, limit) = (pattern::starting_with(text), limit as i64);
    db::query!(
        "SELECT p.city, coalesce(p.country_code, '') AS country_code, count(*) AS property_count,
                min(p.latitude)::float8 AS latitude, min(p.longitude)::float8 AS longitude
         FROM own_portal.properties p
         WHERE p.city ILIKE {start} AND p.city <> ''
         GROUP BY p.city, coalesce(p.country_code, '')
         ORDER BY count(*) DESC, length(p.city), p.city, coalesce(p.country_code, '') DESC
         LIMIT {limit}"
    )
    .select_as()
    .await
}

/// A hotel, shown as the property it presents.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Hotel {
    pub property_id: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub star: Option<f64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

/// Hotels of which a property's name contains `text`, or starts with it when `text` is too short for
/// the index of parts. The shortest matching name comes first.
///
/// Each hotel comes once, whichever of its suppliers' names matches. Four times the limit is read
/// before that, so that the properties of one hotel do not take the places of others.
pub async fn hotels(text: &str, limit: u64) -> Result<Vec<Hotel>> {
    let pattern = if text.chars().count() < 3 {
        pattern::starting_with(text)
    } else {
        pattern::containing(text)
    };
    let (limit, reach) = (limit as i64, limit as i64 * 4);
    db::query!(
        "WITH matched AS (
             SELECT p.property_id, p.name FROM own_portal.properties p
             WHERE p.name ILIKE {pattern}
             ORDER BY length(p.name), p.name, p.property_id
             LIMIT {reach}
         ), hotels AS (
             SELECT DISTINCT ON (hm.hotel_id) hm.hotel_id, length(m.name) AS rank_length, m.name AS rank_name
             FROM matched m
             JOIN own_portal.hotel_members hm ON hm.property_id = m.property_id
             ORDER BY hm.hotel_id, length(m.name), m.name
         )
         SELECT p.property_id, p.name, coalesce(p.city, '') AS city, coalesce(p.country_code, '') AS country_code,
                own_portal.effective_star(p.star_rating, p.rating_value)::float8 AS star,
                p.latitude::float8 AS latitude, p.longitude::float8 AS longitude
         FROM hotels h
         JOIN own_portal.hotels ch ON ch.hotel_id = h.hotel_id
         JOIN LATERAL (
             SELECT pm.property_id FROM own_portal.hotel_members pm
             WHERE pm.hotel_id = h.hotel_id
             ORDER BY (pm.property_id IS NOT DISTINCT FROM ch.primary_property_id) DESC, pm.property_id
             LIMIT 1
         ) shown ON true
         JOIN own_portal.properties p ON p.property_id = shown.property_id
         ORDER BY h.rank_length, h.rank_name, h.hotel_id
         LIMIT {limit}"
    )
    .select_as()
    .await
}
