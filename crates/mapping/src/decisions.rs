//! What an operator says about the pairs of the queue.
//!
//! Whoever accepts a pair makes one of the two. The merge and the decision are written together, so there is no accepted
//! pair that is still two. It is final: a merged pair can be neither rejected nor accepted again.
//!
//! A pair can name something that became part of a third one since the run found it. Merging with that third one is
//! nothing the operator has seen, so such a pair leaves the queue without a decision, and the next run proposes what still
//! fits.

use abeds_db::Result;
use abeds_db::canonical_merges::{self, Entity, Merge, Refusal};
use abeds_db::hotel_proposals;
use abeds_db::mapping_proposals::{self, ACCEPTED, AUTO_APPLIED, PENDING, Proposal, REJECTED, SUPERSEDED};
use abeds_foundation::error::{ApiError, Code};
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::rooms::is_ambiguous;
use crate::{Selection, no_such, refused};

/// What became of a pair.
#[derive(Debug, Default, Serialize)]
pub struct Decision {
    pub id: i64,
    pub status: String,
    pub decided_by: String,
    /// The two became one just now. The rest is empty otherwise.
    pub merged: bool,
    pub survivor_id: String,
    pub absorbed_id: String,
    pub members_moved: u64,
}

/// Merges a pair on behalf of `by`. One that is merged already stays as it is, and whoever decided it.
pub async fn accept(id: i64, by: &str) -> Result<Decision> {
    let accepted = db::transaction(async |tx| {
        let proposal = lock(tx, id).await?;
        if is_merged(&proposal) {
            return Ok(Ok(Decision::already(proposal)));
        }
        let Some(entity) = Entity::parse(&proposal.entity_type) else {
            let message = "only hotel, room and destination proposals can be applied";
            return Err(refused(ApiError::invalid(message)));
        };
        if entity == Entity::Room && is_ambiguous(&proposal.signals) {
            let message = "ambiguous room review records cannot be accepted";
            return Err(refused(ApiError::new(Code::RuleViolation, message)));
        }
        let merge = merge(tx, entity, &proposal, by).await?;
        // A refusal is no error in here: what is written about the pair has to stay.
        Ok(merge.map_err(|refusal| why_not(entity, refusal)).map(|merge| Decision {
            id,
            status: ACCEPTED.to_owned(),
            decided_by: by.to_owned(),
            merged: true,
            survivor_id: merge.survivor_id,
            absorbed_id: merge.absorbed_id,
            members_moved: merge.members_moved,
        }))
    });
    accepted
        .await?
        .map_err(|(code, message)| refused(ApiError::new(code, message)))
}

/// Says on behalf of `by` that the two are different, so that no run asks again.
pub async fn reject(id: i64, by: &str) -> Result<Decision> {
    db::transaction(async |tx| {
        let proposal = lock(tx, id).await?;
        if is_merged(&proposal) {
            let message = "the two are merged already; a merge cannot be undone by rejecting the pair";
            return Err(refused(ApiError::conflict(message)));
        }
        if proposal.status == REJECTED {
            return Ok(Decision::already(proposal));
        }
        mapping_proposals::decide(tx, id, REJECTED, by).await?;
        Ok(Decision {
            id,
            status: REJECTED.to_owned(),
            decided_by: by.to_owned(),
            ..Decision::default()
        })
    })
    .await
}

/// What came of a page of pairs. A page of ours asks again until nothing is accepted any more, and adds the numbers up.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BulkAcceptance {
    pub accepted: u64,
    /// Pairs that cannot be merged as they are. One whose hotel is gone leaves the queue. The others are counted when
    /// nothing else is left, or they would be counted with every page.
    pub skipped: u64,
    pub failed: u64,
    /// How many of the selected pairs are left; -1 when they could not be counted.
    pub remaining: i64,
    pub min_score: f64,
}

/// Merges the best `limit` pairs of hotels that are selected, each for itself: one that fails takes no other along.
pub async fn accept_all(selection: Selection<'_>, limit: u64, by: &str) -> Result<BulkAcceptance> {
    let filter = selection.filter(PENDING)?;
    let mut skipped = hotel_proposals::retire_gone(&filter, by).await?;
    let (mut accepted, mut failed) = (0, 0);
    for id in hotel_proposals::mergeable(&filter, limit).await? {
        match accept_pending(id, by).await {
            Ok(Some(Ok(_))) => accepted += 1,
            Ok(Some(Err(Refusal::BothAreGone | Refusal::OneIsGone))) => skipped += 1,
            // It still waits, so it is among the remaining ones, or somebody else has decided about it meanwhile.
            Ok(Some(Err(_)) | None) => {}
            Err(error) => {
                tracing::error!(%error, proposal_id = id, "a pair of hotels could not be merged");
                failed += 1;
            }
        }
    }
    let remaining = match hotel_proposals::count(&filter).await {
        Ok(remaining) => remaining.cast_signed(),
        Err(error) => {
            tracing::error!(%error, "the pairs that are left could not be counted");
            -1
        }
    };
    if accepted == 0 {
        skipped += remaining.max(0).unsigned_abs().saturating_sub(failed);
    }
    tracing::info!(
        by,
        accepted,
        skipped,
        failed,
        remaining,
        "pairs of hotels merged at once"
    );
    Ok(BulkAcceptance {
        accepted,
        skipped,
        failed,
        remaining,
        min_score: selection.min_score,
    })
}

async fn accept_pending(id: i64, by: &str) -> Result<Option<Result<Merge, Refusal>>> {
    db::transaction(async |tx| {
        let proposal = mapping_proposals::lock(tx, id).await?;
        let Some(proposal) = proposal.filter(|proposal| proposal.status == PENDING) else {
            return Ok(None);
        };
        merge(tx, Entity::Hotel, &proposal, by).await.map(Some)
    })
    .await
}

/// Merges the two of a pair and writes down what became of it.
async fn merge(
    tx: &mut Transaction<'_>,
    entity: Entity,
    proposal: &Proposal,
    by: &str,
) -> Result<Result<Merge, Refusal>> {
    let merge = canonical_merges::merge(tx, entity, &proposal.id_a, &proposal.id_b, by).await?;
    let status = match merge {
        Ok(_) => ACCEPTED,
        // Nobody can accept it any more, and nobody has rejected it.
        Err(Refusal::BothAreGone | Refusal::OneIsGone) if proposal.status == PENDING => SUPERSEDED,
        Err(_) => return Ok(merge),
    };
    mapping_proposals::decide(tx, proposal.id, status, by).await?;
    Ok(merge)
}

/// What an operator is told when two rows stay two.
pub(crate) fn why_not(entity: Entity, refusal: Refusal) -> (Code, &'static str) {
    match (refusal, entity) {
        (Refusal::BothAreGone, _) => (
            Code::NotFound,
            "the canonical entities this proposal names no longer exist",
        ),
        (Refusal::OneIsGone, _) => (
            Code::Conflict,
            "one of the two was merged into another one since; the next matching run proposes that pair if it still fits",
        ),
        (Refusal::SharedSupplier, Entity::Destination) => (
            Code::Conflict,
            "both destinations already carry a region of the same supplier; a destination cannot hold two regions of one \
             supplier",
        ),
        (Refusal::SharedSupplier, _) => (
            Code::Conflict,
            "both hotels already carry a member of the same supplier; a hotel cannot hold two rows of one supplier",
        ),
        (Refusal::TwoHotels, _) => (
            Code::RuleViolation,
            "this pair cannot be merged as it stands; merge the parent hotels first",
        ),
    }
}

async fn lock(tx: &mut Transaction<'_>, id: i64) -> Result<Proposal> {
    let proposal = mapping_proposals::lock(tx, id).await?;
    proposal.ok_or_else(|| no_such("mapping proposal"))
}

fn is_merged(proposal: &Proposal) -> bool {
    [ACCEPTED, AUTO_APPLIED].contains(&proposal.status.as_str())
}

impl Decision {
    fn already(proposal: Proposal) -> Self {
        Self {
            id: proposal.id,
            status: proposal.status,
            decided_by: proposal.decided_by.unwrap_or_default(),
            ..Self::default()
        }
    }
}
