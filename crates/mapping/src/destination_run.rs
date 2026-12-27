//! The job that finds out which region of another supplier a zone is.
//!
//! The evidence are the hotels that both suppliers sell: most hotels of the zone have to be in the region. The name says
//! which of the regions with these hotels it is, because every hotel of Fatih is in Istanbul too, and a search for the
//! district must not show the whole city. A zone without a region of its name stays alone.

use std::collections::HashSet;

use abeds_db::Result;
use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_proposals::{self, Found};
use abeds_db::zone_candidates::{ZoneCandidate, zone_candidates};
use serde::Serialize;

use crate::automatic::{self, Merges, Purpose, RUN};
use crate::legs::Leg;

/// The share of the zone's hotels that a region needs to be proposed at all.
const SHARE_TO_PROPOSE: f64 = 0.5;
/// The share from which on it is the zone, when there are enough hotels and no rival.
const SHARE_TO_MERGE: f64 = 0.8;
/// One or two hotels can be in a region of the same name by accident.
const HOTELS_TO_MERGE: i32 = 3;
/// How far another region of the same name has to be behind.
const LEAD_OVER_RIVALS: f64 = 0.1;

/// The score of a pair that is the same place by this rule goes from here to 1. All others stay below.
const CERTAIN: f64 = 0.95;
const UNCERTAIN: f64 = 0.94;

// What speaks for a pair and against it. The rows already written carry these names, so they are never changed.
const SAME_NAME: &str = "zone_name";
const SAME_HOTELS: &str = "hotel_containment";
const FEW_HOTELS: &str = "few_hotels";
/// Another region of the same name has nearly as many hotels.
const CONTESTED: &str = "contested";
/// Another zone is the region rather than this one.
const TARGET_CONTESTED: &str = "target_contested";

const BELOW: &str = "below";
/// How many pairs one statement writes.
const CHUNK: usize = 5_000;

/// A run, as it was asked for.
#[derive(Clone, Debug)]
pub struct DestinationRun {
    /// From the supplier with the zones to the one with the regions.
    pub leg: Leg,
    /// The score from which on a pair is merged. `None` merges nothing.
    pub merge_from: Option<f64>,
}

/// What a run has done.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DestinationTally {
    pub sweep: DestinationSweep,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DestinationSweep {
    /// The zones with a region of the same name that holds a hotel of theirs.
    pub zones: usize,
    pub proposed: usize,
    #[serde(flatten)]
    pub merges: Merges,
    /// Zones whose hotels are elsewhere for the most part.
    pub below_share: usize,
    /// Zones whose region has another zone already.
    pub target_taken: usize,
    /// Pairs that an operator has rejected.
    pub rejected: usize,
    /// Pairs that a merge has settled or made impossible.
    pub superseded: u64,
}

/// A zone and the region that it may be.
#[derive(Clone, Debug, Serialize)]
struct Pair {
    #[serde(flatten)]
    zone: ZoneCandidate,
    share: f64,
    runner_up_share: f64,
    score: f64,
    signals: Vec<&'static str>,
}

/// A line in the file of a dry run. The names are those of the Go service, so that the files of both can be held against
/// each other.
#[derive(Debug, Serialize)]
struct Line<'a> {
    kind: &'static str,
    #[serde(flatten)]
    pair: &'a Pair,
    /// It would have been merged.
    auto: bool,
    applied: bool,
}

impl DestinationRun {
    pub async fn run(&self, purpose: Purpose<'_>) -> Result<DestinationTally> {
        let mut tally = DestinationSweep::default();
        let candidates = zone_candidates(&self.leg.source, &self.leg.target).await?;
        let rejected = mapping_proposals::rejected_pairs(Entity::Destination).await?;
        let pairs = plan(candidates, &HashSet::from_iter(rejected), &mut tally);
        tally.proposed = pairs.len();
        let is_certain = |pair: &Pair| self.merge_from.is_some_and(|lowest| pair.score >= lowest);

        if let Purpose::DryRun(file) = purpose {
            for pair in &pairs {
                let auto = is_certain(pair);
                tally.merges.count((!auto).then_some(BELOW));
                let line = Line {
                    kind: "destination_proposal",
                    pair,
                    auto,
                    applied: false,
                };
                serde_json::to_writer(&mut *file, &line)?;
                file.write_all(b"\n")?;
            }
            file.flush()?;
            return Ok(DestinationTally { sweep: tally });
        }

        for pairs in pairs.chunks(CHUNK) {
            let found = Vec::from_iter(pairs.iter().map(Pair::found));
            mapping_proposals::propose(Entity::Destination, &found).await?;
        }
        for pair in &pairs {
            let reason = if is_certain(pair) {
                automatic::merge(Entity::Destination, pair.ids()).await
            } else {
                Some(BELOW)
            };
            tally.merges.count(reason);
        }
        tally.superseded = mapping_proposals::retire_stale(Entity::Destination, RUN).await?;
        Ok(DestinationTally { sweep: tally })
    }
}

impl Pair {
    fn ids(&self) -> (&str, &str) {
        (&self.zone.zone_destination_id, &self.zone.target_destination_id)
    }

    fn found(&self) -> Found<'_> {
        let (id_a, id_b) = self.ids();
        Found {
            id_a,
            id_b,
            score: self.score,
            signals: self.signals.clone(),
        }
    }
}

/// The best region of every zone, if it is good enough. The candidates come by zone, the one with the most hotels first.
fn plan(
    candidates: Vec<ZoneCandidate>,
    rejected: &HashSet<(String, String)>,
    tally: &mut DestinationSweep,
) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for zone in candidates.chunk_by(|a, b| a.zone_region_id == b.zone_region_id) {
        tally.zones += 1;
        let is_rejected = |region: &&ZoneCandidate| {
            rejected.contains(&(region.zone_destination_id.clone(), region.target_destination_id.clone()))
        };
        // When the best region is not the zone, the next one may still be.
        let (refused, regions): (Vec<_>, Vec<_>) = zone.iter().partition(is_rejected);
        tally.rejected += refused.len();
        let Some(best) = regions.first() else {
            continue;
        };
        if share(best) < SHARE_TO_PROPOSE {
            tally.below_share += 1;
        } else if best.target_taken {
            tally.target_taken += 1;
        } else {
            let rival = regions
                .iter()
                .find(|region| region.target_destination_id != best.target_destination_id);
            pairs.push(Pair::new(best, rival.map_or(0.0, |rival| share(rival))));
        }
    }
    leave_a_region_to_one_zone(&mut pairs);
    pairs
}

fn share(region: &ZoneCandidate) -> f64 {
    f64::from(region.votes) / f64::from(region.merged)
}

impl Pair {
    fn new(zone: &ZoneCandidate, runner_up_share: f64) -> Self {
        let share = share(zone);
        let has_few_hotels = zone.merged < HOTELS_TO_MERGE;
        let is_contested = runner_up_share > 0.0 && share - runner_up_share < LEAD_OVER_RIVALS;
        let mut signals = vec![SAME_NAME, SAME_HOTELS];
        signals.extend(has_few_hotels.then_some(FEW_HOTELS));
        signals.extend(is_contested.then_some(CONTESTED));
        let is_certain = share >= SHARE_TO_MERGE && !has_few_hotels && !is_contested;
        Self {
            zone: zone.clone(),
            share,
            runner_up_share,
            score: if is_certain {
                CERTAIN + (1.0 - CERTAIN) * (share - SHARE_TO_MERGE) / (1.0 - SHARE_TO_MERGE)
            } else {
                share.min(UNCERTAIN)
            },
            signals,
        }
    }
}

/// A destination has one zone of a supplier. Of several zones that could be one region, the one with the most hotels in it
/// is. An operator decides about the others.
fn leave_a_region_to_one_zone(pairs: &mut [Pair]) {
    let mut by_region = Vec::from_iter(pairs);
    by_region.sort_by(|a, b| {
        let (a, b) = (&a.zone, &b.zone);
        a.target_destination_id
            .cmp(&b.target_destination_id)
            .then(b.votes.cmp(&a.votes))
            .then_with(|| a.zone_region_id.cmp(&b.zone_region_id))
    });
    let is_same = |a: &&mut Pair, b: &&mut Pair| a.zone.target_destination_id == b.zone.target_destination_id;
    for zones in by_region.chunk_by_mut(is_same) {
        for pair in &mut zones[1..] {
            pair.signals.push(TARGET_CONTESTED);
            pair.score = pair.score.min(UNCERTAIN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A region that holds `votes` of the ten hotels of a zone.
    fn region(zone: &str, target: &str, votes: i32) -> ZoneCandidate {
        ZoneCandidate {
            zone_destination_id: format!("D-{zone}"),
            zone_region_id: zone.to_owned(),
            merged: 10,
            target_destination_id: format!("D-{target}"),
            target_region_id: target.to_owned(),
            votes,
            ..ZoneCandidate::default()
        }
    }

    fn planned(candidates: Vec<ZoneCandidate>) -> Vec<(String, f64, Vec<&'static str>)> {
        let pairs = plan(candidates, &HashSet::new(), &mut DestinationSweep::default());
        let seen = |pair: Pair| {
            (
                pair.zone.target_region_id,
                (pair.score * 1e4).round() / 1e4,
                pair.signals,
            )
        };
        pairs.into_iter().map(seen).collect()
    }

    #[test]
    fn a_region_is_the_zone_when_it_has_most_of_its_hotels() {
        let plain = vec![SAME_NAME, SAME_HOTELS];
        assert_eq!(
            planned(vec![region("z", "all", 10)]),
            [("all".into(), 1.0, plain.clone())]
        );
        assert_eq!(
            planned(vec![region("z", "most", 8)]),
            [("most".into(), 0.95, plain.clone())]
        );
        assert_eq!(planned(vec![region("z", "half", 5)]), [("half".into(), 0.5, plain)]);
        assert!(planned(vec![region("z", "few", 4)]).is_empty());
    }

    #[test]
    fn a_pair_waits_for_an_operator_when_anything_is_unclear() {
        let contested = planned(vec![region("z", "one", 10), region("z", "other", 10)]);
        assert_eq!(
            contested,
            [("one".into(), 0.94, vec![SAME_NAME, SAME_HOTELS, CONTESTED])]
        );
        let clear = planned(vec![region("z", "one", 10), region("z", "other", 8)]);
        assert_eq!(clear[0].1, 1.0);

        let mut small = region("z", "one", 2);
        small.merged = 2;
        assert_eq!(
            planned(vec![small]),
            [("one".into(), 0.94, vec![SAME_NAME, SAME_HOTELS, FEW_HOTELS])]
        );
    }

    #[test]
    fn a_region_becomes_only_one_of_two_zones() {
        let zones = planned(vec![region("first", "same", 9), region("second", "same", 10)]);
        assert_eq!(
            zones[0],
            ("same".into(), 0.94, vec![SAME_NAME, SAME_HOTELS, TARGET_CONTESTED])
        );
        assert_eq!(zones[1].1, 1.0);
        let mut taken = region("z", "one", 10);
        taken.target_taken = true;
        assert!(planned(vec![taken]).is_empty());
    }

    #[test]
    fn the_next_region_is_looked_at_when_an_operator_has_rejected_the_best_one() {
        let rejected = HashSet::from([("D-z".to_owned(), "D-one".to_owned())]);
        let mut tally = DestinationSweep::default();
        let pairs = plan(
            vec![region("z", "one", 10), region("z", "other", 9)],
            &rejected,
            &mut tally,
        );
        assert_eq!(pairs[0].zone.target_region_id, "other");
        assert_eq!((tally.zones, tally.rejected), (1, 1));
    }
}
