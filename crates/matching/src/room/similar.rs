//! The last pass: rooms whose names are alike but not equal. Its scores vary, unlike those of the
//! passes before it, and close calls go to an operator.

use std::collections::HashMap;

use super::candidate::RoomCandidate;
use super::cluster::Clusters;
use super::features::Features;
use super::plan::{Planner, RoomName};
use super::proposal::{RoomClass, RoomSignal};
use crate::trigram::Trigrams;

/// Below this two names share little more than a "Room" or a "Suite". Holds before and after the
/// penalties.
pub(super) const SIMILARITY_FLOOR: f64 = 0.65;
/// What every product difference costs. One takes a pair of nearly equal names to 0.69, and two
/// take any pair below the floor.
pub(super) const MISMATCH_PENALTY: f64 = 0.30;
/// A rival this close makes a pair an operator's question: "Deluxe Room" beside "Deluxe Room, Sea
/// View" and "Deluxe Room, City View" is a coin toss.
const CONTESTED_MARGIN: f64 = 0.05;

/// A room name in the forms it is compared in.
struct SimilarName<'a> {
    candidate: &'a RoomCandidate<'a>,
    base: Trigrams,
    features: Features,
}

/// Two clusters and the pair of their names that is most alike.
struct SimilarPair<'a> {
    a: usize,
    b: usize,
    best: Match<'a>,
}

struct Match<'a> {
    a: &'a RoomCandidate<'a>,
    b: &'a RoomCandidate<'a>,
    score: f64,
    signals: Vec<RoomSignal>,
}

impl<'a> Planner<'a, '_> {
    /// Joins the clusters whose names are alike, the best pair first, as long as they hold no
    /// supplier in common.
    ///
    /// Contested pairs are found before any is joined, and joined like the others here: what
    /// becomes of them is decided later.
    pub(super) fn similar_name_pass(&mut self) {
        let mut pairs = self.similar_pairs();
        for at in contested(&pairs, &self.clusters) {
            pairs[at].best.signals.push(RoomSignal::Contested);
        }
        pairs.sort_by(|x, y| {
            let ids = |pair: &Match<'a>| {
                let (a, b) = (pair.a.room_id(), pair.b.room_id());
                joined(a.min(b), a.max(b))
            };
            y.best
                .score
                .total_cmp(&x.best.score)
                .then_with(|| ids(&x.best).cmp(ids(&y.best)))
        });
        for SimilarPair { a, b, best } in pairs {
            // An earlier pair may have grown either side since this one was scored, so a rejection
            // is checked again: A with B and B with C must not unite A with a C it was kept from.
            let (a, b) = (self.clusters.root(a), self.clusters.root(b));
            if self.clusters.are_disjoint(a, b) && !self.is_rejected(a, b) {
                self.propose_similar(best.a, best.b, best.score, best.signals);
                self.clusters.join(a, b);
            }
        }
    }

    fn similar_pairs(&self) -> Vec<SimilarPair<'a>> {
        let clusters: Vec<(usize, Vec<SimilarName>)> = self
            .open_names()
            .into_iter()
            .map(|(root, names)| (root, names.into_iter().map(SimilarName::new).collect()))
            .collect();
        let mut pairs = Vec::new();
        for (at, (a, names_a)) in clusters.iter().enumerate() {
            for (b, names_b) in &clusters[at + 1..] {
                if self.clusters.are_disjoint(*a, *b)
                    && let Some(best) = best_match(names_a, names_b)
                    && !self.is_rejected(*a, *b)
                {
                    pairs.push(SimilarPair { a: *a, b: *b, best });
                }
            }
        }
        pairs
    }
}

impl<'a> SimilarName<'a> {
    fn new(name: &RoomName<'a>) -> Self {
        let candidate = name.candidate;
        Self {
            candidate,
            base: Trigrams::new(name.base.clone()),
            features: Features::new(&candidate.row.name, &candidate.normalized_name),
        }
    }

    /// `None` for two names that state different products or are not alike enough.
    fn compare(&self, other: &Self) -> Option<Match<'a>> {
        let (a, b) = (&self.features, &other.features);
        if a.facets.conflict(&b.facets) {
            return None;
        }
        // Dropping "Room" helps a long name and costs a short one, so the better of both counts.
        let similarity = self.base.similarity(&other.base).max(a.text.similarity(&b.text));
        if similarity < SIMILARITY_FLOOR {
            return None;
        }
        let mismatches = a.mismatches(b);
        let score = similarity - MISMATCH_PENALTY * mismatches.len() as f64;
        if score < SIMILARITY_FLOOR {
            return None;
        }
        let mut signals = vec![RoomSignal::Pass(RoomClass::SimilarName)];
        signals.extend(a.facets.agreements(&b.facets));
        signals.extend(mismatches);
        Some(Match {
            a: self.candidate,
            b: other.candidate,
            score,
            signals,
        })
    }
}

/// The best match of two clusters' names; of equal ones the lowest ids.
fn best_match<'a>(a: &[SimilarName<'a>], b: &[SimilarName<'a>]) -> Option<Match<'a>> {
    let ids = |pair: &Match<'a>| joined(pair.a.room_id(), pair.b.room_id());
    let mut best: Option<Match> = None;
    for found in a.iter().flat_map(|a| b.iter().filter_map(|b| a.compare(b))) {
        let better = best
            .as_ref()
            .is_none_or(|best| found.score > best.score || found.score == best.score && ids(&found).lt(ids(best)));
        if better {
            best = Some(found);
        }
    }
    best
}

/// The pairs for which either room has another match nearly as good at a supplier of its
/// counterpart.
fn contested(pairs: &[SimilarPair], clusters: &Clusters) -> Vec<usize> {
    let mut matches: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for (at, pair) in pairs.iter().enumerate() {
        matches.entry(pair.a).or_default().push((at, pair.b));
        matches.entry(pair.b).or_default().push((at, pair.a));
    }
    let has_rival = |at: usize, side: usize, counterpart: usize| {
        let enough = pairs[at].best.score - CONTESTED_MARGIN;
        matches[&side].iter().any(|&(other, rival)| {
            other != at && pairs[other].best.score >= enough && !clusters.are_disjoint(rival, counterpart)
        })
    };
    let is_contested = |at: &usize| {
        let SimilarPair { a, b, .. } = pairs[*at];
        has_rival(*at, a, b) || has_rival(*at, b, a)
    };
    (0..pairs.len()).filter(is_contested).collect()
}

/// Ties are ordered by the two ids written as one text, as in Go.
fn joined<'t>(a: &'t str, b: &'t str) -> impl Iterator<Item = u8> + 't {
    a.bytes().chain(b.bytes())
}
