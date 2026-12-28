//! The lists of pairs that somebody uploads, instead of deciding pair by pair.
//!
//! ```text
//! uploaded ──> committed ──> rolled_back
//!        └───────────────────────^
//! ```
//!
//! A list is stored with what was found about each of its lines. Nothing is merged until somebody has read that.

use laravel::Result;
use laravel::db::{self, Transaction};
use serde::{Deserialize, Serialize};

use abeds_foundation::json;

use crate::canonical_merges::Entity;

pub const UPLOADED: &str = "uploaded";
pub const COMMITTED: &str = "committed";
pub const ROLLED_BACK: &str = "rolled_back";

#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Import {
    pub id: i64,
    pub status: String,
    pub total_rows: i32,
    /// Whoever uploaded it wants groups to be merged with groups, too.
    pub force: bool,
}

/// A line of a list. The two sides are named by their suppliers' own codes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, db::FromRow)]
pub struct Line {
    pub line_no: i32,
    pub entity_type: String,
    pub supplier_a: String,
    pub code_a: String,
    pub supplier_b: String,
    pub code_b: String,
    /// The hotels of two rooms. A supplier gives many rooms the same code.
    pub hotel_code_a: String,
    pub hotel_code_b: String,
    pub action: String,
    pub note: String,
    /// What was found about it when it was uploaded, and in words.
    pub verdict: String,
    pub detail: String,
}

pub async fn create(filename: &str, by: &str, force: bool, lines: &[Line]) -> Result<i64> {
    let total = i32::try_from(lines.len())?;
    let lines = json::to_raw(&lines)?.get().to_owned();
    let id = db::query!(
        "WITH import AS (
             INSERT INTO own_portal.mapping_imports (filename, uploaded_by, status, total_rows, force_merge)
             VALUES ({filename}, {by}, {UPLOADED}, {total}, {force})
             RETURNING id
         ), line AS (
             INSERT INTO own_portal.mapping_import_rows
                 (import_id, line_no, entity_type, supplier_a, code_a, supplier_b, code_b, hotel_code_a, hotel_code_b,
                  action, note, verdict, detail)
             SELECT import.id, l.line_no, l.entity_type, l.supplier_a, l.code_a, l.supplier_b, l.code_b,
                    nullif(l.hotel_code_a, ''), nullif(l.hotel_code_b, ''), l.action, nullif(l.note, ''), l.verdict,
                    nullif(l.detail, '')
             FROM import, jsonb_populate_recordset(NULL::own_portal.mapping_import_rows, {lines}::text::jsonb) l
         )
         SELECT id FROM import"
    );
    let id = id.insert_returning_id().await?;
    id.ok_or_else(|| laravel::Error::msg("a new import has no id"))
}

/// Locks a list until the transaction ends, so that it is committed once.
pub async fn lock(tx: &mut Transaction<'_>, id: i64) -> Result<Option<Import>> {
    db::query!(
        tx,
        "SELECT id, status, total_rows, force_merge AS force FROM own_portal.mapping_imports WHERE id = {id} FOR UPDATE"
    )
    .select_one_as()
    .await
}

pub async fn lines(import_id: i64) -> Result<Vec<Line>> {
    db::query!(
        "SELECT line_no, coalesce(entity_type, '') AS entity_type, coalesce(supplier_a, '') AS supplier_a,
                coalesce(code_a, '') AS code_a, coalesce(supplier_b, '') AS supplier_b, coalesce(code_b, '') AS code_b,
                coalesce(hotel_code_a, '') AS hotel_code_a, coalesce(hotel_code_b, '') AS hotel_code_b, action,
                coalesce(note, '') AS note, coalesce(verdict, '') AS verdict, coalesce(detail, '') AS detail
         FROM own_portal.mapping_import_rows
         WHERE import_id = {import_id}
         ORDER BY line_no, id"
    )
    .select_as()
    .await
}

pub async fn commit(tx: &mut Transaction<'_>, id: i64, merges: i32) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.mapping_imports SET status = {COMMITTED}, committed_rows = {merges}, committed_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Only marks the list. What it merged stays merged.
pub async fn roll_back(tx: &mut Transaction<'_>, id: i64) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.mapping_imports SET status = {ROLLED_BACK}, rolled_back_at = now() WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Something of a supplier's, by the supplier's own codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Side<'a> {
    pub entity: Entity,
    pub supplier: &'a str,
    pub code: &'a str,
    /// Only for a room: the hotel it belongs to.
    pub hotel_code: &'a str,
}

/// The hotel, room or destination of ours that something of a supplier's belongs to.
#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Holder {
    pub id: String,
    /// How many members it has, this one included.
    pub members: i64,
}

/// What each of the sides belongs to, in their order. `None` when the supplier has no such thing, or when it belongs to
/// nothing of ours.
pub async fn holders(sides: &[Side<'_>]) -> Result<Vec<Option<Holder>>> {
    let asked = json::to_raw(&sides)?.get().to_owned();
    // Two organizations can have a supplier with the same code. The older one is meant.
    let found = db::query!(
        "SELECT DISTINCT ON (side.at) side.at, held.id, held.members
         FROM ROWS FROM (jsonb_to_recordset({asked}::text::jsonb)
                         AS (entity text, supplier text, code text, hotel_code text))
              WITH ORDINALITY AS side (entity, supplier, code, hotel_code, at)
         JOIN own_portal.suppliers s ON s.code = side.supplier
         CROSS JOIN LATERAL (
             SELECT m.hotel_id AS id,
                    (SELECT count(*) FROM own_portal.hotel_members o WHERE o.hotel_id = m.hotel_id) AS members
             FROM own_portal.properties p
             JOIN own_portal.hotel_members m ON m.property_id = p.property_id
             WHERE side.entity = 'hotel' AND p.supplier_id = s.id AND p.supplier_code = side.code
             UNION ALL
             SELECT m.room_id,
                    (SELECT count(*) FROM own_portal.hotel_room_members o WHERE o.room_id = m.room_id)
             FROM own_portal.properties p
             JOIN own_portal.rooms r ON r.property_id = p.property_id AND r.supplier_code = side.code
             JOIN own_portal.hotel_room_members m ON m.source_room_id = r.room_id
             WHERE side.entity = 'room' AND p.supplier_id = s.id AND p.supplier_code = side.hotel_code
             UNION ALL
             SELECT m.destination_id,
                    (SELECT count(*) FROM own_portal.destination_members o WHERE o.destination_id = m.destination_id)
             FROM own_portal.regions g
             JOIN own_portal.destination_members m ON m.region_id = g.region_id
             WHERE side.entity = 'destination' AND g.supplier_id = s.id AND g.supplier_code = side.code
         ) held
         ORDER BY side.at, s.id"
    );
    let mut holders = vec![None; sides.len()];
    for (at, id, members) in found.select_as::<(i64, String, i64)>().await? {
        holders[at as usize - 1] = Some(Holder { id, members });
    }
    Ok(holders)
}
