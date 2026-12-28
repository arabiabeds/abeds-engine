//! The names an operator has to sort out, because a supplier gives one to several rooms.

use std::collections::{BTreeMap, BTreeSet};

use super::candidate::RoomCandidate;
use super::plan::{RejectedPairs, plan_rooms};

/// A name that a supplier holds in two rooms of a hotel, so that nothing says which one another
/// supplier means.
#[derive(Clone, Debug)]
pub struct AmbiguousName<'a> {
    pub hotel_id: &'a str,
    /// The canonical rooms with this name, in id order.
    pub rooms: Vec<AmbiguousRoom<'a>>,
}

/// One of the rooms behind an ambiguous name.
#[derive(Clone, Debug)]
pub struct AmbiguousRoom<'a> {
    pub candidate: &'a RoomCandidate<'a>,
    /// Every supplier the canonical room holds.
    pub suppliers: BTreeSet<&'a str>,
}

/// The ambiguous names of the candidates, by hotel and name. Pairs an operator rejected are not
/// taken into account.
pub fn detect_ambiguous_rooms<'a>(candidates: &'a [RoomCandidate<'a>]) -> Vec<AmbiguousName<'a>> {
    let plans = plan_rooms(candidates, &RejectedPairs::default());
    plans.into_iter().flat_map(|plan| plan.ambiguous).collect()
}

impl<'a> AmbiguousName<'a> {
    pub fn name(&self) -> &'a str {
        &self.rooms[0].candidate.normalized_name
    }

    /// How many of the rooms each supplier holds.
    pub fn supplier_counts(&self) -> BTreeMap<&'a str, usize> {
        let mut counts = BTreeMap::new();
        for supplier in self.rooms.iter().flat_map(|room| &room.suppliers) {
            *counts.entry(*supplier).or_default() += 1;
        }
        counts
    }

    /// The rooms suppliers hold beyond their first.
    pub fn duplicates(&self) -> usize {
        self.supplier_counts().values().map(|count| count - 1).sum()
    }

    /// Two of the rooms an operator can decide on: rooms with a common supplier cannot be merged,
    /// so such a pair could only be rejected.
    pub(super) fn decidable_pair(&self) -> Option<(&'a str, &'a str)> {
        let (first, others) = self.rooms.split_first()?;
        let second = others
            .iter()
            .find(|room| room.suppliers.is_disjoint(&first.suppliers))?;
        let (a, b) = (first.candidate.room_id(), second.candidate.room_id());
        Some((a.min(b), a.max(b)))
    }
}
