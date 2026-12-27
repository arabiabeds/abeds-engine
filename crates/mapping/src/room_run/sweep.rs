//! The rooms of the suppliers that sell the same hotel.

use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_proposals::{self, Found};
use abeds_db::{Error, Result, room_candidates};
use abeds_matching::room::{Fate, ProposalRow, RoomDecision, RoomPolicy, RoomProposal, RoomRow, Survivors, candidates};
use laravel::task;

use super::report::{PairLine, write};
use super::{PAGE, Progress, RoomRun, RoomRunTally, RoomStep, row};
use crate::automatic::{self, Merges, Purpose, RUN};

impl RoomRun {
    pub(super) async fn sweep(
        &self,
        purpose: &mut Purpose<'_>,
        tally: &mut RoomRunTally,
        progress: Progress<'_>,
    ) -> Result<()> {
        let rejected = mapping_proposals::rejected_pairs(Entity::Room).await?;
        let policy = RoomPolicy {
            auto_apply: self.merge_from,
            hold: self.hold.clone(),
            rejected: rejected.into_iter().collect(),
        };
        let mut after = String::new();
        let mut left = self.limit.unwrap_or(i64::MAX);
        while left > 0 {
            let hotels = room_candidates::next_shared_hotels(&after, left.min(PAGE)).await?;
            let Some(last) = hotels.last() else {
                break;
            };
            after.clone_from(last);
            left -= PAGE;

            let rows: Vec<RoomRow> = room_candidates::of_hotels(&hotels)
                .await?
                .into_iter()
                .map(row)
                .collect();
            let candidates = candidates(&rows);
            let decision = RoomDecision::new(&candidates, &policy);
            tally.sweep.hotels += hotels.len();
            tally.sweep.count(&decision.tally);
            tally.sweep.asked += decision.with(Fate::Review).count();
            if let Purpose::DryRun(file) = purpose {
                for (pair, fate) in &decision.proposals {
                    let is_merged = *fate == Fate::Merge;
                    write(*file, &PairLine::of(pair, is_merged || *fate == Fate::Count, is_merged))?;
                    tally.sweep.merges.merged += u64::from(is_merged);
                }
            } else {
                tally.sweep.merges.add(self.settle(&decision).await?);
            }
            progress("sweep", RoomStep::Sweep(&tally.sweep));
        }
        if let Purpose::Merge { .. } = purpose {
            tally.sweep.superseded = mapping_proposals::retire_stale(Entity::Room, RUN).await?;
        }
        Ok(())
    }

    /// Merges what is beyond doubt, and then asks about the others, by the rooms that are left.
    async fn settle(&self, decision: &RoomDecision<'_>) -> Result<Merges> {
        propose(&decision.merge_rows()).await?;
        let pairs: Vec<&RoomProposal> = decision.with(Fate::Merge).collect();
        let hotels: Vec<Vec<&RoomProposal>> = pairs
            .chunk_by(|a, b| a.hotel_id == b.hotel_id)
            .map(<[_]>::to_vec)
            .collect();
        let merge = async |pairs: Vec<&RoomProposal<'_>>| Ok::<_, Error>(merge_hotel(&pairs).await);
        let mut survivors = Survivors::default();
        let mut merges = Merges::default();
        for (of_hotel, done) in task::map(hotels, self.workers, merge).await? {
            survivors.extend([of_hotel]);
            merges.add(done);
        }
        propose(&decision.review_rows(&survivors)).await?;
        Ok(merges)
    }
}

/// Merges the pairs of one hotel one after the other. With three suppliers a room is part of two pairs, so the second one
/// may be about a room that the first one has absorbed.
async fn merge_hotel(pairs: &[&RoomProposal<'_>]) -> (Survivors, Merges) {
    let mut survivors = Survivors::default();
    let mut merges = Merges::default();
    for pair in pairs {
        let Some(now) = survivors.pair(pair.id_a, pair.id_b) else {
            continue;
        };
        let merged = automatic::merge_as(Entity::Room, (pair.id_a, pair.id_b), now).await;
        merges.count(merged.as_ref().err().copied());
        if let Ok(merge) = merged {
            survivors.absorbed(&merge.absorbed_id, &merge.survivor_id);
        }
    }
    (survivors, merges)
}

pub(super) async fn propose(rows: &[ProposalRow<'_>]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let found = rows.iter().map(|row| Found {
        id_a: row.id_a,
        id_b: row.id_b,
        score: row.score,
        signals: row.signals.iter().map(|signal| signal.label()).collect(),
    });
    mapping_proposals::propose(Entity::Room, &found.collect::<Vec<_>>()).await
}
