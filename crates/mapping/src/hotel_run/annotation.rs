//! A fresh look at the pairs that wait already. What is known about their hotels changes after a run has proposed them, and
//! an operator decides by what is written beside a pair.
//!
//! Only that is written anew. The score and the signals of a pair stay those of the run that proposed it, because the queue
//! is sorted by them and later runs decide by them.

use std::collections::{BTreeSet, HashMap};

use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_proposals::{self, Proposal};
use abeds_db::{Result, hotel_candidates, hotel_proposals};
use abeds_matching::{Catalogue, HotelPolicy, HotelProposal};
use serde::Serialize;

use super::report::Evidence;
use super::{Sweep, evidence, hotels};
use crate::automatic::Purpose;
use crate::legs::{Leg, Legs};
use crate::unswept::Complete;

/// How many pairs a page has. A word is as rare as it is among the hotels of the page, so another size gives other scores.
const PAGE: i64 = 2_000;

/// A look at the queue, as it was asked for.
#[derive(Clone, Debug)]
pub struct Annotation {
    /// The legs that the pairs may be from.
    pub legs: Legs,
    /// How many pairs it looks at. `None` for all.
    pub limit: Option<i64>,
    /// How many statements look hotels up at once.
    pub lookups: usize,
}

/// What a look at the queue has shown so far.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Annotated {
    pub queue: Reread,
    /// Always empty. Its row is of the same kind as that of a run, and without this it would pass for one.
    #[serde(rename = "Matching run complete")]
    pub complete: Complete,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Reread {
    pub pairs: usize,
    /// The pairs that a run would find again.
    pub found: usize,
    /// Of those, the ones where each of the two is clearly the best that the other one could be.
    pub mutual: usize,
    /// Of those, the ones whose members contradict each other.
    pub vetoed: usize,
    /// The pairs that the lookup does not come across any more.
    pub lost: usize,
    /// The pairs that no leg leads to: a hotel is gone, or one supplier has a member in both.
    pub without_leg: usize,
}

/// A waiting pair the way a leg goes that can have proposed it.
#[derive(Clone, Copy)]
struct Way<'a> {
    leg: &'a str,
    source: &'a str,
    target: &'a str,
}

/// A waiting pair, and what is found of it.
struct Reading<'a> {
    pair: &'a Proposal,
    /// In the order of the legs. A hotel with several suppliers can be reached on more than one, and the pair does not say
    /// which of them has proposed it.
    ways: Vec<Way<'a>>,
    /// The pair as it looks now, by every leg that has come across it.
    found: Vec<(&'a str, HotelProposal)>,
}

impl Annotation {
    /// Runs to the end. `progress` hears after every page how far it has come.
    pub async fn run(&self, mut purpose: Purpose<'_>, progress: &(dyn Fn(&Annotated) + Sync)) -> Result<Annotated> {
        let mut annotated = Annotated::default();
        let catalogue = evidence::of_the_catalogue().await?;
        let legs = self.legs.read().await?;
        let legs = Vec::from_iter(legs.iter().map(|leg| (leg.to_string(), leg)));
        let mut after = 0;
        let mut left = self.limit.unwrap_or(i64::MAX);
        while left > 0 {
            let waiting = mapping_proposals::pending_after(Entity::Hotel, after, left.min(PAGE)).await?;
            let Some(last) = waiting.last() else {
                break;
            };
            after = last.id;
            left -= PAGE;

            let mut readings = readings(&waiting, &legs).await?;
            for (name, leg) in &legs {
                let mut on_leg = HashMap::new();
                for (at, reading) in readings.iter().enumerate() {
                    let way = reading.ways.iter().find(|way| way.leg == name);
                    on_leg.extend(way.map(|way| ((way.source, way.target), at)));
                }
                for pair in self.follow(leg, &catalogue, &on_leg).await? {
                    let at = on_leg[&(pair.source.hotel_id(), pair.target.hotel_id())];
                    readings[at].found.push((name, pair));
                }
            }
            let evidence = readings.iter().map(|reading| reading.evidence(&mut annotated.queue));
            let evidence: Vec<Evidence> = evidence.collect();
            match &mut purpose {
                Purpose::Merge { run_id } => hotel_proposals::store_evidence(&evidence, *run_id).await?,
                Purpose::DryRun(file) => {
                    for evidence in &evidence {
                        serde_json::to_writer(&mut **file, evidence)?;
                        file.write_all(b"\n")?;
                    }
                }
            }
            progress(&annotated);
        }
        Ok(annotated)
    }

    /// Looks for the waiting pairs of a leg, whose source comes first in `on_leg`.
    async fn follow(
        &self,
        leg: &Leg,
        catalogue: &Catalogue,
        on_leg: &HashMap<(&str, &str), usize>,
    ) -> Result<Vec<HotelProposal>> {
        let sweep = Sweep {
            leg,
            catalogue,
            // Nothing is merged, so no pair hangs on what the look back shows.
            policy: &HotelPolicy::default(),
            lookups: self.lookups,
            keeps: &|source, target, _| on_leg.contains_key(&(source.hotel_id(), target.hotel_id())),
        };
        let sources: BTreeSet<&str> = on_leg.keys().map(|(source, _)| *source).collect();
        sweep
            .page(&hotels::sources(&Vec::from_iter(sources), &leg.source).await?)
            .await
    }
}

async fn readings<'a>(waiting: &'a [Proposal], legs: &'a [(String, &Leg)]) -> Result<Vec<Reading<'a>>> {
    let ids: BTreeSet<&str> = waiting.iter().flat_map(|pair| [&*pair.id_a, &*pair.id_b]).collect();
    let mut suppliers: HashMap<String, BTreeSet<String>> = HashMap::new();
    for member in hotel_candidates::members(&Vec::from_iter(ids)).await? {
        suppliers.entry(member.hotel_id).or_default().insert(member.supplier);
    }
    let reading = |pair: &'a Proposal| {
        let ways = suppliers.get(&pair.id_a).zip(suppliers.get(&pair.id_b));
        Reading {
            pair,
            ways: ways.map_or_else(Vec::new, |(a, b)| ways_to(pair, a, b, legs)),
            found: Vec::new(),
        }
    };
    Ok(waiting.iter().map(reading).collect())
}

/// How the legs lead to a pair, by the suppliers of its two hotels. Two hotels of one supplier are never proposed.
fn ways_to<'a>(
    pair: &'a Proposal,
    a: &BTreeSet<String>,
    b: &BTreeSet<String>,
    legs: &'a [(String, &Leg)],
) -> Vec<Way<'a>> {
    if !a.is_disjoint(b) {
        return Vec::new();
    }
    let leads = |leg: &Leg, from: &BTreeSet<String>, to: &BTreeSet<String>| {
        from.contains(&leg.source) && !from.contains(&leg.target) && to.contains(&leg.target)
    };
    let way = |(name, leg): &'a (String, &Leg)| {
        let (source, target) = if leads(leg, a, b) {
            (&pair.id_a, &pair.id_b)
        } else if leads(leg, b, a) {
            (&pair.id_b, &pair.id_a)
        } else {
            return None;
        };
        Some(Way {
            leg: name,
            source,
            target,
        })
    };
    legs.iter().filter_map(way).collect()
}

impl Reading<'_> {
    /// What is written beside the pair. When several legs have found it, the one tells most that comes nearest to the score
    /// that the pair waits with, because that is the leg which has proposed it.
    fn evidence(&self, tally: &mut Reread) -> Evidence<'_> {
        tally.pairs += 1;
        let off = |found: &HotelProposal| (found.score.total - self.pair.score).abs();
        let nearest = self.found.iter().min_by(|(_, a), (_, b)| off(a).total_cmp(&off(b)));
        if let Some((leg, found)) = nearest {
            tally.found += 1;
            tally.mutual += usize::from(found.is_mutual());
            tally.vetoed += usize::from(found.members.veto().is_some());
            return Evidence::again(found, leg, &self.pair.signals);
        }
        if let Some(way) = self.ways.first() {
            tally.lost += 1;
            Evidence::lost(way.leg, (way.source, way.target), self.pair)
        } else {
            tally.without_leg += 1;
            Evidence::lost("", (&self.pair.id_a, &self.pair.id_b), self.pair)
        }
    }
}
