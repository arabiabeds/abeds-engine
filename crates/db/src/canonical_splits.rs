//! A supplier's hotel leaves the hotel of ours that it was put into, because it is a different one.
//!
//! This is how a wrong merge is undone, one member at a time. The member gets a hotel of its own, its rooms go with it,
//! and the pair is kept as rejected, so that no matching run puts the two together again.

use laravel::Result;
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::canonical_merges::{Entity, present_a_member};
use crate::mapping_proposals::REJECTED;

/// How a member came to where it is.
const METHOD: &str = "detached";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Split {
    /// The hotel it was taken out of.
    pub hotel_id: String,
    pub new_hotel_id: String,
    /// How many of the supplier's rooms went with it.
    pub rooms_moved: i64,
}

/// Why a supplier's hotel stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It belongs to no hotel of ours, or the supplier has no such hotel.
    NotMapped,
    OnlyMember,
}

/// Takes the supplier's hotel `property_id` out of its hotel, on behalf of `by`. An empty `reason` is kept as none.
pub async fn detach(
    tx: &mut Transaction<'_>,
    property_id: &str,
    reason: &str,
    by: &str,
) -> Result<Result<Split, Refusal>> {
    let Some(hotel_id) = lock_hotel_of(tx, property_id).await? else {
        return Ok(Err(Refusal::NotMapped));
    };
    let members = db::query!(
        tx,
        "SELECT count(*) FROM own_portal.hotel_members WHERE hotel_id = {hotel_id}"
    );
    if members.scalar::<i64>().await?.unwrap_or(0) < 2 {
        return Ok(Err(Refusal::OnlyMember));
    }

    let new_hotel_id = add_hotel(tx, property_id, by).await?;
    db::query!(
        tx,
        "UPDATE own_portal.hotel_members
         SET hotel_id = {new_hotel_id}, method = {METHOD}, mapped_by = {by}, confidence = NULL
         WHERE property_id = {property_id}"
    )
    .update()
    .await?;
    move_rooms(tx, property_id, &hotel_id, &new_hotel_id, by).await?;
    present_a_member(tx, Entity::Hotel, &hotel_id, by).await?;

    let rooms_moved = db::query!(
        tx,
        "SELECT count(*)
         FROM own_portal.hotel_rooms h
         JOIN own_portal.hotel_room_members m ON m.room_id = h.room_id
         WHERE h.hotel_id = {new_hotel_id}"
    );
    let rooms_moved = rooms_moved.scalar::<i64>().await?.unwrap_or(0);
    let split = Split {
        hotel_id,
        new_hotel_id,
        rooms_moved,
    };
    write_down(tx, property_id, &split, reason, by).await?;
    Ok(Ok(split))
}

/// Locks the hotel a member belongs to. While it waits for the lock, somebody else can move the member, which would leave
/// this one with a hotel that is no longer the member's: so it looks again, until both are true at once.
async fn lock_hotel_of(tx: &mut Transaction<'_>, property_id: &str) -> Result<Option<String>> {
    let mut locked = None;
    loop {
        let holds_it = db::query!(
            tx,
            "SELECT hotel_id FROM own_portal.hotel_members WHERE property_id = {property_id}"
        );
        let holds_it = holds_it.scalar::<String>().await?;
        if holds_it.is_none() || holds_it == locked {
            return Ok(holds_it);
        }
        db::query!(
            tx,
            "SELECT 1 FROM own_portal.hotels WHERE hotel_id = {holds_it} FOR UPDATE"
        )
        .select()
        .await?;
        locked = holds_it;
    }
}

/// A hotel of ours that shows what the supplier says about its own.
async fn add_hotel(tx: &mut Transaction<'_>, property_id: &str, by: &str) -> Result<String> {
    let hotel_id = db::query!(
        tx,
        "INSERT INTO own_portal.hotels
             (hotel_id, primary_property_id, name, city, country_code, latitude, longitude, star_rating, updated_by)
         SELECT 'H' || lpad(nextval('own_portal.hotel_id_seq')::text, 10, '0'), property_id, name, city, country_code,
                latitude, longitude, own_portal.effective_star(star_rating, rating_value::text), {by}
         FROM own_portal.properties
         WHERE property_id = {property_id}
         RETURNING hotel_id"
    );
    let hotel_id = hotel_id.insert_returning_as().await?;
    hotel_id.ok_or_else(|| laravel::Error::msg("a new hotel has no id"))
}

/// Moves the supplier's rooms. A room of ours that holds no others moves as it is. One that others share stays, and the
/// supplier's part of it becomes a new room.
async fn move_rooms(tx: &mut Transaction<'_>, property_id: &str, from: &str, to: &str, by: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.hotel_rooms h
         SET hotel_id = {to}
         WHERE h.hotel_id = {from}
           AND (SELECT bool_and(r.property_id = {property_id})
                FROM own_portal.hotel_room_members m
                JOIN own_portal.rooms r ON r.room_id = m.source_room_id
                WHERE m.room_id = h.room_id)"
    )
    .update()
    .await?;

    let shared = db::query!(
        tx,
        "SELECT DISTINCT h.room_id
         FROM own_portal.hotel_rooms h
         JOIN own_portal.hotel_room_members m ON m.room_id = h.room_id
         JOIN own_portal.rooms r ON r.room_id = m.source_room_id
         WHERE h.hotel_id = {from} AND r.property_id = {property_id}
         ORDER BY h.room_id"
    );
    for room_id in shared.select_as::<String>().await? {
        let new_room_id = db::query!(
            tx,
            "INSERT INTO own_portal.hotel_rooms (room_id, hotel_id, primary_source_room_id, name)
             SELECT 'R' || lpad(nextval('own_portal.room_id_seq')::text, 10, '0'), {to}, r.room_id, r.name
             FROM own_portal.hotel_room_members m
             JOIN own_portal.rooms r ON r.room_id = m.source_room_id
             WHERE m.room_id = {room_id} AND r.property_id = {property_id}
             ORDER BY r.room_id
             LIMIT 1
             RETURNING room_id"
        );
        let new_room_id = new_room_id.insert_returning_as::<String>().await?;
        let new_room_id = new_room_id.ok_or_else(|| laravel::Error::msg("a new room has no id"))?;
        db::query!(
            tx,
            "UPDATE own_portal.hotel_room_members m
             SET room_id = {new_room_id}, method = {METHOD}, mapped_by = {by}
             FROM own_portal.rooms r
             WHERE m.room_id = {room_id} AND r.room_id = m.source_room_id AND r.property_id = {property_id}"
        )
        .update()
        .await?;
        present_a_member(tx, Entity::Room, &room_id, by).await?;
    }
    Ok(())
}

async fn write_down(tx: &mut Transaction<'_>, property_id: &str, split: &Split, reason: &str, by: &str) -> Result<()> {
    let Split {
        hotel_id,
        new_hotel_id,
        rooms_moved,
    } = split;
    // A pair is stored with its lower id first. Nobody can have proposed this one, because one of the two is new.
    let (id_a, id_b) = (hotel_id.min(new_hotel_id), hotel_id.max(new_hotel_id));
    let entity = Entity::Hotel.name();
    db::query!(
        tx,
        "INSERT INTO own_portal.mapping_proposals
             (entity_type, id_a, id_b, score, signals, status, decided_by, decided_at)
         VALUES ({entity}, {id_a}, {id_b}, 0, jsonb_build_array({METHOD}::text), {REJECTED}, {by}, now())"
    )
    .insert()
    .await?;
    let rooms_moved = i32::try_from(*rooms_moved).unwrap_or(i32::MAX);
    db::query!(
        tx,
        "INSERT INTO own_portal.canonical_splits (hotel_id, new_hotel_id, property_id, rooms_moved, reason, split_by)
         VALUES ({hotel_id}, {new_hotel_id}, {property_id}, {rooms_moved}, nullif({reason}, ''), {by})"
    )
    .insert()
    .await?;
    Ok(())
}
