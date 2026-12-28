//! The rooms that one supplier lists several times in one hotel of its own.
//!
//! Juniper passes on what many sellers offer, and each of them numbers the rooms of a hotel anew: one hotel has a thousand
//! rooms called "Deluxe". HyperGuest writes a room down once for every board. All of these become one room before the rooms
//! of several suppliers are compared, because there a name that a supplier holds twice does not say which room it means.
//!
//! Every function takes the rooms of one hotel of one supplier.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::base_name::base_name;
use super::candidate::RoomCandidate;
use super::features::Features;
use super::proposal::{RoomClass, RoomProposal, RoomSignal};
use super::similar::{MISMATCH_PENALTY, SIMILARITY_FLOOR};

/// Rooms that are one: always two or more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomGroup<'a> {
    /// What they are all called, without the board where that is all that differs.
    pub name: String,
    pub room_ids: Vec<&'a str>,
}

/// The rooms that have one name.
pub fn same_names<'a>(candidates: &'a [RoomCandidate<'a>]) -> Vec<RoomGroup<'a>> {
    groups(rooms_by_name(candidates).into_iter().map(|(name, rooms)| {
        let rooms = rooms.iter().map(|room| room.room_id());
        (name.to_owned(), rooms.collect())
    }))
}

/// The rooms whose names differ only by the board: "Deluxe Room", "Deluxe Room - FIT BB" and "Deluxe Room Only".
///
/// A supplier that calls two rooms by one of these names means two rooms. Which of them the others are nobody knows, so
/// all of them stay apart.
pub fn board_variants<'a>(candidates: &'a [RoomCandidate<'a>]) -> Vec<RoomGroup<'a>> {
    let mut bases: BTreeMap<String, Vec<BTreeSet<&str>>> = BTreeMap::new();
    for (name, rooms) in rooms_by_name(candidates) {
        let rooms = rooms.iter().map(|room| room.room_id());
        bases.entry(base_name(name)).or_default().push(rooms.collect());
    }
    bases.retain(|base, names| !base.is_empty() && names.iter().all(|rooms| rooms.len() == 1));
    let rooms = bases
        .into_iter()
        .map(|(base, names)| (base, names.into_iter().flatten().collect()));
    groups(rooms)
}

/// The pairs of rooms with nearly the same name, the best one first. No room is in two of them.
///
/// Of the rooms with one name the first one stands for all: they have become one by the time that the pair is merged.
pub fn similar_names<'a>(candidates: &'a [RoomCandidate<'a>]) -> Vec<RoomProposal<'a>> {
    let rooms: Vec<(&RoomCandidate, Features)> = rooms_by_name(candidates)
        .into_iter()
        .filter_map(|(name, rooms)| {
            let first = rooms.into_iter().min_by_key(|room| room.room_id())?;
            Some((first, Features::new(&first.row.name, name)))
        })
        .collect();
    let mut pairs = Vec::new();
    for (at, a) in rooms.iter().enumerate() {
        pairs.extend(rooms[at + 1..].iter().filter_map(|b| similar_pair(a, b)));
    }
    pairs.sort_by(|x, y| {
        let ids = |pair: &RoomProposal<'a>| (pair.id_a, pair.id_b);
        y.score.total_cmp(&x.score).then_with(|| ids(x).cmp(&ids(y)))
    });
    let mut taken = HashSet::new();
    pairs.retain(|pair| {
        let is_free = !taken.contains(pair.id_a) && !taken.contains(pair.id_b);
        if is_free {
            taken.extend([pair.id_a, pair.id_b]);
        }
        is_free
    });
    pairs
}

/// `None` for one room with two names, and for two names that state different products or are not alike enough.
fn similar_pair<'a>(
    (a, features_a): &(&'a RoomCandidate<'a>, Features),
    (b, features_b): &(&'a RoomCandidate<'a>, Features),
) -> Option<RoomProposal<'a>> {
    let similarity = features_a.text.similarity(&features_b.text);
    if similarity < SIMILARITY_FLOOR || a.room_id() == b.room_id() || features_a.facets.conflict(&features_b.facets) {
        return None;
    }
    let mismatches = features_a.mismatches_at_one_supplier(features_b);
    let score = similarity - MISMATCH_PENALTY * mismatches.len() as f64;
    if score < SIMILARITY_FLOOR {
        return None;
    }
    let mut signals = vec![RoomSignal::OneSupplier, RoomSignal::Pass(RoomClass::SimilarName)];
    signals.extend(features_a.facets.agreements(&features_b.facets));
    signals.extend(mismatches);
    let hotel_id = &a.row.canonical_hotel_id;
    Some(RoomProposal {
        same_supplier: true,
        ..RoomProposal::new(hotel_id, RoomClass::SimilarName, a, b, score, signals)
    })
}

/// The rooms by their name, without those that have none.
fn rooms_by_name<'a>(candidates: &'a [RoomCandidate<'a>]) -> BTreeMap<&'a str, Vec<&'a RoomCandidate<'a>>> {
    let mut names: BTreeMap<&str, Vec<&RoomCandidate>> = BTreeMap::new();
    for candidate in candidates {
        if !candidate.normalized_name.is_empty() {
            names.entry(&candidate.normalized_name).or_default().push(candidate);
        }
    }
    names
}

fn groups<'a>(rooms: impl Iterator<Item = (String, BTreeSet<&'a str>)>) -> Vec<RoomGroup<'a>> {
    rooms
        .filter(|(_, rooms)| rooms.len() > 1)
        .map(|(name, rooms)| RoomGroup {
            name,
            room_ids: rooms.into_iter().collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::candidate::{RoomRow, candidates};
    use super::*;

    fn rows(rooms: &[(&str, &str)]) -> Vec<RoomRow> {
        let row = |&(id, name): &(&str, &str)| RoomRow {
            canonical_hotel_id: "H".into(),
            canonical_room_id: id.into(),
            supplier_code: "juniper".into(),
            name: name.into(),
            ..RoomRow::default()
        };
        rooms.iter().map(row).collect()
    }

    fn group<'a>(name: &str, room_ids: &[&'a str]) -> RoomGroup<'a> {
        RoomGroup {
            name: name.to_owned(),
            room_ids: room_ids.to_vec(),
        }
    }

    #[test]
    fn rooms_with_one_name_are_one_room() {
        let rows = rows(&[("3", "Deluxe"), ("1", "DELUXE"), ("2", "Suite"), ("4", ""), ("5", "")]);
        assert_eq!(same_names(&candidates(&rows)), [group("deluxe", &["1", "3"])]);
    }

    #[test]
    fn the_board_does_not_make_another_room() {
        let names = [
            ("1", "Deluxe Room"),
            ("2", "Deluxe Room - FIT BB"),
            ("3", "Deluxe Room Room Only"),
            ("4", "Suite"),
        ];
        assert_eq!(
            board_variants(&candidates(&rows(&names))),
            [group("deluxe", &["1", "2", "3"])]
        );
        // Which of the two is the one with breakfast?
        let twice = rows(&[("1", "Deluxe Room"), ("2", "Deluxe Room"), ("3", "Deluxe Room BB")]);
        assert_eq!(board_variants(&candidates(&twice)), []);
    }

    #[test]
    fn names_that_are_nearly_one_make_a_pair_unless_they_state_a_difference() {
        let rows = rows(&[
            ("1", "Superior Room with Balcony"),
            ("2", "Superior Rooms with Balcony"),
            ("3", "Superior Room with Balcony 2"),
            ("4", "Family Apartment (102)"),
            ("5", "Family Apartment (104)"),
        ]);
        let candidates = candidates(&rows);
        let pairs = similar_names(&candidates);
        let seen: Vec<_> = pairs.iter().map(|pair| (pair.id_a, pair.id_b)).collect();
        assert_eq!(seen, [("1", "2")]);
        assert!(pairs[0].same_supplier);
    }
}
