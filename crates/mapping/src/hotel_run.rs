//! The job that finds the hotels which two suppliers both sell, and makes one hotel of them where nothing speaks against
//! it.
//!
//! It goes over the catalogue in one direction at a time ([`Leg`]): every hotel that the first supplier sells and the
//! second one does not, a page after the other.
//!
//! ```text
//! the queue     what earlier runs have left there and what is good enough by now
//! a page of hotels
//!   lookup      what each could be at the other supplier, and which words their names are made of
//!   judging     how alike they are, which one is the best, and what the other members of the two hotels say
//!   look back   what the other hotel of every pair could be at the first supplier
//!   ledger      the pairs enter the queue with their evidence, and those beyond doubt are merged
//! ```
//!
//! A hotel is merged once in a pass, because its pairs were judged by what it was before. When two suppliers bring the same
//! new hotel, the second pair is therefore left over, and the run goes over the legs with such pairs again until none is
//! left. Otherwise they would wait for whenever somebody starts the next run.
//!
//! A dry run goes the same way and writes the pairs to a file instead of the ledger, with what would have become of each.
//!
//! The names of a whole page tell which words are rare, so the page is looked up before the first pair of it is judged.
//! Only ids are kept from that. The hotels are read in full a few hundred at a time and forgotten, and what stays of a
//! page are the pairs worth proposing. This is why a run over the catalogue needs no more memory than one over a country.

mod annotation;
mod evidence;
mod hotels;
mod ledger;
mod lookup;
mod report;

use std::collections::{BTreeMap, HashSet};

use abeds_db::canonical_merges::Entity;
use abeds_db::{Result, hotel_candidates, hotel_proposals, mapping_proposals};
use abeds_matching::{Catalogue, Cluster, HotelPolicy, HotelProposal, Scorer, Shortlist, Vocabulary};
use serde::Serialize;

pub use self::annotation::{Annotated, Annotation, Reread};
use crate::automatic::{FAILED, Merges, Purpose, REFUSED, RUN};
use crate::legs::{Leg, Legs};
use crate::unswept::Complete;
use ledger::{Ledger, TOUCHED};
use lookup::{Shortlists, look_up};

/// How many hotels a page has. A word is as rare as it is among the names of the page, so another size gives other scores.
const PAGE: i64 = 25_000;
/// How many hotels are read in full at a time, together with everything that they could be.
const CHUNK: usize = 500;
/// How many passes a run makes at most. There is only a further one when the one before has merged something, so a run that
/// gets here has something wrong with it.
const PASSES: usize = 5;

/// A run, as it was asked for.
#[derive(Clone, Debug)]
pub struct HotelRun {
    /// Both directions find the same pairs, but the time it takes depends on how many hotels the first supplier has.
    pub legs: Legs,
    /// The score from which on a pair is worth an operator's time.
    pub propose_from: f64,
    pub policy: HotelPolicy,
    /// How many hotels of each leg it looks at. `None` for all.
    pub limit: Option<i64>,
    /// Only these hotels of each leg.
    pub among: Option<Vec<String>>,
    /// How many statements look hotels up at once.
    pub lookups: usize,
    pub queue: Queue,
    /// Takes the pairs of these legs out of the queue that it has not found again. Only right after a run over all hotels.
    pub retires: bool,
}

/// What a run does about the pairs that waited before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queue {
    First,
    /// It leaves them alone.
    Skip,
    /// It decides about them and looks for no others.
    Only,
}

/// What a run has done so far.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Tally {
    /// What became of the pairs that waited before it.
    pub queue: Merges,
    pub sweep: Swept,
    /// The Go service has given it the name, and finds the legs of our runs by it as we find those of its own.
    #[serde(rename = "Matching run complete")]
    pub complete: Complete,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Swept {
    /// How many times it went over legs. Hotels and pairs are counted the first time only, when it goes over all of them.
    pub passes: usize,
    /// The hotels that it has looked up.
    pub examined: usize,
    pub proposed: usize,
    #[serde(flatten)]
    pub merges: Merges,
    /// Pairs that a merge has settled or made impossible.
    pub superseded: u64,
    /// Pairs that it has not found again.
    pub retired: u64,
}

/// One leg, and what is the same for all of its pages.
struct Sweep<'a> {
    leg: &'a Leg,
    catalogue: &'a Catalogue,
    policy: &'a HotelPolicy,
    /// How many statements look hotels up at once.
    lookups: usize,
    /// Whether a source and what it could be are worth a closer look, by their score.
    keeps: &'a (dyn Fn(&Cluster, &Cluster, f64) -> bool + Sync),
}

impl HotelRun {
    /// Runs to the end. `progress` hears after every page how far it has come.
    pub async fn run(&self, mut purpose: Purpose<'_>, progress: &(dyn Fn(&Leg, &Tally) + Sync)) -> Result<Tally> {
        let mut ledger = Ledger::new(&self.policy);
        let is_dry = matches!(purpose, Purpose::DryRun(_));
        if !is_dry && self.queue != Queue::Skip {
            ledger.decide_queue().await?;
        }
        if self.queue == Queue::Only {
            return Ok(ledger.tally);
        }

        let legs = self.legs.read().await?;
        let started_at = hotel_proposals::evidence_clock().await?;
        ledger.tally.sweep.passes = 1;
        let mut left_over = self.pass(&legs, &mut ledger, &mut purpose, progress).await?;
        let mut tally = ledger.tally;
        // A dry run has changed nothing that could be judged anew, and one with a limit was asked to stay small.
        while !is_dry && self.limit.is_none() && !left_over.is_empty() && tally.sweep.passes < PASSES {
            let mut ledger = Ledger::new(&self.policy);
            ledger.tally.sweep.passes = tally.sweep.passes + 1;
            left_over = self.pass(&left_over, &mut ledger, &mut purpose, progress).await?;
            tally.sweep.settle(&ledger.tally.sweep);
        }
        if self.retires && !is_dry {
            let legs = Vec::from_iter(legs.iter().map(Leg::to_string));
            tally.sweep.retired = hotel_proposals::retire_unseen(&legs, started_at, RUN).await?;
        }
        if self.limit.is_none() && self.among.is_none() {
            tally.complete = Complete::of(&legs);
        }
        Ok(tally)
    }

    /// Goes over these legs once, and returns those of them with a pair that only a merge of this pass has kept from being
    /// merged.
    async fn pass(
        &self,
        legs: &[Leg],
        ledger: &mut Ledger<'_>,
        purpose: &mut Purpose<'_>,
        progress: &(dyn Fn(&Leg, &Tally) + Sync),
    ) -> Result<Vec<Leg>> {
        let catalogue = evidence::of_the_catalogue().await?;
        // The lower id comes first.
        let rejected: HashSet<(String, String)> =
            HashSet::from_iter(mapping_proposals::rejected_pairs(Entity::Hotel).await?);
        let is_worthwhile = |source: &Cluster, target: &Cluster, score: f64| {
            let (a, b) = (source.hotel_id(), target.hotel_id());
            score >= self.propose_from && !rejected.contains(&(a.min(b).to_owned(), a.max(b).to_owned()))
        };
        let mut left_over = Vec::new();
        for leg in legs {
            let touched = ledger.tally.sweep.merges.waiting(TOUCHED);
            let sweep = Sweep {
                leg,
                catalogue: &catalogue,
                policy: &self.policy,
                lookups: self.lookups,
                keeps: &is_worthwhile,
            };
            let mut after = String::new();
            let mut left = self.limit.unwrap_or(i64::MAX);
            while left > 0 {
                let among = self.among.as_deref();
                let ids = hotel_candidates::unmatched(&leg.source, &leg.target, among, &after, left.min(PAGE)).await?;
                let Some(last) = ids.last() else {
                    break;
                };
                after.clone_from(last);
                left -= PAGE;

                let pairs = sweep.page(&hotels::sources(&ids, &leg.source).await?).await?;
                ledger.tally.sweep.examined += ids.len();
                match purpose {
                    Purpose::Merge { run_id } => ledger.enter(&leg.to_string(), &pairs, *run_id).await?,
                    Purpose::DryRun(file) => ledger.rehearse(&leg.to_string(), &pairs, &mut **file)?,
                }
                progress(leg, &ledger.tally);
            }
            if ledger.tally.sweep.merges.waiting(TOUCHED) > touched {
                left_over.push(leg.clone());
            }
        }
        Ok(left_over)
    }
}

impl Swept {
    /// Adds what a later pass has done: its merges, and what is left over after it instead of what was left before.
    fn settle(&mut self, later: &Self) {
        self.passes = later.passes;
        self.superseded += later.superseded;
        self.merges.merged += later.merges.merged;
        for reason in [REFUSED, FAILED] {
            let count = self.merges.waiting(reason) + later.merges.waiting(reason);
            self.merges.set_waiting(reason, count);
        }
        self.merges.set_waiting(TOUCHED, later.merges.waiting(TOUCHED));
    }
}

impl Sweep<'_> {
    /// The pairs of a page that are worth a closer look, by the hotel they were found for, the best one of each first.
    async fn page(&self, sources: &[Cluster]) -> Result<Vec<HotelProposal>> {
        let mut words = Vocabulary::default();
        for Cluster { anchor, .. } in sources {
            words.add(&anchor.name, &anchor.city);
        }
        let heard = |_: &str, name: &str, city: &str| words.add(name, city);
        let shortlists = look_up(sources, &self.leg.target, self.lookups, heard).await?;
        let mut pairs = self.judge(sources, &shortlists, &words).await?;
        drop(shortlists);
        self.look_back(&mut pairs, words).await?;
        Ok(pairs)
    }

    async fn judge(
        &self,
        sources: &[Cluster],
        shortlists: &Shortlists,
        words: &Vocabulary,
    ) -> Result<Vec<HotelProposal>> {
        let mut pairs = Vec::new();
        for sources in sources.chunks(CHUNK) {
            let found = sources
                .iter()
                .filter_map(|source| Some((source, shortlists.get(source.hotel_id())?)));
            let hotels = hotels::read(found.clone().flat_map(|(_, found)| found).collect()).await?;
            let properties = sources.iter().chain(hotels.values()).flat_map(Cluster::members);
            let evidence = evidence::of_properties(properties.collect()).await?;
            let scorer = Scorer {
                vocabulary: Some(words),
                catalogue: Some(self.catalogue),
                evidence: Some(&evidence),
                ..Scorer::default()
            };
            for (source, found) in found {
                let counterparts = found.iter().filter_map(|found| hotels.get(found)).collect();
                let list = Shortlist { source, counterparts };
                pairs.extend(list.proposals(&scorer, |target, score| (self.keeps)(source, target, score)));
            }
        }
        Ok(pairs)
    }

    /// Looks at every pair from its other hotel. Each of the two has to be the best that the other one could be, and what
    /// is rare around the first one may be common around the second one.
    async fn look_back(&self, pairs: &mut [HotelProposal], words: Vocabulary) -> Result<()> {
        let policy = self.policy;
        let mut targets = BTreeMap::new();
        let mut decisive = HashSet::new();
        for pair in pairs.iter() {
            targets.insert(pair.target.hotel_id(), &pair.target);
            if pair.hangs_on_reverse(policy) {
                decisive.insert(pair.target.hotel_id());
            }
        }
        // A pair is merged by the words around the pairs that may be merged. What the others are weighed by, for the
        // operators, must not have a say in that.
        let (mut few, mut all) = (words.clone(), words);
        let heard = |asked: &str, name: &str, city: &str| {
            all.add(name, city);
            if decisive.contains(asked) {
                few.add(name, city);
            }
        };
        let rivals = look_up(targets.into_values(), &self.leg.source, self.lookups, heard).await?;

        let mut by_target = Vec::from_iter(pairs.iter_mut());
        by_target.sort_by(|a, b| a.target.hotel_id().cmp(b.target.hotel_id()));
        for pairs in by_target.chunks_mut(CHUNK) {
            let found = pairs.iter().filter_map(|pair| rivals.get(pair.target.hotel_id()));
            let hotels = hotels::read(found.flatten().collect()).await?;
            let sides = pairs.iter().flat_map(|pair| [&pair.source.anchor, &pair.target.anchor]);
            let properties = sides.chain(hotels.values().map(|hotel| &hotel.anchor));
            let evidence = evidence::of_properties(properties.collect()).await?;
            for pair in pairs {
                let words = if pair.hangs_on_reverse(policy) { &few } else { &all };
                let scorer = Scorer {
                    vocabulary: Some(words),
                    catalogue: Some(self.catalogue),
                    evidence: Some(&evidence),
                    ..Scorer::default()
                };
                let rivals = rivals.get(pair.target.hotel_id()).into_iter().flatten();
                let mut counterparts = Vec::from_iter(rivals.filter_map(|found| hotels.get(found)));
                if counterparts
                    .iter()
                    .all(|rival| rival.hotel_id() != pair.source.hotel_id())
                {
                    counterparts.push(&pair.source);
                }
                let list = Shortlist {
                    source: &pair.target,
                    counterparts,
                };
                if let Some(standing) = list.ranking(&scorer).standing(pair.source.hotel_id()) {
                    pair.look_back(standing, policy);
                }
            }
        }
        Ok(())
    }
}
