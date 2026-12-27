//! The forms of a hotel name the scorer compares, each worked out once.
//!
//! ```text
//! "Al Ayam Hotel by IHG"
//!   words     al ayam hotel by ihg    weighed by rarity
//!   core      al ayam hotel           compared for equal names
//!   squashed  alayamhotelbyihg        compared by characters
//!   fold      ayam hotel ...          the same three for Arabic names in Latin letters
//! ```

use super::brand::brand_core;
use super::fold::fold_name;
use super::property_type::PropertyType;
use crate::text::normalize_name;
use crate::trigram::Trigrams;

/// Everything the scorer reads of one name.
///
/// Whoever compares a name with many others makes it once. How well two of them agree says
/// [`Vocabulary::agreement`](super::Vocabulary::agreement).
#[derive(Debug)]
pub struct Name {
    /// The normalised name with its spaces, the scale the floors were measured on.
    pub(super) full: Trigrams,
    /// Each word once, in the order written. Weighted sums run in this order: float addition is
    /// not associative.
    pub(super) words: Vec<String>,
    /// The words sorted.
    unique: Vec<String>,
    /// The sorted words without a trailing chain name.
    pub(super) core: Vec<String>,
    /// Without spaces, because suppliers disagree about where words break: "Vitabella", "Vita
    /// Bella".
    pub(super) squashed: Trigrams,
    pub(super) property_type: Option<PropertyType>,
    /// The first word that numbers a unit: "7", "II".
    unit: Option<String>,
    /// `None` when folding changes nothing.
    fold: Option<Fold>,
}

/// The name with the ways one Arabic name is written in Latin letters folded together.
#[derive(Debug)]
struct Fold {
    unique: Vec<String>,
    core: Vec<String>,
    squashed: Trigrams,
}

impl Name {
    pub fn new(name: &str) -> Self {
        let normalized = normalize_name(name);
        let written: Vec<&str> = normalized.split_ascii_whitespace().collect();
        let core = brand_core(&written);
        Self {
            words: in_order(&written),
            unique: sorted(&written),
            core: sorted(core),
            squashed: Trigrams::new(written.concat()),
            property_type: PropertyType::of(&normalized, &written),
            unit: written.iter().find(|word| is_unit(word)).map(|word| word.to_string()),
            fold: Fold::new(&written, core),
            full: Trigrams::new(normalized),
        }
    }

    /// Whether nothing is left of it to compare, as of a name that is only punctuation.
    pub fn is_empty(&self) -> bool {
        self.full.is_empty()
    }

    /// How alike two names are by their characters alone, from 0 to 1.
    pub fn similarity(&self, other: &Self) -> f64 {
        self.full.similarity(&other.full)
    }

    /// The same words in any order.
    pub(super) fn same_words(&self, other: &Self) -> bool {
        same(&self.unique, &other.unique)
    }

    /// The same words in any order once a trailing chain name is cut.
    pub(super) fn same_core(&self, other: &Self) -> bool {
        same(&self.core, &other.core)
    }

    /// The same folded words, where folding changed at least one of the names. Where it changed
    /// neither this is [`same_words`](Self::same_words), and the fold must not claim it.
    pub(super) fn same_folded_words(&self, other: &Self) -> bool {
        self.folds_with(other) && same(self.folded_unique(), other.folded_unique())
    }

    pub(super) fn same_folded_core(&self, other: &Self) -> bool {
        self.folds_with(other) && self.shares_folded_core(other)
    }

    /// Whether the folded cores agree, folding or not.
    pub(super) fn shares_folded_core(&self, other: &Self) -> bool {
        same(self.folded_core(), other.folded_core())
    }

    /// The squashed similarity of the folded names; `None` when neither folds.
    pub(super) fn folded_similarity(&self, other: &Self) -> Option<f64> {
        let similarity = || self.folded_squashed().similarity(other.folded_squashed());
        self.folds_with(other).then(similarity)
    }

    /// Two different unit numbers. A number on one side only says nothing: "205 New Cumberland" is
    /// "New Cumberland" with its house number.
    pub(super) fn unit_conflict(&self, other: &Self) -> bool {
        matches!((&self.unit, &other.unit), (Some(a), Some(b)) if a != b)
    }

    fn folds_with(&self, other: &Self) -> bool {
        self.fold.is_some() || other.fold.is_some()
    }

    fn folded_unique(&self) -> &[String] {
        self.fold.as_ref().map_or(&self.unique, |fold| &fold.unique)
    }

    fn folded_core(&self) -> &[String] {
        self.fold.as_ref().map_or(&self.core, |fold| &fold.core)
    }

    fn folded_squashed(&self) -> &Trigrams {
        self.fold.as_ref().map_or(&self.squashed, |fold| &fold.squashed)
    }
}

impl Fold {
    /// `core` is `written` without its trailing chain name.
    fn new(written: &[&str], core: &[&str]) -> Option<Self> {
        let folded = fold_name(written);
        if folded.is_empty() || folded == written {
            return None;
        }
        let unique = sorted(&folded);
        // The chain name is cut from the plain words: "marriott" folds to a word no list holds. No
        // chain name leaves this empty, and all the words are the core.
        let folded_core = if core.len() == written.len() {
            Vec::new()
        } else {
            fold_name(core)
        };
        Some(Self {
            core: if folded_core.is_empty() {
                unique.clone()
            } else {
                sorted(&folded_core)
            },
            unique,
            squashed: Trigrams::new(folded.concat()),
        })
    }
}

/// Two names without a word do not agree.
fn same(a: &[String], b: &[String]) -> bool {
    !a.is_empty() && a == b
}

/// Each word once, where it first stands.
fn in_order(words: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        if !out.iter().any(|seen| seen == word) {
            out.push(word.to_string());
        }
    }
    out
}

fn sorted(words: &[impl AsRef<str>]) -> Vec<String> {
    let mut out: Vec<String> = words.iter().map(|word| word.as_ref().to_owned()).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A number of any length, or a Roman one up to X. Beyond X a Roman numeral in a hotel name is a
/// monarch, not a unit, and a wrong guess caps a correct pair.
fn is_unit(word: &str) -> bool {
    matches!(
        word,
        "i" | "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix" | "x"
    ) || word.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conflict(a: &str, b: &str) -> bool {
        Name::new(a).unit_conflict(&Name::new(b))
    }

    #[test]
    fn unit_numbers_conflict_only_when_both_sides_state_one() {
        assert!(conflict("Warwick Mansions 7", "Warwick Mansions 8"));
        assert!(conflict("Residence II", "Residence III"));
        assert!(!conflict("New Cumberland", "205 New Cumberland"));
    }

    #[test]
    fn a_chain_suffix_is_not_part_of_the_core() {
        let (plain, chain) = (Name::new("voco Makkah"), Name::new("voco Makkah by IHG"));
        assert!(plain.same_core(&chain) && !plain.same_words(&chain));
    }

    #[test]
    fn transliterations_agree_once_folded() {
        let (a, b) = (Name::new("Al Ayam Hotel"), Name::new("Alayam Hotel فندق الأيام"));
        assert!(a.same_folded_words(&b) && a.same_folded_core(&b) && !a.same_words(&b));
        assert_eq!(
            Name::new("Grand Plaza").folded_similarity(&Name::new("Grand Plaza")),
            None
        );
    }
}
