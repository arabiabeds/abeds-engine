//! Which regions of one supplier a zone of another one could be, and how many of its hotels say so.
//!
//! A supplier such as Juniper has zones of which only the name is known. A hotel of it writes the name of its zone down as
//! its city. Another supplier has regions with an outline, and tells which hotels are in each. So a hotel that both of them
//! sell knows a zone and some regions, and counts for every one of these regions that is called like the zone.

use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::text_array::TextArray;

/// What a zone can be: something with hotels in it. A station or a sight is no zone, even when it is called like one.
const KINDS: [&str; 5] = [
    "city",
    "neighborhood",
    "multi_city_vicinity",
    "province_state",
    "high_level_region",
];

/// A zone, a region with its name, and the destinations of ours that the two belong to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, db::FromRow)]
pub struct ZoneCandidate {
    pub zone_destination_id: String,
    pub zone_region_id: String,
    pub zone_name: String,
    /// The hotels of the zone, and those of them that the other supplier sells too.
    pub zone_hotels: i32,
    pub merged: i32,
    pub target_destination_id: String,
    pub target_region_id: String,
    pub target_name: String,
    pub target_name_full: String,
    pub target_type: String,
    pub target_country: String,
    /// How many of the merged hotels are in the region.
    pub votes: i32,
    /// The destination of the region has a zone of the first supplier already.
    #[serde(skip)]
    pub target_taken: bool,
}

/// Every region of the supplier `regions_of` that could be a zone of `zones_of`, by zone, the one with the most hotels
/// first.
///
/// Left out are the zones that have a region of that supplier, and those that share their name with another zone of their
/// own supplier: a hotel tells only the name. It reads all hotels of both suppliers, which takes some ten seconds.
pub async fn zone_candidates(zones_of: &str, regions_of: &str) -> Result<Vec<ZoneCandidate>> {
    let kinds = TextArray(&KINDS);
    db::query!(
        "WITH zones AS (
             SELECT z.region_id, z.name, z.spelling, m.destination_id, z.supplier_id
             FROM (
                 SELECT g.region_id, g.name, g.supplier_id, lower(g.name) AS spelling,
                        count(*) OVER (PARTITION BY lower(g.name)) AS namesakes
                 FROM own_portal.regions g
                 JOIN own_portal.suppliers s ON s.id = g.supplier_id
                 WHERE s.code = {zones_of}) z
             JOIN own_portal.destination_members m ON m.region_id = z.region_id
             WHERE z.namesakes = 1 AND btrim(z.name) <> ''
               AND NOT EXISTS (
                   SELECT 1
                   FROM own_portal.destination_members om
                   JOIN own_portal.regions og ON og.region_id = om.region_id
                   JOIN own_portal.suppliers os ON os.id = og.supplier_id
                   WHERE om.destination_id = m.destination_id AND os.code = {regions_of})
         ),
         hotels AS MATERIALIZED (
             SELECT DISTINCT z.region_id, m.hotel_id,
                    EXISTS (
                        SELECT 1
                        FROM own_portal.hotel_members om
                        JOIN own_portal.properties op ON op.property_id = om.property_id
                        JOIN own_portal.suppliers os ON os.id = op.supplier_id
                        WHERE om.hotel_id = m.hotel_id AND os.code = {regions_of}) AS is_merged
             FROM zones z
             JOIN own_portal.properties p ON p.supplier_id = z.supplier_id AND lower(p.city) = z.spelling
             JOIN own_portal.hotel_members m ON m.property_id = p.property_id
         ),
         votes AS (
             SELECT z.region_id, r.region_id AS target_region_id, count(DISTINCT h.hotel_id) AS votes
             FROM hotels h
             JOIN zones z ON z.region_id = h.region_id
             JOIN own_portal.hotel_members m ON m.hotel_id = h.hotel_id
             JOIN own_portal.properties p ON p.property_id = m.property_id
             JOIN own_portal.suppliers s ON s.id = p.supplier_id
             JOIN own_portal.region_properties rp ON rp.property_id = p.property_id
             JOIN own_portal.regions r ON r.region_id = rp.region_id
             WHERE h.is_merged AND s.code = {regions_of} AND r.type = ANY({kinds}::text[])
               AND lower(unaccent(z.name)) IN (
                   lower(unaccent(r.name)), lower(unaccent(btrim(split_part(r.name_full, ',', 1)))))
             GROUP BY z.region_id, r.region_id
         )
         SELECT z.destination_id AS zone_destination_id, z.region_id AS zone_region_id, z.name AS zone_name,
                (SELECT count(*) FROM hotels h WHERE h.region_id = z.region_id)::int AS zone_hotels,
                (SELECT count(*) FROM hotels h WHERE h.region_id = z.region_id AND h.is_merged)::int AS merged,
                m.destination_id AS target_destination_id, r.region_id AS target_region_id, r.name AS target_name,
                coalesce(r.name_full, '') AS target_name_full, r.type AS target_type,
                coalesce(r.country_code, '') AS target_country, v.votes::int AS votes,
                EXISTS (
                    SELECT 1
                    FROM own_portal.destination_members om
                    JOIN own_portal.regions og ON og.region_id = om.region_id
                    WHERE om.destination_id = m.destination_id AND og.supplier_id = z.supplier_id) AS target_taken
         FROM votes v
         JOIN zones z ON z.region_id = v.region_id
         JOIN own_portal.regions r ON r.region_id = v.target_region_id
         JOIN own_portal.destination_members m ON m.region_id = r.region_id
         ORDER BY z.region_id COLLATE \"C\", v.votes DESC, r.region_id COLLATE \"C\""
    )
    .select_as()
    .await
}
