//! The rooms of suppliers that a matching run holds against each other.
//!
//! A run goes over the catalogue a page of hotels at a time. The ids of a page are read by themselves, because a page whose
//! hotels have no rooms is not the end of the catalogue.

use laravel::Result;
use laravel::db::{self, AssertSqlSafe, col};

use crate::text_array::TextArray;

/// A supplier's room, and the room of ours that it belongs to.
#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Candidate {
    pub canonical_hotel_id: String,
    pub canonical_room_id: String,
    pub source_room_id: String,
    pub property_id: String,
    /// Empty for a supplier without a code.
    pub supplier_code: String,
    pub supplier_property_code: String,
    pub name: String,
    pub room_code: String,
}

/// Rooms of ours that are one, as the supplier that lists them itself says.
#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Group {
    pub hotel_id: String,
    pub property_id: String,
    /// What they have in common: the first part of their codes, or their name.
    pub name: String,
    /// Two or more, in order.
    #[db(json)]
    pub room_ids: Vec<String>,
}

const ROOMS: &str = "own_portal.properties p
    JOIN own_portal.suppliers s ON s.id = p.supplier_id
    JOIN own_portal.rooms r ON r.property_id = p.property_id
    JOIN own_portal.hotel_room_members m ON m.source_room_id = r.room_id
    JOIN own_portal.hotel_rooms c ON c.room_id = m.room_id";
/// A room of ours follows its hotel, so the two belong together. One whose property has gone to another hotel is left out.
const OF_OUR_HOTEL: &str =
    "JOIN own_portal.hotel_members h ON h.property_id = p.property_id AND h.hotel_id = c.hotel_id";
/// The columns of a [`Candidate`].
const CANDIDATE: &str = "c.hotel_id AS canonical_hotel_id, c.room_id AS canonical_room_id, r.room_id AS source_room_id,
    p.property_id, coalesce(s.code, '') AS supplier_code, coalesce(p.supplier_code, '') AS supplier_property_code,
    r.name, coalesce(r.supplier_code, '') AS room_code";
/// Everything that a supplier says about a room beside its code.
const LIKENESS: &str = "btrim(r.name), r.bed_groups, r.occupancy, r.area_sq_m, r.area_sq_ft,
    own_portal.room_amenities(r.amenity_ids, r.amenities), r.descriptions";

/// The first `limit` rooms of one hotel, or of all of them, hotel by hotel.
pub async fn candidates(hotel_id: Option<&str>, limit: u64) -> Result<Vec<Candidate>> {
    db::table(db::raw!(AssertSqlSafe(format!("{ROOMS} {OF_OUR_HOTEL}"))))
        .select([db::raw!(AssertSqlSafe(CANDIDATE))])
        .filter(hotel_id.map(|hotel_id| col("h.hotel_id").eq(hotel_id)))
        .order_by("h.hotel_id")
        .order_by("r.name")
        .order_by("r.room_id")
        .limit(limit)
        .get()
        .await
}

/// The next `limit` hotels of ours after `after` that several suppliers sell.
pub async fn next_shared_hotels(after: &str, limit: i64) -> Result<Vec<String>> {
    db::query!(
        "SELECT m.hotel_id
         FROM own_portal.hotel_members m
         JOIN own_portal.properties p ON p.property_id = m.property_id
         WHERE m.hotel_id > {after}
         GROUP BY m.hotel_id
         HAVING count(DISTINCT p.supplier_id) > 1
         ORDER BY m.hotel_id
         LIMIT {limit}"
    )
    .select_as()
    .await
}

/// The rooms of all suppliers of these hotels, hotel by hotel.
pub async fn of_hotels(hotel_ids: &[String]) -> Result<Vec<Candidate>> {
    let statement = format!(
        "SELECT {CANDIDATE}
         FROM {ROOMS} {OF_OUR_HOTEL}
         WHERE h.hotel_id = ANY($1::text[])
         ORDER BY h.hotel_id, r.name, r.room_id"
    );
    of(statement, hotel_ids).await
}

/// The next `limit` hotels of these suppliers after `after` that have rooms, by their ids as properties.
pub async fn next_properties(suppliers: &[String], after: &str, limit: i64) -> Result<Vec<String>> {
    let suppliers = TextArray(suppliers);
    db::query!(
        "SELECT p.property_id
         FROM own_portal.properties p
         WHERE p.supplier_id IN (SELECT id FROM own_portal.suppliers WHERE code = ANY({suppliers}::text[]))
           AND p.property_id > {after}
           AND EXISTS (SELECT 1 FROM own_portal.rooms r WHERE r.property_id = p.property_id)
         ORDER BY p.property_id
         LIMIT {limit}"
    )
    .select_as()
    .await
}

/// The rooms of these properties, property by property.
pub async fn of_properties(property_ids: &[String]) -> Result<Vec<Candidate>> {
    let statement = format!(
        "SELECT {CANDIDATE}
         FROM {ROOMS}
         WHERE p.property_id = ANY($1::text[])
         ORDER BY p.property_id, r.room_id"
    );
    of(statement, property_ids).await
}

/// The rooms that a property lists once for every rate plan, as HyperGuest does: `K1RRD(OD12BB)` is the room `K1RRD` under
/// the plan `OD12BB`. The property has to say so itself in its list of plans, and nothing else may tell the rooms apart.
pub async fn rate_code_groups(property_ids: &[String]) -> Result<Vec<Group>> {
    let statement = format!(
        "WITH plans AS MATERIALIZED (
             SELECT p.property_id, p.attributes -> s.code -> 'room_rate_plans' AS of_rooms
             FROM own_portal.properties p
             JOIN own_portal.suppliers s ON s.id = p.supplier_id
             WHERE p.property_id = ANY($1::text[])
         )
         SELECT c.hotel_id, r.property_id, code.parts[1] AS name,
                jsonb_agg(DISTINCT c.room_id ORDER BY c.room_id) AS room_ids
         FROM plans
         JOIN own_portal.rooms r ON r.property_id = plans.property_id
         CROSS JOIN LATERAL regexp_match(r.supplier_code, '^([^()]+)\\(([^()]+)\\)$') AS code (parts)
         JOIN own_portal.hotel_room_members m ON m.source_room_id = r.room_id
         JOIN own_portal.hotel_rooms c ON c.room_id = m.room_id
         WHERE plans.of_rooms -> r.supplier_code = jsonb_build_array(code.parts[2])
         GROUP BY c.hotel_id, r.property_id, code.parts[1], {LIKENESS}
         HAVING count(DISTINCT c.room_id) > 1
         ORDER BY r.property_id, name, min(r.supplier_code)"
    );
    of(statement, property_ids).await
}

/// The rooms that nothing tells apart, not even their photos. Expedia lists some rooms several times.
///
/// Most rooms of Expedia with one name are different ones: another bed, another view, another photo. The photos are in the
/// raw content of the property, which is large, so they are read only where everything else is the same already.
pub async fn identical_groups(property_ids: &[String]) -> Result<Vec<Group>> {
    let statement = format!(
        "WITH alike AS MATERIALIZED (
             SELECT r.property_id, btrim(r.name) AS name, array_agg(r.room_id) AS rooms
             FROM own_portal.rooms r
             WHERE r.property_id = ANY($1::text[])
             GROUP BY r.property_id, {LIKENESS}
             HAVING count(*) > 1
         )
         SELECT c.hotel_id, alike.property_id, alike.name,
                jsonb_agg(DISTINCT c.room_id ORDER BY c.room_id) AS room_ids
         FROM alike
         JOIN own_portal.properties p ON p.property_id = alike.property_id
         JOIN own_portal.rooms r ON r.room_id = ANY(alike.rooms)
         CROSS JOIN LATERAL (
             SELECT coalesce(jsonb_agg(DISTINCT image -> 'links'), '[]') AS links
             FROM jsonb_path_query(p.raw_payload -> 'rooms' -> r.room_id, 'lax $.images[*]') AS image) AS photos
         JOIN own_portal.hotel_room_members m ON m.source_room_id = r.room_id
         JOIN own_portal.hotel_rooms c ON c.room_id = m.room_id
         GROUP BY c.hotel_id, alike.property_id, alike.name, alike.rooms, photos.links
         HAVING count(DISTINCT c.room_id) > 1
         ORDER BY alike.property_id, alike.name, min(r.supplier_code)"
    );
    of(statement, property_ids).await
}

/// What a statement tells about the hotels with these ids.
async fn of<T: db::FromRow>(statement: String, ids: &[String]) -> Result<Vec<T>> {
    db::default_connection()?
        .query(AssertSqlSafe(statement))
        .bind(&TextArray(ids))
        .select_as()
        .await
}
