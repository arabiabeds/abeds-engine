//! How well two room lists match.

use super::parse::{Facets, RoomKey};
use super::words::{is_common_view, is_frequent};

/// The most two stated sizes of one room may differ, larger over smaller.
const AREA_RATIO_MAX: f64 = 1.5;
/// How many rooms a list must hold before something missing from it is a contradiction.
const FULL_LIST: usize = 4;

/// How many rooms the shorter list must hold for a match that settles a pair.
const STRONG_ROOMS_MIN: usize = 3;
/// The same for a match worth a review.
const WEAK_ROOMS_MIN: usize = 2;
/// The part of each list that must find a room it can be on the other side.
const COVERAGE_MIN: f64 = 0.70;

/// What two room lists say about two records being one hotel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RoomEvidence {
    /// Rooms on the shorter list.
    rooms: usize,
    /// Enough rooms of each list can be one on the other. Several may find the same room.
    covered: bool,
    /// Two rooms that can be one share a rare view, a wing or a rare word. Without this two generic
    /// lists match everywhere.
    distinctive: bool,
    /// The lists name different wings, or only one of two full lists faces the Haram.
    contradicted: bool,
}

impl RoomEvidence {
    /// An empty list is no evidence, for or against.
    pub(crate) fn of(a: &[RoomKey], b: &[RoomKey]) -> Self {
        if a.is_empty() || b.is_empty() {
            return Self::default();
        }
        let mut covered_a = 0;
        let mut covers_b = vec![false; b.len()];
        let mut distinctive = false;
        for room_a in a {
            let mut covered = false;
            for (room_b, covers) in b.iter().zip(&mut covers_b) {
                if room_a.can_be(room_b) {
                    (covered, *covers) = (true, true);
                    distinctive = distinctive || share_a_feature(&room_a.facets, &room_b.facets);
                }
            }
            covered_a += usize::from(covered);
        }
        let covered_b = covers_b.iter().filter(|covers| **covers).count();
        let part = |covered: usize, all: usize| covered as f64 / all as f64;
        Self {
            rooms: a.len().min(b.len()),
            covered: part(covered_a, a.len()) >= COVERAGE_MIN && part(covered_b, b.len()) >= COVERAGE_MIN,
            distinctive,
            contradicted: wings_differ(a, b) || only_one_faces_haram(a, b) || only_one_faces_haram(b, a),
        }
    }

    /// Enough to settle a pair when nothing else stands against it.
    pub(crate) fn is_strong(&self) -> bool {
        self.rooms >= STRONG_ROOMS_MIN && self.matches()
    }

    /// Enough for an operator to look at. A strong match is a weak one too.
    pub(crate) fn is_weak(&self) -> bool {
        self.rooms >= WEAK_ROOMS_MIN && self.matches()
    }

    fn matches(&self) -> bool {
        self.covered && self.distinctive && !self.contradicted
    }
}

impl RoomKey {
    /// Whether two rooms can be one product. What only one side states never stands against it.
    fn can_be(&self, other: &Self) -> bool {
        let (a, b) = (&self.facets, &other.facets);
        // A "Triple" is not a room the other supplier sells to two.
        let fits = |capacity: u8, occupancy: u32| occupancy == 0 || u32::from(capacity) <= occupancy;
        let (small, large) = (self.area_sq_m.min(other.area_sq_m), self.area_sq_m.max(other.area_sq_m));
        a.kind == b.kind
            && may_overlap(&a.classes, &b.classes)
            && may_equal(a.bedrooms, b.bedrooms)
            && may_equal(a.capacity, b.capacity)
            && fits(a.capacity, other.max_occupancy)
            && fits(b.capacity, self.max_occupancy)
            && (may_overlap(&a.views, &b.views) || a.faces_haram() && b.faces_haram())
            && may_overlap(&a.wings, &b.wings)
            && (small <= 0.0 || large / small <= AREA_RATIO_MAX)
    }
}

impl Facets {
    /// The Kaaba is inside the Haram: one view.
    fn faces_haram(&self) -> bool {
        self.views.iter().any(|view| is_haram(view))
    }
}

fn is_haram(view: &str) -> bool {
    matches!(view, "haram" | "kaaba")
}

fn may_equal(a: u8, b: u8) -> bool {
    a == 0 || b == 0 || a == b
}

fn may_overlap(a: &[String], b: &[String]) -> bool {
    a.is_empty() || b.is_empty() || overlap(a, b)
}

fn overlap(a: &[String], b: &[String]) -> bool {
    a.iter().any(|value| b.contains(value))
}

/// Every tower around the Haram sells a view of it, so that view is not a feature.
fn share_a_feature(a: &Facets, b: &Facets) -> bool {
    let rare = |view: &&String| !is_haram(view) && !is_common_view(view) && !is_frequent(view);
    a.views.iter().filter(rare).any(|view| b.views.contains(view))
        || overlap(&a.wings, &b.wings)
        || overlap(&a.words, &b.words)
}

/// Both lists name wings, and none in common.
fn wings_differ(a: &[RoomKey], b: &[RoomKey]) -> bool {
    let wings = |list: &[RoomKey]| {
        list.iter()
            .flat_map(|room| room.facets.wings.clone())
            .collect::<Vec<_>>()
    };
    !may_overlap(&wings(a), &wings(b))
}

/// `a` sells a Haram view; `b` is a full list that states views, and never that one.
fn only_one_faces_haram(a: &[RoomKey], b: &[RoomKey]) -> bool {
    let faces = |list: &[RoomKey]| list.iter().any(|room| room.facets.faces_haram());
    b.len() >= FULL_LIST && faces(a) && !faces(b) && b.iter().any(|room| !room.facets.views.is_empty())
}

#[cfg(test)]
mod tests {
    use super::super::parse::{ListedRoom, parse_rooms};
    use super::*;

    fn list(names: &[&str]) -> Vec<RoomKey> {
        let room = |name: &&str| ListedRoom {
            name: name.to_string(),
            ..Default::default()
        };
        parse_rooms(&names.iter().map(room).collect::<Vec<_>>())
    }

    fn evidence(a: &[&str], b: &[&str]) -> RoomEvidence {
        RoomEvidence::of(&list(a), &list(b))
    }

    #[test]
    fn equal_lists_with_a_named_tower_match() {
        let rooms = ["Deluxe Room, Hajar Tower", "Suite", "Triple Room"];
        assert!(evidence(&rooms, &rooms).is_strong());
        let two = evidence(&rooms[..2], &rooms[..2]);
        assert!(two.is_weak() && !two.is_strong());
    }

    #[test]
    fn generic_lists_prove_nothing() {
        let rooms = ["Deluxe Room, Haram View", "Suite", "Triple Room"];
        assert!(!evidence(&rooms, &rooms).is_weak());
    }

    #[test]
    fn different_towers_contradict() {
        let a = ["Room Hajar Tower", "Suite Seraglio", "Triple Room"];
        let b = ["Room Safwah Tower", "Suite Seraglio", "Triple Room"];
        assert!(!evidence(&a, &b).is_weak());
    }
}
