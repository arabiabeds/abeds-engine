//! Reads a room name into what it says about the product.

use super::words::{capacity, expand, is_class, is_common, is_common_view, is_frequent, names_a_wing};
use crate::text::{lowercase, words};

/// One room as a supplier lists it.
#[derive(Clone, Debug, Default)]
pub struct ListedRoom {
    pub name: String,
    /// The most adults it takes; 0 when not stated.
    pub max_occupancy: u32,
    /// 0 when not stated.
    pub area_sq_m: f64,
}

/// One product of a room list: what a room name says, and the supplier's own figures.
#[derive(Clone, Debug)]
pub struct RoomKey {
    pub(super) facets: Facets,
    pub(super) max_occupancy: u32,
    pub(super) area_sq_m: f64,
}

/// What a room name says. Lists are sorted; 0 is not stated.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Facets {
    /// room, suite, studio, apartment, villa ...
    pub kind: &'static str,
    pub classes: Vec<String>,
    pub bedrooms: u8,
    pub capacity: u8,
    pub views: Vec<String>,
    /// Named towers, wings and buildings.
    pub wings: Vec<String>,
    /// What is left once the common room vocabulary is taken away.
    pub words: Vec<String>,
}

/// The distinct products of a room list. A name that describes no room is left out.
///
/// Rooms that read alike are one product, or a supplier that lists a room once per seller would
/// seem to have a long list. The first occupancy and the first size stated for it count.
pub fn parse_rooms(rooms: &[ListedRoom]) -> Vec<RoomKey> {
    let mut keys: Vec<RoomKey> = Vec::new();
    for room in rooms {
        let Some(facets) = Facets::of(&room.name) else {
            continue;
        };
        let Some(key) = keys.iter_mut().find(|key| key.facets == facets) else {
            keys.push(RoomKey {
                facets,
                max_occupancy: room.max_occupancy,
                area_sq_m: room.area_sq_m,
            });
            continue;
        };
        if key.max_occupancy == 0 {
            key.max_occupancy = room.max_occupancy;
        }
        if key.area_sq_m == 0.0 {
            key.area_sq_m = room.area_sq_m;
        }
    }
    keys
}

/// Names that promise a room without describing one.
const NO_ROOM: &[&str] = &[
    "assigned on arrival",
    "run of house",
    "room at arrival",
    "roh",
    "best available",
    "mystery",
];

/// Checked in this order: a "Junior Suite Room" is a suite.
const KINDS: &[(&str, &str)] = &[
    ("penthouse", "penthouse"),
    ("villa", "villa"),
    ("chalet", "chalet"),
    ("bungalow", "bungalow"),
    ("cottage", "cottage"),
    ("cabin", "cabin"),
    ("tent", "tent"),
    ("caravan", "caravan"),
    ("house", "house"),
    ("duplex", "apartment"),
    ("apartment", "apartment"),
    ("studio", "studio"),
    ("suite", "suite"),
    ("dormitory", "dormitory"),
    ("dorm", "dormitory"),
    ("loft", "apartment"),
];

impl Facets {
    pub(super) fn of(name: &str) -> Option<Self> {
        let lower = lowercase(name);
        if NO_ROOM.iter().any(|phrase| lower.contains(phrase)) {
            return None;
        }
        let mut tokens = Tokens::of(name);
        if tokens.words.is_empty() {
            return None;
        }
        // Every facet marks the words it reads. The distinctive words are those no facet read, so
        // they come last.
        let facets = Self {
            kind: tokens.kind(),
            views: sorted(tokens.views()),
            wings: sorted(tokens.wings()),
            bedrooms: tokens.bedrooms(),
            classes: sorted(tokens.classes()),
            capacity: tokens.capacity(),
            words: Vec::new(),
        };
        Some(Self {
            words: sorted(tokens.distinctive()),
            ..facets
        })
    }
}

/// The words of a name, and which of them a facet has read.
struct Tokens {
    words: Vec<String>,
    read: Vec<bool>,
}

impl Tokens {
    /// The words with a glued number split off, "bed room" made one word and shorthand written out.
    fn of(name: &str) -> Self {
        let split: Vec<String> = words(name)
            .iter()
            .flat_map(|word| split_number(word))
            .map(str::to_owned)
            .collect();
        let mut words: Vec<String> = Vec::with_capacity(split.len());
        let mut split = split.into_iter().peekable();
        while let Some(mut word) = split.next() {
            if word == "bed" && split.next_if(|next| next == "room").is_some() {
                word.push_str("room");
            }
            match expand(&word) {
                Some(full) => words.extend(full.iter().map(|word| word.to_string())),
                None => words.push(word),
            }
        }
        Self {
            read: vec![false; words.len()],
            words,
        }
    }

    fn kind(&mut self) -> &'static str {
        for (word, kind) in KINDS {
            if let Some(at) = self.words.iter().position(|w| w == word) {
                self.read[at] = true;
                return kind;
            }
        }
        "room"
    }

    /// `<subject> [modifier] view`. A word for the Haram or the Prophet's Mosque counts anywhere:
    /// a "Haram Suite" faces it.
    fn views(&mut self) -> Vec<String> {
        let mut views = Vec::new();
        for at in 0..self.words.len() {
            match self.words[at].as_str() {
                "kaaba" => views.push("kaaba".to_owned()),
                "haram" | "masjid" | "mosque" | "nabawi" | "haramain" => views.push("haram".to_owned()),
                "seaview" => views.push("sea".to_owned()),
                "cityview" => views.push("city".to_owned()),
                "view" | "views" => views.extend(self.view_before(at)),
                _ => continue,
            }
            self.read[at] = true;
        }
        views
    }

    /// The subject of the "view" at `view`, at most three words back. A number or a class in front
    /// of it names none: "Deluxe View".
    fn view_before(&mut self, view: usize) -> Option<String> {
        for at in (view.saturating_sub(3)..view).rev() {
            let word = self.words[at].as_str();
            let modifier = matches!(
                word,
                "partial" | "partially" | "side" | "full" | "panoramic" | "direct" | "front" | "limited"
            ) || matches!(word, "with" | "and" | "or");
            if modifier {
                self.read[at] = true;
                continue;
            }
            if is_number(word) || is_class(word) {
                return None;
            }
            let subject = if matches!(word, "ocean" | "beach") { "sea" } else { word }.to_owned();
            self.read[at] = true;
            return Some(subject);
        }
        None
    }

    /// `<name> tower`: the name is the wing. A common word is none, unless it is one that wings are
    /// named by.
    fn wings(&mut self) -> Vec<String> {
        let mut wings = Vec::new();
        for at in 0..self.words.len() {
            if !matches!(self.words[at].as_str(), "tower" | "wing" | "building" | "block") {
                continue;
            }
            self.read[at] = true;
            let Some(before) = at.checked_sub(1) else {
                continue;
            };
            let name = &self.words[before];
            if !is_common(name) || names_a_wing(name) {
                wings.push(name.clone());
                self.read[before] = true;
            }
        }
        wings
    }

    /// The number beside the word "bedroom", 1 when there is none, and 0 for a name without the
    /// word.
    fn bedrooms(&mut self) -> u8 {
        let Some(at) = self.words.iter().position(|word| word == "bedroom") else {
            return 0;
        };
        self.read[at] = true;
        for beside in [at.checked_sub(1), at.checked_add(1)].into_iter().flatten() {
            let count = self.words.get(beside).and_then(|word| word.parse().ok());
            if let Some(count @ 1..10) = count {
                self.read[beside] = true;
                return count;
            }
        }
        1
    }

    fn classes(&mut self) -> Vec<String> {
        let mut classes = Vec::new();
        for (word, read) in self.words.iter().zip(&mut self.read) {
            if is_class(word) {
                classes.push(word.clone());
                *read = true;
            }
        }
        classes
    }

    /// The one capacity the name states. "Single bed" is a bed, and "Double Room Single Use" states
    /// two.
    fn capacity(&mut self) -> u8 {
        let mut stated = Vec::new();
        for at in 0..self.words.len() {
            let word = self.words[at].as_str();
            let is_bed = word == "single" && self.words.get(at + 1).is_some_and(|next| next == "bed");
            if let Some(capacity) = capacity(word).filter(|_| !is_bed) {
                stated.push(capacity);
                self.read[at] = true;
            }
        }
        stated.dedup();
        if let [capacity] = stated[..] { capacity } else { 0 }
    }

    fn distinctive(self) -> Vec<String> {
        let unread = self.words.into_iter().zip(self.read).filter(|(_, read)| !read);
        unread
            .map(|(word, _)| word)
            .filter(|word| is_distinctive(word))
            .collect()
    }
}

/// Whether a word no facet read can tell one building from another. The length is in bytes, as Go
/// counts it.
fn is_distinctive(word: &str) -> bool {
    word.len() >= 4
        && !is_common(word)
        && !names_a_wing(word)
        && !is_common_view(word)
        && !is_frequent(word)
        && !word.contains(|c: char| c.is_ascii_digit())
}

/// Digits that overflow are a word, as they are in Go.
fn is_number(word: &str) -> bool {
    word.parse::<i64>().is_ok()
}

/// "2bedroom" is two words. "35m2" is a size and stays one.
fn split_number(word: &str) -> impl Iterator<Item = &str> {
    let (number, rest) = word.split_at(word.bytes().take_while(u8::is_ascii_digit).count());
    let whole = number.is_empty() || rest.starts_with("m2") || rest.starts_with("sq");
    let parts = if whole { [word, ""] } else { [number, rest] };
    parts.into_iter().filter(|part| !part.is_empty())
}

fn sorted(mut words: Vec<String>) -> Vec<String> {
    words.sort_unstable();
    words.dedup();
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facets(name: &str) -> Facets {
        Facets::of(name).unwrap()
    }

    #[test]
    fn a_name_is_read_into_facets() {
        let room = facets("DLX Triple Room, Partial Haram View - Hajar Tower");
        assert_eq!((room.kind, room.capacity), ("room", 3));
        assert_eq!(
            (room.classes, room.views, room.wings),
            (vec!["deluxe".into()], vec!["haram".into()], vec!["hajar".into()])
        );
        assert!(room.words.is_empty());
    }

    #[test]
    fn bedrooms_are_counted_however_they_are_written() {
        for name in ["2bedroom apt", "Two Bed Room Apartment", "Apartment, bedroom 2"] {
            let room = facets(name);
            assert_eq!((room.kind, room.bedrooms), ("apartment", 2), "{name}");
        }
    }

    #[test]
    fn two_capacities_state_none() {
        assert_eq!(facets("Double Room Single Use").capacity, 0);
        assert_eq!(facets("Double or Twin Room").capacity, 2);
        assert_eq!(facets("Room with Single Bed").capacity, 0);
    }

    #[test]
    fn a_name_that_describes_no_room_is_left_out() {
        let rooms = ["Run of House", "--", "Deluxe Room", "Room, Deluxe"].map(|name| ListedRoom {
            name: name.into(),
            max_occupancy: 0,
            area_sq_m: 30.0,
        });
        assert_eq!(parse_rooms(&rooms).len(), 1);
    }
}
