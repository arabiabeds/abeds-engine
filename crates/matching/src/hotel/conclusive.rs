//! Pairs settled by evidence rather than by similarity: a distinctive word both names carry, at one
//! door, contradicted by nothing.
//!
//! It exists for marketing text such as "+16 Adult Only" or "- All Inclusive", which holds an
//! obvious pair down in the blend.

use super::neighbourhood::Rivals;
use super::pair::Pair;
use super::vocabulary::Vocabulary;

/// The part of the highest weight at which a word is rare.
const RARE: f64 = 0.50;
/// Two records this close describe one building: two sources place one door some tens of metres
/// apart.
const TOUCHING_M: f64 = 150.0;
/// The rest of the name must agree too: "Hilton Garden Inn Ankara - Gimat" is not "Gimat Otel".
const NAME_MIN: f64 = 0.55;
/// How much of the source's name, places aside, the counterpart must explain.
const COVERAGE_MIN: f64 = 0.55;
/// How much contradicting rare weight still leaves a pair settled. The floors at 0.95 share it, so
/// that the two never disagree about what a contradiction is.
pub(super) const CONFLICT_CEILING: f64 = 0.25;

impl Vocabulary {
    /// Whether the evidence settles the pair. Every condition is needed:
    ///
    /// - the records are at one door and no property type disagrees;
    /// - the names share a rare word that is no place;
    /// - no neighbour carries it. "Ciumbuleuit" and "KLCC" are a district and a landmark, which a
    ///   list of city names does not hold; a second hotel with the word gives them away;
    /// - the rare words hardly contradict. This reads the conflict itself, because the name score
    ///   leaves it out when the characters decide;
    /// - the rest of the names agrees, and explains most of the source's.
    pub(super) fn settles(&self, pair: &Pair, distance: f64, rivals: &Rivals) -> bool {
        if distance > TOUCHING_M || !pair.same_type {
            return false;
        }
        let shared = self.shared_rare_words(pair);
        !shared.is_empty()
            && !rivals.carry_any(&shared)
            && pair.conflict < CONFLICT_CEILING
            && pair.name >= NAME_MIN
            && self.coverage(pair) >= COVERAGE_MIN
    }

    /// The rare words both names carry that do not name a place.
    fn shared_rare_words<'p>(&self, pair: &Pair<'p>) -> Vec<&'p String> {
        let rare = RARE * self.rarity.max();
        let words = pair.a.name.words.iter().filter(|word| {
            !self.is_place(word) && self.rarity.weight(word) >= rare && pair.b.name.words.contains(word)
        });
        words.collect()
    }

    /// How much of the source's name the counterpart explains. Places are left out: two records of
    /// one hotel routinely disagree about the town, as "Celep Otel Foca" and "Celep Hotel" do.
    /// Words only the counterpart has cost nothing.
    fn coverage(&self, pair: &Pair) -> f64 {
        let (mut all, mut shared) = (0.0, 0.0);
        for word in pair.a.name.words.iter().filter(|word| !self.is_place(word)) {
            let weight = self.rarity.weight(word);
            all += weight;
            if pair.b.name.words.contains(word) {
                shared += weight;
            }
        }
        if all > 0.0 { shared / all } else { 0.0 }
    }
}
