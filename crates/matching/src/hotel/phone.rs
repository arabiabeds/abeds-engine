//! Suppliers write one number many ways: with or without the country code, a trunk zero or
//! punctuation. Two numbers are one when their last digits agree.

/// The shortest number worth comparing.
const COMPARED_MIN: usize = 7;
/// How many trailing digits are compared.
const COMPARED_MAX: usize = 9;
/// The shortest number that can be evidence. Shorter ones are almost all placeholders.
const PLAUSIBLE_MIN: usize = 8;

/// The digits of a phone number.
#[derive(Debug)]
pub struct Phone(String);

impl Phone {
    pub fn new(text: &str) -> Self {
        Self(text.chars().filter(char::is_ascii_digit).collect())
    }

    /// The digits a number is compared and grouped by, `None` when it is too short to compare. A
    /// number shorter than nine digits is its own key, so it matches a longer one without sharing
    /// its group.
    pub fn key(&self) -> Option<&str> {
        let digits = self.0.as_str();
        (digits.len() >= COMPARED_MIN).then(|| &digits[digits.len().saturating_sub(COMPARED_MAX)..])
    }

    /// A number too short to compare matches nothing, not even itself.
    pub fn matches(&self, other: &Self) -> bool {
        let (Some(a), Some(b)) = (self.key(), other.key()) else {
            return false;
        };
        a.ends_with(b) || b.ends_with(a)
    }

    /// Whether this can be a subscriber's line rather than a placeholder: "0000000000",
    /// "15555555", "1234567890". Read off the compared digits, so a country code rescues nothing.
    ///
    /// A real line with such a number is refused too. That costs a floor and never invents one.
    pub fn is_plausible(&self) -> bool {
        self.0.len() >= PLAUSIBLE_MIN && self.key().is_some_and(|key| !is_placeholder(key.as_bytes()))
    }
}

fn is_placeholder(digits: &[u8]) -> bool {
    let steps = |digits: &[u8], by: u8| digits.windows(2).all(|d| d[1] - b'0' == (d[0] - b'0' + by) % 10);
    let tail = &digits[digits.len() - COMPARED_MIN..];
    // One digit repeated, or a run up or down with 0 after 9. A step of 9 is one down, modulo 10.
    steps(tail, 0) || steps(digits, 1) || steps(digits, 9)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(a: &str, b: &str) -> bool {
        Phone::new(a).matches(&Phone::new(b))
    }

    #[test]
    fn one_number_written_two_ways_matches() {
        assert!(matches("1-407-994-1900", "14079941900"));
        assert!(matches("44/1202/554794", "44-01202-554794"));
        assert!(matches("575-8872851", "1-575-8872851"));
        assert!(!matches("14079941900", "14079941901"));
        assert!(!matches("555", "555"));
    }

    #[test]
    fn placeholders_are_not_evidence() {
        let plausible = |text| Phone::new(text).is_plausible();
        assert!(plausible("+966 12 6655 001"));
        for placeholder in ["0000000000", "15555555", "+1 (123) 456-7890", "9876543210", "1234567"] {
            assert!(!plausible(placeholder), "{placeholder}");
        }
    }
}
