//! What the names of one page tell about their words.

use std::collections::HashSet;

use super::name::Name;
use super::rarity::Rarity;
use crate::text::normalize_name;

/// The words one page of candidates uses, both sides of it: how rare each is, and which name a
/// place.
///
/// It is filled while the page is read, so that nobody has to hold all the candidates at once.
#[derive(Clone, Debug, Default)]
pub struct Vocabulary {
    pub(super) rarity: Rarity,
    places: HashSet<String>,
}

impl Vocabulary {
    /// Takes in a candidate: a source once, and a counterpart once for every source it is offered to.
    /// A word that only the other supplier uses would otherwise count as unseen and weigh the most.
    ///
    /// Place words come from the cities, never from hotel names or sights: "Sultan" and "Marina"
    /// are parts of hotel names, and a hotel cannot be identified by a word that is suppressed.
    pub fn add(&mut self, name: &str, city: &str) {
        if !name.is_empty() {
            self.rarity.add(name);
        }
        let city = normalize_name(city);
        // One or two letters are too ambiguous for a place. The length is counted in bytes, as Go
        // does, so a two-letter Arabic word stays.
        for word in city.split_ascii_whitespace().filter(|word| word.len() > 2) {
            if !self.places.contains(word) {
                self.places.insert(word.to_owned());
            }
        }
    }

    /// How well two names agree, from 0 to 1: the words that they share, each by how rare it is, or
    /// their characters where these say more.
    ///
    /// The scorer starts from the same number, and then also reads the names as Arabic ones.
    pub fn agreement(&self, a: &Name, b: &Name) -> f64 {
        let conflict = self.rarity.conflict(&a.words, &b.words);
        self.rarity
            .similarity(&a.words, &b.words, conflict, a.squashed.similarity(&b.squashed))
    }

    /// Whether a word names a location. Every hotel nearby shares it, so it identifies none.
    pub(super) fn is_place(&self, word: &str) -> bool {
        self.places.contains(word)
    }
}
