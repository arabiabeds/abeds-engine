//! The pairs of hotels, rooms and destinations that may be the same, and what became of them.
//!
//! A matching run writes down what it finds. It merges the pairs it is sure of, an operator decides about the others.
//!
//! ```text
//! pending ──> auto_applied   a run merged the two
//!         ──> accepted       an operator merged the two
//!         ──> rejected       an operator says that they are different, and no run asks again
//!         ──> superseded     one of the two is gone, or they cannot become one any more
//! ```

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Builder, Transaction, col};
use serde::Serialize;

use abeds_foundation::json;

use crate::canonical_merges::Entity;

pub const PENDING: &str = "pending";
pub const AUTO_APPLIED: &str = "auto_applied";
pub const ACCEPTED: &str = "accepted";
pub const REJECTED: &str = "rejected";
pub const SUPERSEDED: &str = "superseded";

const TABLE: &str = "own_portal.mapping_proposals as p";
/// The columns of a [`Proposal`].
pub(crate) const PROPOSAL: &str = "p.id, p.entity_type, p.id_a, p.id_b, p.score::float8 AS score,
    coalesce(p.signals, '[]') AS signals, p.status, p.created_at, p.decided_by, p.decided_at";

#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Proposal {
    pub id: i64,
    /// The name of an [`Entity`]. Nothing in the database keeps other texts out.
    pub entity_type: String,
    /// Of two hotels or rooms the lower id, so that a pair is there once. Of two destinations the zone of a supplier, and
    /// `id_b` is the place that it may be.
    pub id_a: String,
    pub id_b: String,
    pub score: f64,
    /// Why the run believes that the two are the same, or what speaks against it.
    #[db(json)]
    pub signals: Vec<String>,
    pub status: String,
    pub created_at: Timestamp,
    pub decided_by: Option<String>,
    pub decided_at: Option<Timestamp>,
}

/// A pair that a matching run found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found<'a> {
    pub id_a: &'a str,
    pub id_b: &'a str,
    pub score: f64,
    pub signals: Vec<&'a str>,
}

/// Locks a proposal until the transaction ends, so that two people cannot decide about it at once.
pub async fn lock(_: &mut Transaction<'_>, id: i64) -> Result<Option<Proposal>> {
    db::table(TABLE)
        .filter(col("p.id").eq(id))
        .select([db::raw!(AssertSqlSafe(PROPOSAL))])
        .lock_for_update()
        .first()
        .await
}

/// Locks the proposal of a pair until the transaction ends. `None` when nobody waits for a decision about it.
pub async fn lock_pending(_: &mut Transaction<'_>, entity: Entity, id_a: &str, id_b: &str) -> Result<Option<Proposal>> {
    with_status(entity, PENDING)
        .filter(col("p.id_a").eq(id_a) & col("p.id_b").eq(id_b))
        .select([db::raw!(AssertSqlSafe(PROPOSAL))])
        .lock_for_update()
        .first()
        .await
}

pub async fn decide(tx: &mut Transaction<'_>, id: i64, status: &str, by: &str) -> Result<()> {
    db::query!(
        tx,
        "UPDATE own_portal.mapping_proposals
         SET status = {status}, decided_by = {by}, decided_at = now()
         WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

pub(crate) fn with_status(entity: Entity, status: &str) -> Builder {
    db::table(TABLE)
        .filter(col("p.entity_type").eq(entity.name()))
        .filter(col("p.status").eq(status))
}

pub async fn count(entity: Entity, status: &str) -> Result<u64> {
    with_status(entity, status).count().await
}

/// One page of the proposals with a status, the best score first.
pub async fn page(entity: Entity, status: &str, offset: u64, limit: u64) -> Result<Vec<Proposal>> {
    with_status(entity, status)
        .select([db::raw!(AssertSqlSafe(PROPOSAL))])
        .order_by(col("p.score").desc())
        .order_by("p.id")
        .offset(offset)
        .limit(limit)
        .get()
        .await
}

/// The pairs that wait and score at least `score`, the best first.
pub async fn pending_from(entity: Entity, score: f64) -> Result<Vec<Proposal>> {
    with_status(entity, PENDING)
        .filter(db::raw!("p.score >= {score}::float8"))
        .select([db::raw!(AssertSqlSafe(PROPOSAL))])
        .order_by(col("p.score").desc())
        .order_by("p.id")
        .get()
        .await
}

/// The pairs that wait behind the one with the id `after`, by their ids.
pub async fn pending_after(entity: Entity, after: i64, limit: i64) -> Result<Vec<Proposal>> {
    with_status(entity, PENDING)
        .filter(db::raw!("p.id > {after}"))
        .select([db::raw!(AssertSqlSafe(PROPOSAL))])
        .order_by("p.id")
        .limit(limit.unsigned_abs())
        .get()
        .await
}

/// Takes the pairs out of the queue that nobody can decide about any more, on behalf of `by`, and tells how many there
/// were: one of the two is gone, or one supplier has a member in both by now.
pub async fn retire_stale(entity: Entity, by: &str) -> Result<u64> {
    let statement = format!(
        "UPDATE own_portal.mapping_proposals p
         SET status = $1, decided_by = $2, decided_at = now()
         WHERE p.entity_type = $3 AND p.status = $4 AND ({})",
        entity.is_stale()
    );
    let retired = db::default_connection()?.query(AssertSqlSafe(statement));
    retired
        .bind(SUPERSEDED)
        .bind(by)
        .bind(entity.name())
        .bind(PENDING)
        .update()
        .await
}

/// Puts pairs into the queue, or back into it with what the run says about them now. A pair that an operator rejected
/// stays rejected. No pair may be in the list twice.
pub async fn propose(entity: Entity, found: &[Found<'_>]) -> Result<()> {
    let entity = entity.name();
    let found = json::to_raw(&found)?.get().to_owned();
    db::query!(
        "INSERT INTO own_portal.mapping_proposals AS p (entity_type, id_a, id_b, score, signals, status)
         SELECT {entity}, id_a, id_b, score, signals, {PENDING}
         FROM jsonb_to_recordset({found}::text::jsonb) AS f (id_a text, id_b text, score float8, signals jsonb)
         ON CONFLICT (entity_type, id_a, id_b) DO UPDATE
            SET score = excluded.score, signals = excluded.signals,
                status = CASE WHEN p.status = {REJECTED} THEN p.status ELSE excluded.status END"
    )
    .statement()
    .await?;
    Ok(())
}

/// The pairs that an operator said are different.
pub async fn rejected_pairs(entity: Entity) -> Result<Vec<(String, String)>> {
    with_status(entity, REJECTED).select(["p.id_a", "p.id_b"]).get().await
}
