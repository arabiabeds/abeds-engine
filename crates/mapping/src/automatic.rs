//! What the jobs have in common that find the pairs and merge the certain ones by themselves.

use std::collections::BTreeMap;
use std::io::Write;

use abeds_db::canonical_merges::{self, Entity, GroupMerge, Merge};
use abeds_db::mapping_proposals::{self, AUTO_APPLIED};
use abeds_db::{Error, Result};
use laravel::db;
use serde::Serialize;

/// Who has merged something and decided about a pair when nobody of us has.
pub(crate) const RUN: &str = "auto:matching";

// Why a pair that is good enough stays two all the same.
/// One of the two is gone, both have a member of one supplier, or somebody has decided about the pair meanwhile.
pub(crate) const REFUSED: &str = "refused";
pub(crate) const FAILED: &str = "failed";

/// What becomes of the pairs that a job finds.
pub enum Purpose<'a> {
    /// They enter the queue, or are merged. `run_id` is the row of the job among the batch runs.
    Merge { run_id: Option<i64> },
    /// They are written here, and nothing changes.
    DryRun(&'a mut (dyn Write + Send)),
}

/// What became of some pairs. A page of ours shows the numbers under the names that they have here.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Merges {
    pub merged: u64,
    /// The others, by the reason why they stay two for now.
    #[serde(flatten)]
    pub waiting: BTreeMap<&'static str, u64>,
}

impl Merges {
    /// How many pairs stay two for this reason.
    pub(crate) fn waiting(&self, reason: &str) -> u64 {
        self.waiting.get(reason).copied().unwrap_or_default()
    }

    pub(crate) fn set_waiting(&mut self, reason: &'static str, count: u64) {
        if count == 0 {
            self.waiting.remove(reason);
        } else {
            self.waiting.insert(reason, count);
        }
    }

    pub(crate) fn add(&mut self, other: Self) {
        self.merged += other.merged;
        for (reason, count) in other.waiting {
            *self.waiting.entry(reason).or_default() += count;
        }
    }

    /// `reason` is why a pair stays two.
    pub(crate) fn count(&mut self, reason: Option<&'static str>) {
        match reason {
            None => self.merged += 1,
            Some(reason) => *self.waiting.entry(reason).or_default() += 1,
        }
    }
}

/// Makes one of the two of a waiting pair, or tells why they stay two.
///
/// The merges that went well stay when one fails, because a job takes hours. The pair waits for the next one.
pub(crate) async fn merge(entity: Entity, pair: (&str, &str)) -> Option<&'static str> {
    merge_as(entity, pair, pair).await.err()
}

/// Does so for a pair whose two have become part of others since it was found. `now` are the ones that they are part of.
pub(crate) async fn merge_as(
    entity: Entity,
    pair: (&str, &str),
    now: (&str, &str),
) -> std::result::Result<Merge, &'static str> {
    let merged = db::transaction(async |tx| {
        // A job knows the queue as it was some time ago. An operator may have rejected the pair since, or merged it.
        let Some(waiting) = mapping_proposals::lock_pending(tx, entity, pair.0, pair.1).await? else {
            return Ok(None);
        };
        let Ok(merge) = canonical_merges::merge(tx, entity, now.0, now.1, RUN).await? else {
            return Ok(None);
        };
        mapping_proposals::decide(tx, waiting.id, AUTO_APPLIED, RUN).await?;
        Ok(Some(merge))
    });
    settled(merged.await, &[pair.0, pair.1])
}

/// Makes one room of a group, or tells why its rooms stay apart.
pub(crate) async fn merge_rooms(ids: &[String]) -> std::result::Result<GroupMerge, &'static str> {
    let merged = db::transaction(async |tx| Ok(canonical_merges::merge_rooms(tx, ids, RUN).await?.ok()));
    settled(merged.await, ids)
}

fn settled<T>(merged: Result<Option<T>>, ids: &[impl AsRef<str>]) -> std::result::Result<T, &'static str> {
    match merged {
        Ok(merged) => merged.ok_or(REFUSED),
        Err(error) => Err(failed(&error, ids)),
    }
}

/// Writes down why what is one could not be merged. It is the reason that the run counts.
pub(crate) fn failed(error: &Error, ids: &[impl AsRef<str>]) -> &'static str {
    let ids: Vec<&str> = ids.iter().map(AsRef::as_ref).collect();
    tracing::error!(%error, ?ids, "what is one could not be merged");
    FAILED
}
