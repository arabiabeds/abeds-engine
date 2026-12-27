//! What the whole catalogue says about a phone number, the name of a city, a place on the map and a photo.
//!
//! A matching run reads each of these once, before it looks at the first pair. Every statement goes over all properties, so
//! nobody may wait for one: a request never asks for them.

use laravel::Result;
use laravel::db;

/// The numbers that say nothing about a hotel, because one supplier has them on `of_one_supplier` of its properties, or
/// more than `in_all` properties have them: a switchboard, a chain, a property manager.
///
/// A number is its last nine digits, and it needs seven. That is what the matching compares.
pub async fn shared_phones(of_one_supplier: i64, in_all: i64) -> Result<Vec<String>> {
    db::query!(
        r"SELECT number
          FROM (
              SELECT right(regexp_replace(phone, '\D', '', 'g'), 9) AS number, supplier_id, count(*) AS properties
              FROM own_portal.properties
              WHERE length(regexp_replace(phone, '\D', '', 'g')) >= 7
              GROUP BY 1, 2
          ) n
          GROUP BY number
          HAVING max(properties) >= {of_one_supplier} OR sum(properties) > {in_all}"
    )
    .select_as()
    .await
}

/// Two names that two suppliers have for the city of one hotel, and how many hotels say so. The same two may come back in
/// several spellings.
pub async fn city_names() -> Result<Vec<(String, String, i64)>> {
    db::query!(
        "SELECT lower(btrim(p1.city)), lower(btrim(p2.city)), count(DISTINCT m1.hotel_id)
         FROM own_portal.hotel_members m1
         JOIN own_portal.hotel_members m2 ON m2.hotel_id = m1.hotel_id
         JOIN own_portal.properties p1 ON p1.property_id = m1.property_id
         JOIN own_portal.properties p2 ON p2.property_id = m2.property_id
         WHERE p1.supplier_id < p2.supplier_id AND btrim(p1.city) <> '' AND btrim(p2.city) <> ''
           AND lower(btrim(p1.city)) <> lower(btrim(p2.city))
         GROUP BY 1, 2"
    )
    .select_as()
    .await
}

/// The places on the map where one supplier has at least `properties` of its own, as latitude and longitude in units of
/// 0.00001 degrees. It has put the middle of a town there, not the hotels.
pub async fn stamped_places(properties: i64) -> Result<Vec<(i64, i64)>> {
    db::query!(
        "SELECT DISTINCT latitude, longitude
         FROM (
             SELECT supplier_id, round(p.latitude * 100000)::bigint AS latitude,
                    round(p.longitude * 100000)::bigint AS longitude
             FROM own_portal.properties p
             WHERE p.latitude IS NOT NULL AND p.longitude IS NOT NULL AND NOT (p.latitude = 0 AND p.longitude = 0)
             GROUP BY 1, 2, 3
             HAVING count(*) >= {properties}
         ) s"
    )
    .select_as()
    .await
}

/// The photos that more than `properties` have: a logo, a picture of the beach. A photo is known by its hash.
pub async fn generic_photos(properties: i64) -> Result<Vec<i64>> {
    db::query!(
        "SELECT dhash
         FROM own_portal.property_image_hashes
         WHERE status = 'ok' AND dhash IS NOT NULL
         GROUP BY dhash
         HAVING count(DISTINCT property_id) > {properties}"
    )
    .select_as()
    .await
}
