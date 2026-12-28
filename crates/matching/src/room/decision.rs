//! Sorts a plan into what a run merges on its own, what an operator is asked and what is only
//! counted.

use std::collections::{HashMap, HashSet};

use super::ambiguity::AmbiguousName;
use super::candidate::RoomCandidate;
use super::plan::{RejectedPairs, plan_rooms};
use super::proposal::{RoomClass, RoomProposal, RoomSignal};

/// The score at which a pair needs no operator.
const DECIDED: f64 = 0.95;

/// What a run may do with the proposals.
#[derive(Clone, Debug, Default)]
pub struct RoomPolicy {
    /// Proposals at or above this score are merged; `None` merges nothing.
    pub auto_apply: Option<f64>,
    /// Classes an operator decides whatever they score.
    pub hold: Vec<RoomClass>,
    pub rejected: RejectedPairs,
}

/// What a page of rooms comes to. The caller writes [`merge_rows`](Self::merge_rows), runs the
/// merges, and writes [`review_rows`](Self::review_rows) with the survivors.
#[derive(Debug, Default)]
pub struct RoomDecision<'a> {
    pub tally: RoomTally,
    /// Every proposal and what becomes of it, one hotel after the other.
    pub proposals: Vec<(RoomProposal<'a>, Fate)>,
    ambiguous: Vec<AmbiguousName<'a>>,
}

/// What becomes of a proposal. Each goes one way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// The run merges it.
    Merge,
    /// It is beyond doubt, but this run merges none like it. It is counted and not written: it is no
    /// operator's question, and a run that merges nothing would fill the queue with such pairs.
    Count,
    /// An operator decides.
    Review,
    /// Two rooms of one supplier, and not beyond doubt. An operator is only asked about rooms of
    /// different suppliers.
    Drop,
}

/// How many of each a page held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoomTally {
    /// Proposals, by the pass that made them.
    pub exact_name: usize,
    pub room_code: usize,
    pub base_name: usize,
    pub similar_name: usize,
    /// Those of the proposals above that have a close rival.
    pub contested: usize,
    /// Those of a class the policy holds.
    pub held: usize,
    /// Base names left alone because a supplier holds them in rooms it may not fold.
    pub base_blocked: usize,
    pub ambiguous: usize,
    /// The rooms suppliers hold under an ambiguous name beyond their first.
    pub duplicates: usize,
    /// Those of the fate [`Fate::Count`].
    pub would_merge: usize,
}

/// A proposal as it is stored for an operator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProposalRow<'r> {
    pub id_a: &'r str,
    pub id_b: &'r str,
    pub score: f64,
    pub signals: &'r [RoomSignal],
}

impl<'a> RoomDecision<'a> {
    pub fn new(candidates: &'a [RoomCandidate<'a>], policy: &RoomPolicy) -> Self {
        let mut decision = Self::default();
        for plan in plan_rooms(candidates, &policy.rejected) {
            decision.tally.base_blocked += plan.base_blocked;
            decision.tally.ambiguous += plan.ambiguous.len();
            decision.tally.duplicates += plan.ambiguous.iter().map(AmbiguousName::duplicates).sum::<usize>();
            decision.ambiguous.extend(plan.ambiguous);
            for proposal in plan.proposals {
                let fate = decision.tally.count(&proposal, policy);
                decision.proposals.push((proposal, fate));
            }
        }
        decision
    }

    /// The proposals with a fate. Those to merge run in this order within a hotel; the hotels are
    /// independent.
    pub fn with(&self, fate: Fate) -> impl Iterator<Item = &RoomProposal<'a>> {
        let with_it = self.proposals.iter().filter(move |(_, its)| *its == fate);
        with_it.map(|(proposal, _)| proposal)
    }

    /// The rows of the pairs about to be merged.
    pub fn merge_rows(&self) -> Vec<ProposalRow<'_>> {
        distinct(self.with(Fate::Merge).map(ProposalRow::of))
    }

    /// The rows for an operator, about the rooms as the merges left them. A row that names an
    /// absorbed room would be void before anyone saw it.
    ///
    /// The proposals come before the ambiguous names, so where both are about one pair the
    /// proposal's score and signals stay.
    pub fn review_rows<'r>(&'r self, survivors: &'r Survivors) -> Vec<ProposalRow<'r>> {
        let ambiguous = self
            .ambiguous
            .iter()
            .filter_map(AmbiguousName::decidable_pair)
            .map(|(id_a, id_b)| ProposalRow {
                id_a,
                id_b,
                score: 0.0,
                signals: &[RoomSignal::Ambiguous, RoomSignal::AmbiguousDuplicate],
            });
        let rows = self.with(Fate::Review).map(ProposalRow::of).chain(ambiguous);
        distinct(rows.filter_map(|row| {
            let (id_a, id_b) = survivors.pair(row.id_a, row.id_b)?;
            Some(ProposalRow {
                id_a: id_a.min(id_b),
                id_b: id_a.max(id_b),
                ..row
            })
        }))
    }
}

impl RoomTally {
    fn count(&mut self, proposal: &RoomProposal, policy: &RoomPolicy) -> Fate {
        *match proposal.class {
            RoomClass::ExactName => &mut self.exact_name,
            RoomClass::RoomCode => &mut self.room_code,
            RoomClass::BaseName => &mut self.base_name,
            RoomClass::SimilarName => &mut self.similar_name,
        } += 1;
        let held = policy.hold.contains(&proposal.class);
        self.held += usize::from(held);
        self.contested += usize::from(proposal.is_contested());

        let open = held || proposal.is_contested();
        if !open && policy.auto_apply.is_some_and(|threshold| proposal.score >= threshold) {
            Fate::Merge
        } else if !open && proposal.score >= DECIDED {
            self.would_merge += 1;
            Fate::Count
        } else if proposal.same_supplier {
            Fate::Drop
        } else {
            Fate::Review
        }
    }
}

impl<'r> ProposalRow<'r> {
    fn of(proposal: &'r RoomProposal) -> Self {
        Self {
            id_a: proposal.id_a,
            id_b: proposal.id_b,
            score: proposal.score,
            signals: &proposal.signals,
        }
    }
}

/// The first row of each pair: one insert must not touch a row twice. A room can have several
/// names, so two of them can lead to one pair.
fn distinct<'r>(rows: impl Iterator<Item = ProposalRow<'r>>) -> Vec<ProposalRow<'r>> {
    let mut seen = HashSet::new();
    rows.filter(|row| seen.insert((row.id_a, row.id_b))).collect()
}

/// The room that each room a merge absorbed is now part of.
#[derive(Clone, Debug, Default)]
pub struct Survivors(HashMap<String, String>);

impl Survivors {
    pub fn absorbed(&mut self, room: &str, by: &str) {
        if room != by {
            self.0.insert(room.to_owned(), by.to_owned());
        }
    }

    /// The rooms a proposal is about now; `None` when they became one.
    pub fn pair<'s>(&'s self, a: &'s str, b: &'s str) -> Option<(&'s str, &'s str)> {
        let (a, b) = (self.resolve(a), self.resolve(b));
        (a != b).then_some((a, b))
    }

    fn resolve<'s>(&'s self, mut id: &'s str) -> &'s str {
        // Bounded, because a store that reports two rooms absorbing each other must not hang a run.
        for _ in 0..self.0.len() {
            match self.0.get(id) {
                Some(next) => id = next,
                None => break,
            }
        }
        id
    }
}

impl Extend<Survivors> for Survivors {
    fn extend<T: IntoIterator<Item = Survivors>>(&mut self, others: T) {
        others.into_iter().for_each(|other| self.0.extend(other.0));
    }
}

#[cfg(test)]
mod tests {
    use super::super::candidate::{RoomRow, candidates};
    use super::*;

    fn rows(rooms: &[(&str, &str, &str)]) -> Vec<RoomRow> {
        let row = |&(supplier, id, name): &(&str, &str, &str)| RoomRow {
            canonical_hotel_id: "H".into(),
            canonical_room_id: id.into(),
            supplier_code: supplier.into(),
            name: name.into(),
            ..Default::default()
        };
        rooms.iter().map(row).collect()
    }

    fn ids<'r>(rows: &[ProposalRow<'r>]) -> Vec<(&'r str, &'r str)> {
        rows.iter().map(|row| (row.id_a, row.id_b)).collect()
    }

    #[test]
    fn a_decided_pair_is_merged_or_counted_but_never_reviewed() {
        let rows = rows(&[("expedia", "1", "Deluxe Room"), ("juniper", "2", "Deluxe Room")]);
        let candidates = candidates(&rows);
        let off = RoomDecision::new(&candidates, &RoomPolicy::default());
        assert_eq!((off.proposals[0].1, off.tally.would_merge), (Fate::Count, 1));
        assert_eq!(off.review_rows(&Survivors::default()), []);
        let on = RoomDecision::new(
            &candidates,
            &RoomPolicy {
                auto_apply: Some(0.95),
                ..Default::default()
            },
        );
        assert_eq!(ids(&on.merge_rows()), [("1", "2")]);
    }

    #[test]
    fn a_held_class_is_left_to_an_operator() {
        let rows = rows(&[("expedia", "1", "Deluxe Room"), ("juniper", "2", "Deluxe Room")]);
        let candidates = candidates(&rows);
        let policy = RoomPolicy {
            auto_apply: Some(0.95),
            hold: vec![RoomClass::ExactName],
            ..Default::default()
        };
        let decision = RoomDecision::new(&candidates, &policy);
        assert_eq!((decision.proposals[0].1, decision.tally.held), (Fate::Review, 1));
        assert_eq!(ids(&decision.review_rows(&Survivors::default())), [("1", "2")]);
    }

    #[test]
    fn review_rows_name_the_survivors() {
        let rows = rows(&[
            ("expedia", "1", "Deluxe"),
            ("expedia", "2", "Deluxe"),
            ("juniper", "3", "Deluxe"),
        ]);
        let candidates = candidates(&rows);
        let decision = RoomDecision::new(&candidates, &RoomPolicy::default());
        let mut survivors = Survivors::default();
        survivors.absorbed("1", "9");
        assert_eq!(ids(&decision.review_rows(&survivors)), [("3", "9")]);
        survivors.absorbed("9", "3");
        assert_eq!(decision.review_rows(&survivors), []);
    }
}
