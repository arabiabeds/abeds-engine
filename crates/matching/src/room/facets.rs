//! The class, views and bed types a room name states, by whole words.

use super::proposal::RoomSignal;
use crate::text::words;

/// What a name says about the product. An empty list means the name does not say.
#[derive(Debug)]
pub(super) struct Facets {
    classes: Vec<&'static str>,
    views: Vec<&'static str>,
    beds: Vec<&'static str>,
}

const CLASSES: &[&str] = &[
    "standard",
    "superior",
    "deluxe",
    "executive",
    "premium",
    "premier",
    "economy",
    "budget",
    "classic",
    "junior",
    "presidential",
    "royal",
    "family",
    "accessible",
    "club",
    "luxury",
    "comfort",
];

const BEDS: &[&str] = &["king", "queen", "double", "twin", "single", "bunk", "sofabed"];

/// Views, each stated by the word in front of "view". "Pool Villa" states none, and "Sea or Garden
/// View" only the garden.
const VIEWS: &[&str] = &[
    "sea",
    "city",
    "garden",
    "pool",
    "mountain",
    "lake",
    "river",
    "park",
    "golf",
    "courtyard",
    "street",
];

impl Facets {
    pub(super) fn of(name: &str) -> Self {
        let words = words(name);
        let has = |word: &&&str| words.iter().any(|w| w == **word);
        let pair = |first: &str, second: [&str; 2]| {
            words
                .windows(2)
                .any(|pair| pair[0] == first && second.contains(&pair[1].as_str()))
        };
        let beds = |bed: &&&str| has(bed) || **bed == "sofabed" && pair("sofa", ["bed", "beds"]);
        let faces = |view: &str| pair(view, ["view", "views"]);
        let views = |view: &&&str| match **view {
            "sea" => ["sea", "ocean", "beach"].into_iter().any(faces) || has(&&"seaview") || has(&&"oceanview"),
            view => faces(view),
        };
        Self {
            classes: CLASSES.iter().filter(has).copied().collect(),
            views: VIEWS.iter().filter(views).copied().collect(),
            beds: BEDS.iter().filter(beds).copied().collect(),
        }
    }

    /// Whether the names state two different products. A choice of beds or views holds each of
    /// them: "1 King or 2 Twin" is no other room than "King". Classes have to be the same set,
    /// because "Deluxe Family" is a bigger room than "Deluxe".
    ///
    /// What one name leaves out is a habit of its supplier and conflicts with nothing.
    pub(super) fn conflict(&self, other: &Self) -> bool {
        both(&self.classes, &other.classes) && self.classes != other.classes
            || differ(&self.views, &other.views)
            || differ(&self.beds, &other.beds)
    }

    /// The facets both names state and agree on.
    pub(super) fn agreements(&self, other: &Self) -> impl Iterator<Item = RoomSignal> {
        let class = both(&self.classes, &other.classes) && self.classes == other.classes;
        let agreed = [
            (class, RoomSignal::Class),
            (overlap(&self.views, &other.views), RoomSignal::View),
            (overlap(&self.beds, &other.beds), RoomSignal::BedType),
        ];
        agreed
            .into_iter()
            .filter(|(agrees, _)| *agrees)
            .map(|(_, signal)| signal)
    }
}

fn both<T>(a: &[T], b: &[T]) -> bool {
    !a.is_empty() && !b.is_empty()
}

fn overlap<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a.iter().any(|value| b.contains(value))
}

/// Both sides state something, and nothing in common.
pub(super) fn differ<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    both(a, b) && !overlap(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conflict(a: &str, b: &str) -> bool {
        Facets::of(a).conflict(&Facets::of(b))
    }

    #[test]
    fn different_products_conflict() {
        assert!(conflict("Deluxe Family Room", "Deluxe Room"));
        assert!(conflict("Room, Sea View", "Room, City View"));
        assert!(!conflict("Room, Ocean View", "Room Seaview"));
        assert!(!conflict("Room, 1 King or 2 Twin", "King Room"));
        assert!(!conflict("Pool Villa", "Villa, Garden View"));
    }

    #[test]
    fn agreements_name_the_facet() {
        let (a, b) = (Facets::of("Deluxe Room, Sofa Bed"), Facets::of("DELUXE Sofabed"));
        assert_eq!(
            a.agreements(&b).collect::<Vec<_>>(),
            [RoomSignal::Class, RoomSignal::BedType]
        );
    }
}
