//! How the queue of the pairs of rooms shows them.

use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::text_array::TextArray;

/// A room of ours, shown as the supplier's room that it presents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, db::FromRow)]
pub struct Room {
    pub canonical_room_id: String,
    pub source_room_id: String,
    pub supplier: String,
    /// The supplier's code of the hotel.
    pub prop_code: String,
    pub name: String,
    #[serde(skip)]
    pub hotel_id: String,
    #[serde(skip)]
    pub hotel_name: String,
}

/// These rooms, as far as they are still there, in no particular order.
pub async fn rooms(ids: &[&str]) -> Result<Vec<Room>> {
    let ids = TextArray(ids);
    db::query!(
        "SELECT DISTINCT ON (c.room_id) c.room_id AS canonical_room_id, coalesce(r.room_id, '') AS source_room_id,
                coalesce(s.code, '') AS supplier, coalesce(p.supplier_code, '') AS prop_code,
                coalesce(r.name, c.name, '') AS name, c.hotel_id, coalesce(h.name, '') AS hotel_name
         FROM own_portal.hotel_rooms c
         JOIN own_portal.hotels h ON h.hotel_id = c.hotel_id
         LEFT JOIN own_portal.hotel_room_members m ON m.room_id = c.room_id
         LEFT JOIN own_portal.rooms r ON r.room_id = m.source_room_id
         LEFT JOIN own_portal.properties p ON p.property_id = r.property_id
         LEFT JOIN own_portal.suppliers s ON s.id = p.supplier_id
         WHERE c.room_id = ANY({ids}::text[])
         ORDER BY c.room_id, (m.source_room_id = c.primary_source_room_id) DESC NULLS LAST, m.source_room_id"
    )
    .select_as()
    .await
}
