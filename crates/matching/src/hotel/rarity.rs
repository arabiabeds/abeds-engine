//! What two names are worth by their words, each weighed by how rare it is.
//!
//! With one vote per word "Gulplaj Otel" and "Gulplaj Hotel" are half different. Weighed by rarity
//! they are one name, because thousands of hotels are called "Hotel" and one is called "Gulplaj".

use std::collections::{HashMap, HashSet};

use crate::math::ln;
use crate::text::normalize_name;

/// How much evidence a word carries: the inverse document frequency of the page's own names, so
/// "hotel" says little and "gulplaj" nearly everything.
#[derive(Clone, Debug, Default)]
pub(super) struct Rarity {
    names: usize,
    /// How many of the names hold a word.
    frequency: HashMap<String, usize>,
}

impl Rarity {
    /// Counts a name for each of its words; a word repeated within it counts once.
    ///
    /// The names are those the pairs are drawn from. In a worldwide list the place words of one
    /// country look rare, although every hotel of a page there carries them.
    pub(super) fn add(&mut self, name: &str) {
        self.names += 1;
        let name = normalize_name(name);
        for word in name.split_ascii_whitespace().collect::<HashSet<_>>() {
            match self.frequency.get_mut(word) {
                Some(names) => *names += 1,
                None => {
                    self.frequency.insert(word.to_owned(), 1);
                }
            }
        }
    }

    /// A word no name holds has the highest weight, not 0: it is the most distinctive kind.
    pub(super) fn weight(&self, word: &str) -> f64 {
        self.weight_in(self.frequency.get(word).copied().unwrap_or_default())
    }

    /// The highest weight there is. Thresholds are parts of it, so that they mean the same for a
    /// page of ten names and one of ten thousand.
    pub(super) fn max(&self) -> f64 {
        self.weight_in(0)
    }

    /// The weight of a word that this many names hold. With no name at all it still weighs something.
    fn weight_in(&self, names: usize) -> f64 {
        ln((self.names.max(1) + 1) as f64 / (names + 1) as f64)
    }

    /// The similarity of two names: the better of the overlap of their words, discounted by
    /// `conflict`, and the similarity of their characters. The words are blind to where a name
    /// breaks ("Vitabella", "Vita Bella"), the characters are not.
    ///
    /// When the characters win the conflict is not in the result, so a guard reads
    /// [`conflict`](Self::conflict) itself.
    pub(super) fn similarity(&self, a: &[String], b: &[String], conflict: f64, characters: f64) -> f64 {
        let words = self.overlap(a, b) * (1.0 - 0.75 * conflict);
        words.max(0.0).max(characters)
    }

    /// The weight both names share, as a part of each. What `a` says matters more: explaining the
    /// other side's marketing text identifies nothing.
    fn overlap(&self, a: &[String], b: &[String]) -> f64 {
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        let (mut shared, mut all_a, mut all_b) = (0.0, 0.0, 0.0);
        for word in a {
            let weight = self.weight(word);
            all_a += weight;
            if b.contains(word) {
                shared += weight;
            }
        }
        for word in b {
            all_b += self.weight(word);
        }
        let part = |all: f64| if all > 0.0 { shared / all } else { 0.0 };
        0.72 * part(all_a) + 0.28 * part(all_b)
    }

    /// Evidence that two names are different hotels: a rare word on each side the other lacks.
    /// On one side alone it is usually a longer title.
    ///
    /// The overlap cannot tell "Crystal Waterworld" from "Crystal Paraiso", which share the rare
    /// word. 0 is no conflict and 1 the most; what both sides hold against each other weighs 1.6,
    /// what either side holds 0.35.
    pub(super) fn conflict(&self, a: &[String], b: &[String]) -> f64 {
        let rare = 0.55 * self.max();
        let mut all = 0.0;
        let mut rare_only_in = |words: &[String], other: &[String]| {
            let mut sum = 0.0;
            for word in words {
                let weight = self.weight(word);
                all += weight;
                if !other.contains(word) && weight >= rare {
                    sum += weight;
                }
            }
            sum
        };
        let only_a = rare_only_in(a, b);
        let only_b = rare_only_in(b, a);
        if all <= 0.0 {
            return 0.0;
        }
        let both = only_a.min(only_b) / all;
        let either = (only_a + only_b) / all;
        (1.6 * both + 0.35 * either).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(name: &str) -> Vec<String> {
        name.split(' ').map(str::to_owned).collect()
    }

    fn rarity(names: &[&str]) -> Rarity {
        let mut rarity = Rarity::default();
        names.iter().for_each(|name| rarity.add(name));
        rarity
    }

    #[test]
    fn a_common_word_weighs_less_than_a_rare_one() {
        let rarity = rarity(&["Gulplaj Hotel", "Sea Hotel", "Grand Hotel Hotel"]);
        assert_eq!(rarity.weight("hotel"), 0.0);
        assert!(rarity.weight("gulplaj") < rarity.weight("unseen"));
        assert!(Rarity::default().weight("anything") > 0.0);
    }

    #[test]
    fn rare_words_on_both_sides_conflict() {
        let rarity = rarity(&["Crystal Waterworld", "Crystal Paraiso", "Crystal", "Sea", "Sun"]);
        let conflict = |a, b| rarity.conflict(&words(a), &words(b));
        assert!(conflict("crystal waterworld", "crystal paraiso") > 0.5);
        assert!(conflict("crystal", "crystal paraiso") < 0.25);
        assert_eq!(conflict("crystal", "crystal"), 0.0);
    }
}
