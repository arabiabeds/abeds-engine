//! The hotels that we have where a supplier sells. Those in its list are looked for among them.
//!
//! Both reads answer with everything there is, tens of thousands of rows for a large country. They are for jobs, never for a
//! page.

use laravel::Result;
use laravel::db;
use serde::{Deserialize, Serialize};

use crate::text_array::TextArray;

/// One of our hotels. An empty text is one that nobody has stated.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::FromRow)]
pub struct MarketHotel {
    pub hotel_id: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    /// Both 0 when nobody knows where it is.
    pub latitude: f64,
    pub longitude: f64,
    /// 0 when nobody has rated it.
    pub star_rating: f64,
    // The next four are those of its first property.
    pub address: String,
    pub postal_code: String,
    pub phone: String,
    pub category: String,
    /// What each supplier calls it, as `expedia:10962533`: the code of the supplier, and that of its property.
    #[db(json)]
    pub members: Vec<String>,
}

/// The hotels of some countries, by id.
///
/// A hotel belongs to a country when it says so itself, or when one of its properties does. One without any country counts
/// where it lies: a supplier can leave the country out everywhere, and then it is missing from every second hotel. It has to
/// lie in the box around the others. The half percent of them that lies farthest out does not count for the box, because one
/// hotel at a wrong place would stretch it over an ocean.
pub async fn hotels(countries: &[String]) -> Result<Vec<MarketHotel>> {
    let countries = TextArray(countries);
    db::query!(
        "WITH in_country AS (
             SELECT h.hotel_id FROM own_portal.hotels h WHERE h.country_code = ANY({countries}::text[])
             UNION
             SELECT m.hotel_id
             FROM own_portal.properties p
             JOIN own_portal.hotel_members m ON m.property_id = p.property_id
             WHERE p.country_code = ANY({countries}::text[])
         ),
         box AS (
             SELECT percentile_cont(0.005) WITHIN GROUP (ORDER BY h.latitude) - 0.5 AS south,
                    percentile_cont(0.995) WITHIN GROUP (ORDER BY h.latitude) + 0.5 AS north,
                    percentile_cont(0.005) WITHIN GROUP (ORDER BY h.longitude) - 0.5 AS west,
                    percentile_cont(0.995) WITHIN GROUP (ORDER BY h.longitude) + 0.5 AS east
             FROM own_portal.hotels h
             JOIN in_country USING (hotel_id)
             WHERE NOT (h.latitude = 0 AND h.longitude = 0)
         ),
         market AS (
             SELECT hotel_id FROM in_country
             UNION
             SELECT h.hotel_id
             FROM own_portal.hotels h, box
             WHERE coalesce(h.country_code, '') = ''
               AND h.latitude BETWEEN box.south AND box.north AND h.longitude BETWEEN box.west AND box.east
         )
         SELECT h.hotel_id, coalesce(h.name, '') AS name, coalesce(h.city, '') AS city,
                coalesce(h.country_code, '') AS country_code, coalesce(h.latitude, 0)::float8 AS latitude,
                coalesce(h.longitude, 0)::float8 AS longitude, coalesce(h.star_rating, 0)::float8 AS star_rating,
                coalesce(first.address_line1, '') AS address, coalesce(first.postal_code, '') AS postal_code,
                coalesce(first.phone, '') AS phone, coalesce(first.category_name, '') AS category,
                coalesce(member.codes, '[]') AS members
         FROM market
         JOIN own_portal.hotels h USING (hotel_id)
         LEFT JOIN LATERAL (
             SELECT p.address_line1, p.postal_code, p.phone, p.category_name
             FROM own_portal.hotel_members m
             JOIN own_portal.properties p ON p.property_id = m.property_id
             WHERE m.hotel_id = h.hotel_id
             ORDER BY (p.property_id = h.primary_property_id) DESC, p.property_id
             LIMIT 1
         ) first ON true
         LEFT JOIN LATERAL (
             SELECT jsonb_agg(s.code || ':' || of.code ORDER BY s.code, of.code) AS codes
             FROM own_portal.hotel_members m
             JOIN own_portal.properties p ON p.property_id = m.property_id
             JOIN own_portal.suppliers s ON s.id = p.supplier_id AND s.code <> ''
             CROSS JOIN LATERAL (SELECT coalesce(p.supplier_code, p.property_id) AS code) of
             WHERE m.hotel_id = h.hotel_id
         ) member ON true
         ORDER BY h.hotel_id"
    )
    .select_as()
    .await
}

/// What the towns, districts and provinces of some countries are called, in no order.
///
/// A sight is none of them. The mosque of Sultanahmet would make a place of the word Sultan, and a word that names a place
/// tells nothing about a hotel.
pub async fn place_names(countries: &[String]) -> Result<Vec<String>> {
    let countries = TextArray(countries);
    db::query!(
        "SELECT p.state_province
         FROM own_portal.properties p
         WHERE p.country_code = ANY({countries}::text[]) AND p.state_province <> ''
         UNION
         SELECT r.name
         FROM own_portal.regions r
         WHERE r.country_code = ANY({countries}::text[]) AND r.name <> ''
           AND r.type IN
               ('city', 'neighborhood', 'province_state', 'multi_city_vicinity', 'high_level_region', 'country')"
    )
    .select_as()
    .await
}
