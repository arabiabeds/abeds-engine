//! How far the mapping has come: how many of our hotels and rooms several suppliers sell, and how much of what each
//! supplier has is among them.
//!
//! Counting goes through every member there is and takes up to a minute. So the server counts now and then, and a page
//! shows what was counted last.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe};
use serde::Serialize;
use serde_json::value::RawValue;

use abeds_foundation::json;

use crate::canonical_merges::Entity;

/// From this score on, a hotel with a pending pair counts as waiting for an operator, and not as one without a match.
const LIKELY: f64 = 0.8;

const HOTEL_MEMBERS: &str = "SELECT m.hotel_id AS id, p.supplier_id
    FROM own_portal.hotel_members m
    JOIN own_portal.properties p ON p.property_id = m.property_id";
/// A room belongs to the supplier of its hotel. Its own column says something else for a few.
const ROOM_MEMBERS: &str = "SELECT m.room_id AS id, p.supplier_id
    FROM own_portal.hotel_room_members m
    JOIN own_portal.rooms r ON r.room_id = m.source_room_id
    JOIN own_portal.properties p ON p.property_id = r.property_id";

#[derive(Debug, Serialize, db::FromRow)]
pub struct MappingStats {
    pub id: i64,
    pub entity: String,
    #[serde(serialize_with = "json::whole_seconds")]
    pub computed_at: Timestamp,
    /// The score from which a pending pair counted.
    pub threshold: f64,
    /// Those that more than one supplier sells.
    pub mapped: i64,
    /// Those of one supplier with a pending pair.
    pub pending_high: i64,
    /// Those of one supplier without one.
    pub unmatched: i64,
    /// A list with the code and the name of each supplier, how many it has, and how many and which share of them others
    /// sell too.
    #[db(json)]
    pub suppliers: Box<RawValue>,
}

/// What was counted last. `None` before the first time.
pub async fn latest(entity: Entity) -> Result<Option<MappingStats>> {
    let entity = entity.name();
    db::query!(
        "SELECT id, entity_type AS entity, computed_at, threshold::float8 AS threshold, mapped, pending_high, unmatched,
                suppliers
         FROM own_portal.mapping_stats
         WHERE entity_type = {entity}
         ORDER BY computed_at DESC, id DESC
         LIMIT 1"
    )
    .select_one_as()
    .await
}

/// Whether nobody has counted in the last six hours. The Go service counts into the same table.
pub async fn are_due(entity: Entity) -> Result<bool> {
    let entity = entity.name();
    let counted = db::query!(
        "SELECT EXISTS (SELECT 1 FROM own_portal.mapping_stats
                        WHERE entity_type = {entity} AND computed_at > now() - interval '6 hours')"
    );
    Ok(!counted.scalar().await?.unwrap_or(false))
}

/// Counts the hotels or the rooms.
pub async fn compute(entity: Entity) -> Result<()> {
    let members = match entity {
        Entity::Room => ROOM_MEMBERS,
        Entity::Hotel | Entity::Destination => HOTEL_MEMBERS,
    };
    // `held` has a row for each of our hotels or rooms and each supplier of it, so both counts read the members once.
    let statement = format!(
        "WITH held AS MATERIALIZED (
             SELECT id, supplier_id, count(*) AS members FROM ({members}) m GROUP BY id, supplier_id
         ), ours AS (
             SELECT id, count(supplier_id) AS suppliers FROM held GROUP BY id
         ), likely AS (
             SELECT unnest(ARRAY[id_a, id_b]) AS id
             FROM own_portal.mapping_proposals
             WHERE entity_type = $1 AND status = 'pending' AND score >= $2::float8
         ), counted AS (
             SELECT count(*) FILTER (WHERE suppliers > 1) AS mapped,
                    count(*) FILTER (WHERE suppliers = 1 AND id IN (SELECT id FROM likely)) AS pending_high,
                    count(*) FILTER (WHERE suppliers = 1 AND id NOT IN (SELECT id FROM likely)) AS unmatched
             FROM ours
         ), by_supplier AS (
             SELECT coalesce(s.code, '') AS code, s.name, sum(h.members)::int8 AS total,
                    coalesce(sum(h.members) FILTER (WHERE o.suppliers > 1), 0)::int8 AS mapped
             FROM held h
             JOIN ours o ON o.id = h.id
             JOIN own_portal.suppliers s ON s.id = h.supplier_id
             GROUP BY s.code, s.name
         )
         INSERT INTO own_portal.mapping_stats (entity_type, threshold, mapped, pending_high, unmatched, suppliers)
         SELECT $1, $2::float8, c.mapped, c.pending_high, c.unmatched,
                (SELECT coalesce(jsonb_agg(to_jsonb(b) || jsonb_build_object('share', b.mapped::float8 / b.total)
                                           ORDER BY nullif(b.code, ''), b.name), '[]')
                 FROM by_supplier b)
         FROM counted c"
    );
    db::transaction(async |tx| {
        // The server ends a statement after fifteen seconds, and with its usual memory this one sorts on the disk.
        tx.query("SET LOCAL statement_timeout = 0").statement().await?;
        tx.query("SET LOCAL work_mem = '256MB'").statement().await?;
        let counting = tx.query(AssertSqlSafe(statement));
        counting.bind(entity.name()).bind(LIKELY).insert().await?;
        Ok(())
    })
    .await
}
