//! Two of our hotels, rooms or destinations become one.
//!
//! Suppliers describe the same hotel each in their own way, so it starts as several rows of ours, one for each supplier,
//! until an operator or a matching run says that they are the same. Then the members of one row move to the other one and
//! the emptied row goes. Everything that merges comes here: a decided proposal, an uploaded list and a matching run.
//!
//! A merge cannot be run backwards: the journal names the row that was absorbed, not the members it had. A member that
//! was put into the wrong hotel is taken out by itself, see [`canonical_splits`](crate::canonical_splits).

use std::cmp::Reverse;

use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Transaction, Values, col, values};
use serde::Serialize;

use crate::text_array::TextArray;

/// How a member came to where it is.
const METHOD: &str = "merge";

/// Whether one supplier has a member in both hotels of the pair `p`. A supplier is compared by its id, because its code
/// may be missing.
pub(crate) const HOTELS_SHARE_A_SUPPLIER: &str = "EXISTS (
    SELECT 1
    FROM own_portal.hotel_members ma
    JOIN own_portal.properties pa ON pa.property_id = ma.property_id
    JOIN own_portal.hotel_members mb ON mb.hotel_id = p.id_b
    JOIN own_portal.properties pb ON pb.property_id = mb.property_id
    WHERE ma.hotel_id = p.id_a AND pa.supplier_id = pb.supplier_id)";
const DESTINATIONS_SHARE_A_SUPPLIER: &str = "EXISTS (
    SELECT 1
    FROM own_portal.destination_members ma
    JOIN own_portal.regions ga ON ga.region_id = ma.region_id
    JOIN own_portal.destination_members mb ON mb.destination_id = p.id_b
    JOIN own_portal.regions gb ON gb.region_id = mb.region_id
    WHERE ma.destination_id = p.id_a AND ga.supplier_id = gb.supplier_id)";
const ROOMS_SHARE_A_SUPPLIER: &str = "EXISTS (
    SELECT 1
    FROM own_portal.hotel_room_members ma
    JOIN own_portal.rooms ra ON ra.room_id = ma.source_room_id
    JOIN own_portal.properties pa ON pa.property_id = ra.property_id
    JOIN own_portal.hotel_room_members mb ON mb.room_id = p.id_b
    JOIN own_portal.rooms rb ON rb.room_id = mb.source_room_id
    JOIN own_portal.properties pb ON pb.property_id = rb.property_id
    WHERE ma.room_id = p.id_a AND pa.supplier_id = pb.supplier_id)";
const ROOMS_ARE_IN_TWO_HOTELS: &str =
    "(SELECT count(DISTINCT hotel_id) > 1 FROM own_portal.hotel_rooms WHERE room_id IN (p.id_a, p.id_b))";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Entity {
    Hotel,
    Room,
    Destination,
}

/// The tables of an entity. A member names the row it belongs to in a column that is called like the id of that row.
struct Layer {
    table: &'static str,
    id: &'static str,
    members: &'static str,
}

impl Entity {
    /// The entity a stored text means. Nothing in the database keeps other texts out.
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Hotel, Self::Room, Self::Destination]
            .into_iter()
            .find(|entity| entity.name() == text)
    }

    /// The text the queue of proposals, the evidence, the journal and an uploaded list know it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Hotel => "hotel",
            Self::Room => "room",
            Self::Destination => "destination",
        }
    }

    fn layer(self) -> Layer {
        let (table, id, members) = match self {
            Self::Hotel => ("own_portal.hotels", "hotel_id", "own_portal.hotel_members"),
            Self::Room => ("own_portal.hotel_rooms", "room_id", "own_portal.hotel_room_members"),
            Self::Destination => (
                "own_portal.destinations",
                "destination_id",
                "own_portal.destination_members",
            ),
        };
        Layer { table, id, members }
    }

    /// Whether the pair `p` is nothing to decide about: one of the two is gone, or one supplier has a member in both.
    ///
    /// Two rooms of one supplier can become one, but only the jobs do that, inside one hotel of the supplier. A pair in
    /// the queue is always of two suppliers.
    pub(crate) fn is_stale(self) -> String {
        let Layer { table, id, .. } = self.layer();
        let share_a_supplier = match self {
            Self::Hotel => HOTELS_SHARE_A_SUPPLIER,
            Self::Room => ROOMS_SHARE_A_SUPPLIER,
            Self::Destination => DESTINATIONS_SHARE_A_SUPPLIER,
        };
        format!(
            "NOT EXISTS (SELECT 1 FROM {table} WHERE {id} = p.id_a)
             OR NOT EXISTS (SELECT 1 FROM {table} WHERE {id} = p.id_b)
             OR {share_a_supplier}"
        )
    }
}

/// What a merge did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merge {
    pub survivor_id: String,
    pub absorbed_id: String,
    pub members_moved: u64,
}

/// What became of a group of rooms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupMerge {
    pub survivor_id: String,
    pub absorbed: Vec<String>,
}

/// Why rows stay what they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    BothAreGone,
    /// It was merged with a third one since somebody named the two.
    OneIsGone,
    /// A supplier lists a hotel and a place once. Two of its members in one row are two hotels, or two places.
    SharedSupplier,
    /// A search counts the rooms of one row as one room, so a row must not reach into two hotels.
    TwoHotels,
}

/// What decides which of two rows stays, the strongest reason first.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Claim<'a> {
    /// A destination has an outline or a centre. A search goes there, and the row that is absorbed takes its own away.
    is_on_the_map: bool,
    /// The fewer members move, the better.
    members: u64,
    /// The lower id of two equal ones. Without a last word, two people who decide the same pair at once could each empty
    /// the other one's row.
    id: Reverse<&'a str>,
}

/// Merges two different rows, in either order, on behalf of `by`.
///
/// Both rows are locked first, always in the order of their ids, so that two merges with a row in common wait for each
/// other instead of blocking each other.
pub async fn merge(
    tx: &mut Transaction<'_>,
    entity: Entity,
    a: &str,
    b: &str,
    by: &str,
) -> Result<Result<Merge, Refusal>> {
    let Layer { table, id, members } = entity.layer();
    let there = db::table(table).filter(col(id).is_in([a, b])).order_by(id);
    match there.lock_for_update().pluck::<String>(id).await?.len() {
        0 => return Ok(Err(Refusal::BothAreGone)),
        1 => return Ok(Err(Refusal::OneIsGone)),
        _ => {}
    }
    if let Some(refusal) = refusal(tx, entity, a, b).await? {
        return Ok(Err(refusal));
    }

    let (of_a, of_b) = (claim(entity, a).await?, claim(entity, b).await?);
    let (survivor, absorbed) = if of_a > of_b { (a, b) } else { (b, a) };

    let moved = Values::new()
        .set(id, survivor)
        .set("method", METHOD)
        .set("mapped_by", by);
    let members_moved = db::table(members).filter(col(id).eq(absorbed)).update(moved).await?;
    if entity == Entity::Hotel {
        // They stay rooms of their own. Which of them are the same is decided room by room.
        db::table("own_portal.hotel_rooms")
            .filter(col("hotel_id").eq(absorbed))
            .update(values! { hotel_id: survivor })
            .await?;
    }
    present_a_member(tx, entity, survivor, by).await?;
    // Only now: a row that is deleted takes along whatever still belongs to it.
    db::table(table).filter(col(id).eq(absorbed)).delete().await?;

    let entity = entity.name();
    let journalled = i32::try_from(members_moved).unwrap_or(i32::MAX);
    db::query!(
        tx,
        "INSERT INTO own_portal.canonical_merges (entity_type, survivor_id, absorbed_id, members_moved, merged_by)
         VALUES ({entity}, {survivor}, {absorbed}, {journalled}, {by})"
    )
    .insert()
    .await?;
    Ok(Ok(Merge {
        survivor_id: survivor.to_owned(),
        absorbed_id: absorbed.to_owned(),
        members_moved,
    }))
}

/// Makes one room of a whole group, on behalf of `by`. A supplier can list one room under a thousand codes, and two at a
/// time that would be a thousand transactions. Rooms that are gone by now are left out.
pub async fn merge_rooms(tx: &mut Transaction<'_>, ids: &[String], by: &str) -> Result<Result<GroupMerge, Refusal>> {
    let ids = TextArray(ids);
    let present: Vec<(String, String, i64)> = db::query!(
        tx,
        "SELECT r.room_id, r.hotel_id,
                (SELECT count(*) FROM own_portal.hotel_room_members m WHERE m.room_id = r.room_id)
         FROM own_portal.hotel_rooms r
         WHERE r.room_id = ANY({ids}::text[])
         ORDER BY r.room_id
         FOR UPDATE"
    )
    .select_as()
    .await?;
    let claim = |(id, _, members): &(String, String, i64)| (*members, Reverse(id.clone()));
    let Some((survivor, hotel, _)) = present.iter().max_by_key(|room| claim(room)) else {
        return Ok(Err(Refusal::BothAreGone));
    };
    if present.iter().any(|(_, other, _)| other != hotel) {
        return Ok(Err(Refusal::TwoHotels));
    }
    let others = present.iter().map(|(id, ..)| id).filter(|id| *id != survivor);
    let absorbed: Vec<String> = others.cloned().collect();
    if !absorbed.is_empty() {
        absorb_rooms(tx, survivor, &absorbed, by).await?;
    }
    Ok(Ok(GroupMerge {
        survivor_id: survivor.clone(),
        absorbed,
    }))
}

async fn absorb_rooms(tx: &mut Transaction<'_>, survivor: &str, absorbed: &[String], by: &str) -> Result<()> {
    let absorbed = TextArray(absorbed);
    // Before the members move, because it counts them.
    db::query!(
        tx,
        "INSERT INTO own_portal.canonical_merges (entity_type, survivor_id, absorbed_id, members_moved, merged_by)
         SELECT 'room', {survivor}, r.room_id,
                (SELECT count(*) FROM own_portal.hotel_room_members m WHERE m.room_id = r.room_id), {by}
         FROM own_portal.hotel_rooms r
         WHERE r.room_id = ANY({absorbed}::text[])
         ORDER BY r.room_id"
    )
    .insert()
    .await?;
    db::query!(
        tx,
        "UPDATE own_portal.hotel_room_members
         SET room_id = {survivor}, method = {METHOD}, mapped_by = {by}
         WHERE room_id = ANY({absorbed}::text[])"
    )
    .update()
    .await?;
    present_a_member(tx, Entity::Room, survivor, by).await?;
    db::query!(
        tx,
        "DELETE FROM own_portal.hotel_rooms WHERE room_id = ANY({absorbed}::text[])"
    )
    .delete()
    .await?;
    Ok(())
}

async fn claim(entity: Entity, id: &str) -> Result<Claim<'_>> {
    let layer = entity.layer();
    let members = db::table(layer.members).filter(col(layer.id).eq(id)).count().await?;
    let is_on_the_map = match entity {
        Entity::Hotel | Entity::Room => false,
        Entity::Destination => db::query!(
            "SELECT coalesce(geometry_override, geometry) IS NOT NULL OR coalesce(centre_override, centre) IS NOT NULL
             FROM own_portal.destinations
             WHERE destination_id = {id}"
        )
        .scalar::<bool>()
        .await?
        .unwrap_or(false),
    };
    Ok(Claim {
        is_on_the_map,
        members,
        id: Reverse(id),
    })
}

async fn refusal(tx: &mut Transaction<'_>, entity: Entity, a: &str, b: &str) -> Result<Option<Refusal>> {
    let (stays_apart, refusal) = match entity {
        Entity::Hotel => (HOTELS_SHARE_A_SUPPLIER, Refusal::SharedSupplier),
        Entity::Room => (ROOMS_ARE_IN_TWO_HOTELS, Refusal::TwoHotels),
        Entity::Destination => (DESTINATIONS_SHARE_A_SUPPLIER, Refusal::SharedSupplier),
    };
    let statement = format!("SELECT {stays_apart} FROM (VALUES ($1::text, $2::text)) AS p (id_a, id_b)");
    let stays_apart = tx.query(AssertSqlSafe(statement)).bind(a).bind(b);
    Ok(stays_apart.scalar().await?.unwrap_or(false).then_some(refusal))
}

/// Lets a row show one of its members again when the one it showed belongs to it no more: the one with the lowest id. A
/// row whose member is still there keeps what it says, because an operator may have corrected it.
pub(crate) async fn present_a_member(tx: &mut Transaction<'_>, entity: Entity, id: &str, by: &str) -> Result<()> {
    let presented = match entity {
        // The stars come from a function, because hardly any supplier fills their own column.
        Entity::Hotel => db::query!(
            tx,
            "UPDATE own_portal.hotels h
             SET primary_property_id = p.property_id, name = p.name, city = p.city, country_code = p.country_code,
                 latitude = p.latitude, longitude = p.longitude,
                 star_rating = own_portal.effective_star(p.star_rating, p.rating_value::text),
                 updated_by = {by}, updated_at = now()
             FROM own_portal.properties p
             WHERE h.hotel_id = {id}
               AND p.property_id = (SELECT min(property_id) FROM own_portal.hotel_members WHERE hotel_id = {id})
               AND NOT EXISTS (SELECT 1 FROM own_portal.hotel_members m
                               WHERE m.property_id = h.primary_property_id AND m.hotel_id = {id})"
        ),
        Entity::Room => db::query!(
            tx,
            "UPDATE own_portal.hotel_rooms h
             SET primary_source_room_id = r.room_id, name = r.name
             FROM own_portal.rooms r
             WHERE h.room_id = {id}
               AND r.room_id = (SELECT min(source_room_id) FROM own_portal.hotel_room_members WHERE room_id = {id})
               AND NOT EXISTS (SELECT 1 FROM own_portal.hotel_room_members m
                               WHERE m.source_room_id = h.primary_source_room_id AND m.room_id = {id})"
        ),
        // Its outline and its centre are its own and stay.
        Entity::Destination => db::query!(
            tx,
            "UPDATE own_portal.destinations d
             SET primary_region_id = g.region_id, name = g.name, name_full = g.name_full, country_code = g.country_code
             FROM own_portal.regions g
             WHERE d.destination_id = {id}
               AND g.region_id = (SELECT min(region_id) FROM own_portal.destination_members WHERE destination_id = {id})
               AND NOT EXISTS (SELECT 1 FROM own_portal.destination_members m
                               WHERE m.region_id = d.primary_region_id AND m.destination_id = {id})"
        ),
    };
    presented.update().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(is_on_the_map: bool, members: u64, id: &str) -> Claim<'_> {
        Claim {
            is_on_the_map,
            members,
            id: Reverse(id),
        }
    }

    #[test]
    fn the_row_on_the_map_stays_then_the_larger_one_then_the_lower_id() {
        assert!(claim(true, 1, "D2") > claim(false, 9, "D1"));
        assert!(claim(false, 2, "D2") > claim(false, 1, "D1"));
        assert!(claim(false, 1, "D1") > claim(false, 1, "D2"));
    }

    #[test]
    fn an_entity_is_read_by_the_name_it_is_stored_under() {
        for entity in [Entity::Hotel, Entity::Room, Entity::Destination] {
            assert_eq!(Entity::parse(entity.name()), Some(entity));
            assert_eq!(serde_json::to_value(entity).unwrap(), entity.name());
        }
        assert_eq!(Entity::parse("region"), None);
    }
}
