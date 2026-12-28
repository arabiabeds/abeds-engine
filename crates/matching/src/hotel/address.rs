//! Whether two address lines name one door.
//!
//! The house number is what tells two hotels in one street or building from one hotel written
//! twice, so it is compared exactly and the street only by likeness.

use crate::text::normalize_name;
use crate::trigram::Trigrams;

/// How alike two streets must read to be one.
const SAME_STREET: f64 = 0.5;

/// A free-form address line, read as a house number and a street.
#[derive(Debug, Default)]
pub(super) struct Address {
    /// The digits alone: "47" for "47/E".
    pub house: Option<String>,
    street: Trigrams,
}

impl Address {
    /// The house number leads the first part of the line ("47/E Bath Road, ..."), is the whole of
    /// it ("#204, Prashant Extension") or leads the second ("Via Marconi, 47/E"). Later parts are
    /// not read.
    pub(super) fn parse(line: &str) -> Self {
        let mut parts = line.split(',').map(str::trim).filter(|part| !part.is_empty());
        let Some(first) = parts.next().map(normalize_name) else {
            return Self::default();
        };
        let second = parts.next().map(normalize_name).unwrap_or_default();
        let (house, street) = match split_house(&first) {
            Some((house, street)) if street.is_empty() => (Some(house), second),
            Some((house, street)) => (Some(house), street),
            None => (split_house(&second).map(|(house, _)| house), first),
        };
        Self {
            house,
            street: Trigrams::new(street),
        }
    }

    /// 1 for the same house and street, 0.5 for the same house, 0 for different houses. `None`
    /// when a side states no house number.
    ///
    /// `None` is not 0: a supplier that stores the bare street would otherwise count against every
    /// one of its properties. Only an exact 1 supports a floor.
    pub(super) fn agreement(&self, other: &Self) -> Option<f64> {
        if self.house.as_ref()? != other.house.as_ref()? {
            return Some(0.0);
        }
        // Two missing streets are no evidence of one street.
        let stated = !self.street.is_empty() && !other.street.is_empty();
        let same = stated && self.street.similarity(&other.street) >= SAME_STREET;
        Some(if same { 1.0 } else { 0.5 })
    }
}

/// The house number of a normalised part, and the part without it. The unit letter or the end of a
/// range goes with the number, so that it is not read as part of the street.
fn split_house(part: &str) -> Option<(String, String)> {
    let words: Vec<&str> = part.split_ascii_whitespace().collect();
    let at = words
        .iter()
        .position(|word| word.starts_with(|c: char| c.is_ascii_digit()))?;
    let digits = words[at].chars().take_while(char::is_ascii_digit).collect();
    // "47/E" and "9-11" are two words by now.
    let (before, after) = (&words[..at], &words[at + 1..]);
    let suffix = after.iter().take_while(|word| is_house_suffix(word)).count();
    Some((digits, [before, &after[suffix..]].concat().join(" ")))
}

/// The "e" of "47/E" or the "11" of "9-11".
fn is_house_suffix(word: &str) -> bool {
    matches!(word.as_bytes(), [b'a'..=b'z']) || word.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> (Option<String>, String) {
        let address = Address::parse(line);
        (address.house, address.street.text)
    }

    fn some(house: &str, street: &str) -> (Option<String>, String) {
        (Some(house.into()), street.into())
    }

    #[test]
    fn the_house_number_is_found_wherever_it_is_written() {
        assert_eq!(parsed("47/E Bath Road, Slough"), some("47", "bath road"));
        assert_eq!(
            parsed("#204, Prashant Extension, Pune"),
            some("204", "prashant extension")
        );
        assert_eq!(parsed("Via Marconi, 47/E, Roma"), some("47", "via marconi"));
        assert_eq!(parsed("12A Main St"), some("12", "main st"));
        assert_eq!(parsed("Sanur, Bali"), (None, "sanur".into()));
        assert_eq!(parsed(", ,"), (None, String::new()));
    }

    #[test]
    fn full_agreement_needs_a_street() {
        let agreement = |a, b| Address::parse(a).agreement(&Address::parse(b));
        assert_eq!(agreement("12 Bath Road", "12 Bath Rd"), Some(1.0));
        assert_eq!(agreement("12", "12,"), Some(0.5));
        assert_eq!(agreement("12 Bath Road", "13 Bath Road"), Some(0.0));
        assert_eq!(agreement("Bath Road", "13 Bath Road"), None);
    }
}
