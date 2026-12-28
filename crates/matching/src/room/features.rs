//! The product differences a character comparison cannot weigh: "Apartment (102)" and "(104)" are
//! nearly the same text and never the same room. Each difference costs a pair a fixed penalty.

use super::facets::{Facets, differ};
use super::proposal::RoomSignal;
use crate::trigram::Trigrams;

/// Everything a pair reads of one room name.
#[derive(Debug)]
pub(super) struct Features {
    pub text: Trigrams,
    pub facets: Facets,
    words: Vec<String>,
    numbers: Vec<String>,
    units: Vec<String>,
    views: Vec<String>,
    /// `None` when the name says neither, or both.
    smoking: Option<bool>,
    accessible: bool,
    genders: Vec<&'static str>,
    /// Read from the normalised name with a vocabulary of its own, apart from `facets`.
    beds: Vec<&'static str>,
    types: Vec<&'static str>,
    wings: Vec<&'static str>,
    baths: Vec<&'static str>,
    /// The name holds a "not" or a "without": "Breakfast Not Included".
    negated: bool,
}

impl Features {
    pub(super) fn new(name: &str, normalized: &str) -> Self {
        let words: Vec<&str> = normalized.split_ascii_whitespace().collect();
        Self {
            facets: Facets::of(name),
            numbers: numbers(&words),
            units: units(&words),
            views: view_words(&words),
            smoking: smoking(&words),
            accessible: words.iter().any(|word| is_accessible(word)),
            genders: stated(&words, gender),
            beds: stated(&words, bed),
            types: stated(&words, room_type),
            wings: stated(&words, wing),
            baths: stated(&words, bath),
            negated: words.iter().any(|word| matches!(*word, "not" | "without")),
            words: words.into_iter().map(str::to_owned).collect(),
            text: Trigrams::new(normalized.to_owned()),
        }
    }

    /// The differences between two suppliers' names. What suppliers leave out by habit, such as the
    /// class, a wing or a bath, counts only when both names state it. Beds count only when the
    /// names have none in common, because "King or Twin" is also the "King".
    pub(super) fn mismatches(&self, other: &Self) -> Vec<RoomSignal> {
        self.differences(other, both_differ, differ)
    }

    /// The differences between two names of one supplier. It writes all of its rooms down in the same way, so what only one
    /// of the two names states is a difference as well.
    pub(super) fn mismatches_at_one_supplier(&self, other: &Self) -> Vec<RoomSignal> {
        self.differences(other, |a, b| a != b, |a, b| a != b)
    }

    fn differences(&self, other: &Self, differ: Differ, beds_differ: Differ) -> Vec<RoomSignal> {
        let smoking = matches!((self.smoking, other.smoking), (Some(a), Some(b)) if a != b);
        let checks = [
            (self.numbers != other.numbers, RoomSignal::NumberMismatch),
            (self.units != other.units, RoomSignal::UnitMismatch),
            (self.views != other.views, RoomSignal::ViewMismatch),
            (smoking, RoomSignal::SmokingMismatch),
            (self.accessible != other.accessible, RoomSignal::AccessibleMismatch),
            (differ(&self.genders, &other.genders), RoomSignal::GenderMismatch),
            (beds_differ(&self.beds, &other.beds), RoomSignal::BedMismatch),
            (differ(&self.types, &other.types), RoomSignal::TypeMismatch),
            (differ(&self.wings, &other.wings), RoomSignal::WingMismatch),
            (differ(&self.baths, &other.baths), RoomSignal::BathMismatch),
            (self.negated != other.negated, RoomSignal::NegationMismatch),
            (word_substituted(&self.words, &other.words), RoomSignal::WordMismatch),
        ];
        checks
            .into_iter()
            .filter(|(differs, _)| *differs)
            .map(|(_, signal)| signal)
            .collect()
    }
}

/// Whether what two names state is a difference between the rooms.
type Differ = fn(&[&'static str], &[&'static str]) -> bool;

/// Both sides state something, and not the same set. Stricter than [`differ`].
fn both_differ(a: &[&str], b: &[&str]) -> bool {
    !a.is_empty() && !b.is_empty() && a != b
}

/// The distinct values a vocabulary reads in the words, sorted.
fn stated(words: &[&str], vocabulary: fn(&str) -> Option<&'static str>) -> Vec<&'static str> {
    let mut values: Vec<_> = words.iter().filter_map(|word| vocabulary(word)).collect();
    values.sort_unstable();
    values.dedup();
    values
}

/// A number in words or Roman numerals. "x" is not one: "2 x Double" multiplies.
fn spelled_number(word: &str) -> Option<&'static str> {
    Some(match word {
        "one" | "i" => "1",
        "two" | "ii" => "2",
        "three" | "iii" => "3",
        "four" | "iv" => "4",
        "five" | "v" => "5",
        "six" | "vi" => "6",
        "seven" | "vii" => "7",
        "eight" | "viii" => "8",
        "nine" | "ix" => "9",
        "ten" => "10",
        _ => return None,
    })
}

/// Every number and numbered identifier, sorted: "102", "c304". A bare number loses its leading
/// zeros; an identifier is kept whole.
fn numbers(words: &[&str]) -> Vec<String> {
    let number = |word: &&str| match spelled_number(word) {
        Some(number) => Some(number.to_owned()),
        None if word.bytes().all(|b| b.is_ascii_digit()) => {
            let digits = word.trim_start_matches('0');
            Some(if digits.is_empty() { "0" } else { digits }.to_owned())
        }
        None => word.contains(|c: char| c.is_ascii_digit()).then(|| word.to_string()),
    };
    let mut numbers: Vec<String> = words.iter().filter_map(number).collect();
    numbers.sort_unstable();
    numbers
}

/// The single letters that name a unit, sorted: "Room (F)". A leading "a" is an article, "x"
/// multiplies, and "i" and "v" are numbers.
fn units(words: &[&str]) -> Vec<String> {
    let is_unit = |(at, word): &(usize, &&str)| {
        matches!(word.as_bytes(), [b'a'..=b'z'])
            && **word != "x"
            && (*at > 0 || **word != "a")
            && spelled_number(word).is_none()
    };
    let mut units: Vec<String> = words
        .iter()
        .enumerate()
        .filter(is_unit)
        .map(|(_, word)| word.to_string())
        .collect();
    units.sort_unstable();
    units
}

/// The word in front of every "view", empty for a view that opens the name. Any word counts, also
/// one that is not in the list of the facets: "nile view".
fn view_words(words: &[&str]) -> Vec<String> {
    let mut views = Vec::new();
    for (at, word) in words.iter().enumerate() {
        if matches!(*word, "view" | "views") {
            views.push(at.checked_sub(1).map_or("", |before| words[before]).to_owned());
        }
    }
    views.sort_unstable();
    views.dedup();
    views
}

/// Whether the room is a smoking one, read from "smoking", its abbreviations and the Spanish
/// "fumadores".
fn smoking(words: &[&str]) -> Option<bool> {
    let (mut forbidden, mut allowed) = (false, false);
    for (at, word) in words.iter().enumerate() {
        let starts = |any: &[&str]| any.iter().any(|prefix| word.starts_with(prefix));
        if matches!(*word, "ns" | "nsmk" | "nonsmk" | "nosmk") || starts(&["nonsmok", "nosmok"]) {
            forbidden = true;
        } else if *word == "smk" || starts(&["smok", "fumador"]) {
            let negated = at > 0 && matches!(words[at - 1], "non" | "no");
            forbidden |= negated;
            allowed |= !negated;
        }
    }
    (forbidden != allowed).then_some(allowed)
}

fn is_accessible(word: &str) -> bool {
    matches!(
        word,
        "accessible" | "accessibility" | "wheelchair" | "disabled" | "handicap" | "handicapped"
    ) || matches!(word, "ada" | "mobility" | "hearing")
}

fn gender(word: &str) -> Option<&'static str> {
    match word {
        "men" | "mens" | "male" | "gentlemen" => Some("m"),
        "women" | "womens" | "female" | "ladies" | "lady" => Some("f"),
        _ => None,
    }
}

fn bed(word: &str) -> Option<&'static str> {
    match word {
        "twins" => Some("twin"),
        "sofabed" => Some("sofa"),
        _ => find(&["king", "queen", "twin", "double", "single", "bunk", "sofa"], word),
    }
}

fn wing(word: &str) -> Option<&'static str> {
    match word {
        "annexe" => Some("annex"),
        _ => find(&["north", "south", "east", "west", "annex"], word),
    }
}

fn bath(word: &str) -> Option<&'static str> {
    match word {
        "bathtub" => Some("tub"),
        _ => find(&["tub", "shower", "jacuzzi"], word),
    }
}

/// Wider than the class facet: inside one hotel "Suite" and "Studio Suite" are two rooms.
fn room_type(word: &str) -> Option<&'static str> {
    #[rustfmt::skip]
    const TYPES: &[&str] = &[
        "suite", "studio", "junior", "deluxe", "superior", "premier", "premium", "executive", "standard",
        "economy", "classic", "luxury", "family", "apartment", "villa", "loft", "penthouse", "basic",
        "comfort", "prestige", "romantic", "business", "club", "vip", "vvip", "terrace", "duplex", "semi", "xl",
    ];
    if word == "suites" {
        Some("suite")
    } else {
        find(TYPES, word)
    }
}

fn find(values: &[&'static str], word: &str) -> Option<&'static str> {
    values.iter().copied().find(|value| *value == word)
}

/// Whether a word of `a` stands where `b` has another: "Esprit du Sud", "Esprit du Soleil". A word
/// only one side carries is an addition, which suppliers make routinely.
///
/// Only the words of `a` are looked for in `b`, so the two names swapped can give another answer.
fn word_substituted(a: &[String], b: &[String]) -> bool {
    let only_in_b = b.iter().any(|word| !a.contains(word));
    let mut only_in_a = a.iter().filter(|word| !b.contains(word));
    only_in_b && only_in_a.any(|word| !b.iter().any(|other| is_same_word(word, other)))
}

/// One word cut short ("view", "views") or, when long enough, misspelled ("Pavillion").
fn is_same_word(a: &str, b: &str) -> bool {
    a.starts_with(b) || b.starts_with(a) || a.len() >= 5 && b.len() >= 5 && is_one_edit_apart(a, b)
}

/// At most one byte inserted, dropped or replaced.
fn is_one_edit_apart(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() {
        (a.as_bytes(), b.as_bytes())
    } else {
        (b.as_bytes(), a.as_bytes())
    };
    let same = short.iter().zip(long).take_while(|(a, b)| a == b).count();
    match long.len() - short.len() {
        0 => short.get(same + 1..).is_none_or(|rest| rest == &long[same + 1..]),
        1 => short[same..] == long[same + 1..],
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::normalize_name;

    fn mismatches(a: &str, b: &str) -> Vec<RoomSignal> {
        let [a, b] = [a, b].map(|name| Features::new(name, &normalize_name(name)));
        a.mismatches(&b)
    }

    #[test]
    fn numbers_and_units_tell_rooms_apart() {
        assert_eq!(
            mismatches("Apartment (102)", "Apartment (104)"),
            [RoomSignal::NumberMismatch, RoomSignal::WordMismatch]
        );
        assert_eq!(mismatches("Room 0102", "Room 102"), [RoomSignal::WordMismatch]);
        assert_eq!(mismatches("Two Bedroom", "II Bedroom"), [RoomSignal::WordMismatch]);
        assert_eq!(mismatches("Room F", "Room"), [RoomSignal::UnitMismatch]);
    }

    #[test]
    fn a_habit_is_not_a_difference() {
        assert_eq!(mismatches("Room, 2 Queen Beds", "Standard Room, 2 Queen Beds"), []);
        assert_eq!(mismatches("Room, King or Twin", "Room, King"), []);
        assert_eq!(mismatches("Non-Smoking Room", "Room"), []);
    }

    #[test]
    fn a_typo_is_the_same_word() {
        assert!(is_same_word("pavillion", "pavilion"));
        assert!(is_same_word("atti", "attic"));
        assert!(!is_same_word("houtoku", "watoku"));
        assert!(!is_same_word("bar", "car"));
    }

    #[test]
    fn smoking_is_unknown_when_both_are_named() {
        assert_eq!(smoking(&["non", "smoking"]), Some(false));
        assert_eq!(smoking(&["smoking", "or", "non", "smoking"]), None);
        assert_eq!(smoking(&["fumadores"]), Some(true));
    }
}
