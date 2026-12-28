//! `own_portal.regions` as a partner browses them: a list, and one region with its outline.
//!
//! What an operator corrected (`region_overrides`) wins over what the supplier sent. Only a handful of
//! a million regions is corrected, and no index covers a name that comes from two tables, so a list
//! reads the two kinds apart and puts them together afterwards.

use std::collections::HashMap;

use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Builder, col};

use crate::pattern;
use crate::text_array::TextArray;

#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Region {
    pub region_id: String,
    pub kind: String,
    pub name: String,
    pub name_full: String,
    pub country_code: String,
    pub country_subdivision_code: String,
    pub iata_airport_code: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

const REGION: &str = "g.region_id, coalesce(g.type, '') AS kind, coalesce(o.name, g.name) AS name,
    coalesce(o.name_full, g.name_full, o.name, g.name) AS name_full,
    coalesce(o.country_code, g.country_code, '') AS country_code,
    coalesce(g.country_subdivision_code, '') AS country_subdivision_code,
    coalesce(g.iata_airport_code, '') AS iata_airport_code,
    coalesce(o.center_latitude, g.center_latitude)::float8 AS latitude,
    coalesce(o.center_longitude, g.center_longitude)::float8 AS longitude";

/// What a list of regions is narrowed by. An empty text or list filters nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter<'a> {
    /// A part of a name, also of the supplier's own one and of an alias.
    pub text: &'a str,
    /// In lower case.
    pub kinds: &'a [String],
    pub country_code: &'a str,
}

impl Filter<'_> {
    /// The regions as the supplier sent them. The conditions stand as the indexes have them.
    fn as_sent(&self) -> Builder {
        let query = db::table("own_portal.regions as g")
            .left_join(
                "own_portal.region_overrides as o",
                col("o.region_id").eq(col("g.region_id")),
            )
            .filter(col("o.region_id").is_null());
        let country_code = self.country_code;
        let in_country = db::raw!("upper(coalesce(g.country_code, '')) = upper({country_code})");
        let query = if country_code.is_empty() {
            query
        } else {
            query.filter(in_country)
        };
        self.narrow(query)
    }

    /// The regions an operator corrected.
    fn corrected(&self) -> Builder {
        let query = db::table("own_portal.regions as g").join(
            "own_portal.region_overrides as o",
            col("o.region_id").eq(col("g.region_id")),
        );
        let country_code = self.country_code;
        let in_country = db::raw!("upper(coalesce(o.country_code, g.country_code, '')) = upper({country_code})");
        let query = if country_code.is_empty() {
            query
        } else {
            query.filter(in_country)
        };
        self.narrow(query)
    }

    fn narrow(&self, mut query: Builder) -> Builder {
        if !self.text.is_empty() {
            let part = pattern::containing(self.text);
            query = query.filter(db::raw!(
                "g.name ILIKE {part} OR g.name_full ILIKE {part} OR o.name ILIKE {part} OR o.name_full ILIKE {part}
                 OR EXISTS (SELECT 1 FROM own_portal.region_aliases a
                            WHERE a.region_id = g.region_id AND a.alias ILIKE {part})"
            ));
        }
        if !self.kinds.is_empty() {
            let kinds = TextArray(self.kinds);
            query = query.filter(db::raw!("lower(g.type) = ANY({kinds}::text[])"));
        }
        query
    }
}

pub async fn count(filter: &Filter<'_>) -> Result<u64> {
    Ok(filter.as_sent().count().await? + filter.corrected().count().await?)
}

/// One page of the regions. The shortest names come first: for a part of a name they are the nearest.
pub async fn page(filter: &Filter<'_>, offset: u64, limit: u64) -> Result<Vec<Region>> {
    // No region beyond this place in its own half can be on the page.
    let reach = offset + limit;
    let as_sent = filter
        .as_sent()
        .select([db::raw!(AssertSqlSafe(REGION))])
        .order_by(db::raw!("length(g.name)"))
        .order_by("g.name")
        .order_by("g.region_id")
        .limit(reach);
    let corrected = filter
        .corrected()
        .select([db::raw!(AssertSqlSafe(REGION))])
        .order_by(db::raw!("length(coalesce(o.name, g.name))"))
        .order_by(db::raw!("coalesce(o.name, g.name)"))
        .order_by("g.region_id")
        .limit(reach);
    db::table(db::sub(db::union_all([as_sent, corrected]), "page"))
        .order_by(db::raw!("length(name)"))
        .order_by("name")
        .order_by("region_id")
        .offset(offset)
        .limit(limit)
        .get()
        .await
}

/// How many properties each of these regions has. One without any is missing.
pub async fn property_counts<T: AsRef<str>>(region_ids: &[T]) -> Result<HashMap<String, i64>> {
    let region_ids = TextArray(region_ids);
    let counts: Vec<(String, i64)> = db::query!(
        "SELECT region_id, count(*) FROM own_portal.region_properties
         WHERE region_id = ANY({region_ids}::text[])
         GROUP BY region_id"
    )
    .select_as()
    .await?;
    Ok(counts.into_iter().collect())
}

/// `None` when there is no such region.
pub async fn by_id(region_id: &str) -> Result<Option<Region>> {
    with_id(region_id)
        .select([db::raw!(AssertSqlSafe(REGION))])
        .first()
        .await
}

/// A place near a point.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Nearby {
    pub name: String,
    /// `point_of_interest`, `neighborhood` or `airport`.
    pub kind: String,
    pub latitude: f64,
    pub longitude: f64,
    /// As the crow flies, in metres.
    pub distance: f64,
}

/// What a guest finds near a point, the nearest first: up to six sights within 3 km, two neighbourhoods within 5 km
/// and two airports within 60 km. Every kind has a number of its own, or the sights of a city would leave no place for
/// its airport. An empty `country_code` stands for any.
///
/// The square around the point is what the index can look for. A degree of longitude gets shorter towards the poles, so
/// the square gets wider there, up to a limit.
pub async fn near(latitude: f64, longitude: f64, country_code: &str, limit: u64) -> Result<Vec<Nearby>> {
    let limit = limit as i64;
    db::query!(
        "WITH spot AS (
             SELECT {latitude}::float8 AS lat, {longitude}::float8 AS lng, cos(radians({latitude}::float8)) AS shrink,
                    0.55::float8 AS reach
         ), around AS (
             SELECT g.name, g.type AS kind, g.center_latitude::float8 AS latitude,
                    g.center_longitude::float8 AS longitude,
                    111320 * sqrt(power(g.center_latitude::float8 - spot.lat, 2)
                                  + power((g.center_longitude::float8 - spot.lng) * spot.shrink, 2)) AS distance
             FROM own_portal.regions g, spot
             WHERE g.type IN ('point_of_interest', 'neighborhood', 'airport') AND g.name <> ''
               AND g.center_latitude BETWEEN spot.lat - spot.reach AND spot.lat + spot.reach
               AND g.center_longitude BETWEEN spot.lng - spot.reach / greatest(spot.shrink, 0.2)
                                          AND spot.lng + spot.reach / greatest(spot.shrink, 0.2)
               AND ({country_code} = '' OR g.country_code = {country_code})
         ), ranked AS (
             SELECT *, row_number() OVER (PARTITION BY kind ORDER BY distance) AS place FROM around
             WHERE distance <= CASE kind WHEN 'point_of_interest' THEN 3000 WHEN 'neighborhood' THEN 5000 ELSE 60000 END
         )
         SELECT name, kind, latitude, longitude, distance FROM ranked
         WHERE place <= CASE kind WHEN 'point_of_interest' THEN 6 ELSE 2 END
         ORDER BY distance LIMIT {limit}"
    )
    .select_as()
    .await
}

/// The stored documents of a region.
#[derive(Clone, Debug, Default, db::FromRow)]
pub struct Documents {
    /// GeoJSON.
    pub outline: Option<String>,
    /// The regions it lies in, as the supplier lists them.
    pub ancestors: Option<String>,
}

pub async fn documents(region_id: &str) -> Result<Documents> {
    let documents = db::raw!("g.polygon::text AS outline, g.ancestors::text AS ancestors");
    let documents = with_id(region_id).select([documents]).first().await?;
    Ok(documents.unwrap_or_default())
}

fn with_id(region_id: &str) -> Builder {
    db::table("own_portal.regions as g")
        .left_join(
            "own_portal.region_overrides as o",
            col("o.region_id").eq(col("g.region_id")),
        )
        .filter(col("g.region_id").eq(region_id))
}

/// The properties of a region, by id, at most `limit` of them.
pub async fn property_ids(region_id: &str, limit: u64) -> Result<Vec<String>> {
    db::table("own_portal.region_properties")
        .filter(col("region_id").eq(region_id))
        .order_by("property_id")
        .limit(limit)
        .pluck("property_id")
        .await
}
