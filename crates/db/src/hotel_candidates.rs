//! The hotels that a matching run holds against each other: those of one supplier, what each could be at another one, and
//! everything our hotels hold.
//!
//! A run looks at every hotel of the catalogue, each with up to [`FANOUT`] others. [`counterparts`] therefore answers with
//! the ids and the words of the names only, and the caller reads the hotels in full ([`members`]) when their turn comes.

use std::collections::BTreeMap;

use laravel::Result;
use laravel::db;
use serde::Serialize;

use abeds_foundation::json;

use crate::text_array::TextArray;

/// How many counterparts a hotel gets. They are the best ones by name and distance, and a larger number has not found any
/// more pairs.
const FANOUT: i64 = 25;

/// A property that belongs to one of our hotels. What its supplier does not state about name, city, country and place is
/// taken from our hotel, whose row is a copy of the first property that it held.
#[derive(Clone, Debug, db::FromRow)]
pub struct Member {
    pub hotel_id: String,
    pub property_id: String,
    /// Empty for a supplier without a code.
    pub supplier: String,
    pub supplier_code: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub postal_code: String,
    pub address: String,
    pub phone: String,
    /// Both 0 when nobody knows where it is.
    pub latitude: f64,
    pub longitude: f64,
    /// 0 when nobody has rated it.
    pub star_rating: f64,
    /// The codes that this property has at other suppliers, by the code of the supplier, as its own content tells.
    #[db(json)]
    pub source_refs: BTreeMap<String, String>,
}

/// A hotel, and what its counterparts are looked for by.
#[derive(Clone, Debug, Serialize)]
pub struct Asked<'a> {
    pub hotel_id: &'a str,
    pub name: &'a str,
    pub city: &'a str,
    /// Both `None` when nobody knows where it is.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// The code that the property has at the other supplier. Empty when its content does not tell.
    pub reference: &'a str,
    /// Whose properties the hotel holds. A supplier lists a hotel once, so none of them may be in a counterpart.
    pub suppliers: Vec<&'a str>,
}

/// What a hotel could be: another hotel of ours, and its property of the supplier that was asked for.
#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Counterpart {
    /// The hotel that it was found for.
    pub asked: String,
    pub hotel_id: String,
    pub property_id: String,
    pub name: String,
    pub city: String,
}

/// The hotels after `after` that hold a property of `supplier` and none of `other`, by id. `among` leaves only those of a
/// list.
pub async fn unmatched(
    supplier: &str,
    other: &str,
    among: Option<&[String]>,
    after: &str,
    limit: i64,
) -> Result<Vec<String>> {
    let is_narrowed = among.is_some();
    let among = TextArray(among.unwrap_or_default());
    db::query!(
        "SELECT DISTINCT m.hotel_id
         FROM own_portal.suppliers s
         JOIN own_portal.properties p ON p.supplier_id = s.id
         JOIN own_portal.hotel_members m ON m.property_id = p.property_id
         WHERE s.code = {supplier} AND m.hotel_id > {after}
           AND (NOT {is_narrowed} OR m.hotel_id = ANY({among}::text[]))
           AND NOT EXISTS (
               SELECT 1
               FROM own_portal.hotel_members om
               JOIN own_portal.properties op ON op.property_id = om.property_id
               JOIN own_portal.suppliers os ON os.id = op.supplier_id
               WHERE om.hotel_id = m.hotel_id AND os.code = {other})
         ORDER BY m.hotel_id
         LIMIT {limit}"
    )
    .select_as()
    .await
}

/// Everything that these hotels hold, by hotel and property.
///
/// The stars of a hotel with one property are those that our own people may have corrected on it. Of a hotel with several
/// ones each property says it by itself.
pub async fn members<T: AsRef<str> + Sync>(hotel_ids: &[T]) -> Result<Vec<Member>> {
    let hotel_ids = TextArray(hotel_ids);
    db::query!(
        "SELECT m.hotel_id, p.property_id, coalesce(s.code, '') AS supplier,
                coalesce(p.supplier_code, '') AS supplier_code,
                coalesce(nullif(p.name, ''), h.name, '') AS name,
                coalesce(nullif(p.city, ''), h.city, '') AS city,
                coalesce(nullif(p.country_code, ''), h.country_code, '') AS country_code,
                coalesce(p.postal_code, '') AS postal_code, coalesce(p.address_line1, '') AS address,
                coalesce(p.phone, '') AS phone,
                coalesce(CASE WHEN at.is_stated THEN p.latitude ELSE h.latitude END, 0)::float8 AS latitude,
                coalesce(CASE WHEN at.is_stated THEN p.longitude ELSE h.longitude END, 0)::float8 AS longitude,
                coalesce(CASE WHEN count(*) OVER (PARTITION BY m.hotel_id) = 1
                              THEN coalesce(h.star_rating, of.stars) ELSE coalesce(of.stars, h.star_rating) END,
                         0)::float8 AS star_rating,
                coalesce(nullif(p.attributes->'source_refs', 'null'), '{{}}') AS source_refs
         FROM own_portal.hotel_members m
         JOIN own_portal.hotels h ON h.hotel_id = m.hotel_id
         JOIN own_portal.properties p ON p.property_id = m.property_id
         JOIN own_portal.suppliers s ON s.id = p.supplier_id
         CROSS JOIN LATERAL (SELECT p.latitude IS NOT NULL AND p.longitude IS NOT NULL AS is_stated) at
         CROSS JOIN LATERAL (SELECT own_portal.effective_star(p.star_rating, p.rating_value) AS stars) of
         WHERE m.hotel_id = ANY({hotel_ids}::text[])
         ORDER BY m.hotel_id, p.property_id"
    )
    .select_as()
    .await
}

/// What each of these hotels could be at `supplier`, by hotel, the likeliest first.
///
/// ```text
/// it is on the map:      everything within 2 km, whatever the two call their city,
///                        and what has a similar name within 30 km, because one of them may be on the map at the wrong place
/// it is not:             what has a similar name in a city that is written alike
/// its content tells:     the property with that code, which also comes first
/// ```
///
/// Of a hotel that is on the map only the words of the names are compared in the second step. The operator `%`, which the
/// index of the names can answer, is four times slower there: it finds tens of thousands of names all over the world
/// before the place cuts them down. Without a place it is the only index there is, and such a hotel takes twenty times as
/// long as another one.
///
/// Equally likely ones come by their ids, so that a run over the same hotels finds the same pairs.
pub async fn counterparts(supplier: &str, asked: &[Asked<'_>]) -> Result<Vec<Counterpart>> {
    let asked = json::to_raw(&asked)?.get().to_owned();
    db::query!(
        "SELECT c.hotel_id AS asked, x.hotel_id, x.property_id, x.name, x.city
         FROM jsonb_to_recordset({asked}::text::jsonb) AS c (
             hotel_id text, name text, city text, latitude float8, longitude float8, reference text, suppliers text[])
         CROSS JOIN LATERAL (
             SELECT ST_SetSRID(ST_MakePoint(c.longitude, c.latitude), 4326)::geography AS geog
         ) here
         CROSS JOIN LATERAL (
             SELECT h.hotel_id, p.property_id, coalesce(nullif(p.name, ''), h.name, '') AS name,
                    coalesce(nullif(p.city, ''), h.city, '') AS city,
                    row_number() OVER (
                        ORDER BY (c.reference <> '' AND p.supplier_code = c.reference) DESC,
                                 similarity(h.name, c.name)
                                 + (1 - least(ST_Distance(h.geog, here.geog), 2000) / 2000) DESC,
                                 h.hotel_id, p.property_id) AS place
             FROM (
                 SELECT near.hotel_id FROM own_portal.hotels near WHERE ST_DWithin(near.geog, here.geog, 2000)
                 UNION
                 SELECT alike.hotel_id
                 FROM own_portal.hotels alike
                 WHERE c.name <> '' AND ST_DWithin(alike.geog, here.geog, 30000)
                   AND similarity(alike.name, c.name) >= 0.3
                 UNION
                 SELECT alike.hotel_id
                 FROM own_portal.hotels alike
                 WHERE here.geog IS NULL AND c.name <> '' AND c.city <> ''
                   AND alike.name % c.name AND similarity(alike.name, c.name) >= 0.3
                   AND lower(unaccent(alike.city)) = lower(unaccent(c.city))
                 UNION
                 SELECT named.hotel_id
                 FROM own_portal.suppliers s
                 JOIN own_portal.properties p ON p.supplier_id = s.id
                 JOIN own_portal.hotel_members named ON named.property_id = p.property_id
                 WHERE c.reference <> '' AND s.code = {supplier} AND p.supplier_code = c.reference
             ) found
             JOIN own_portal.hotels h ON h.hotel_id = found.hotel_id
             JOIN own_portal.hotel_members m ON m.hotel_id = h.hotel_id
             JOIN own_portal.properties p ON p.property_id = m.property_id
             JOIN own_portal.suppliers s ON s.id = p.supplier_id
             WHERE s.code = {supplier}
               AND NOT EXISTS (
                   SELECT 1
                   FROM own_portal.hotel_members om
                   JOIN own_portal.properties op ON op.property_id = om.property_id
                   JOIN own_portal.suppliers os ON os.id = op.supplier_id
                   WHERE om.hotel_id = h.hotel_id AND os.code = ANY(c.suppliers))
             ORDER BY place
             LIMIT {FANOUT}
         ) x
         ORDER BY c.hotel_id, x.place"
    )
    .select_as()
    .await
}
