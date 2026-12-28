//! The character similarity of two texts, which hotel names, streets and room names share.

/// A normalised text and its character trigrams, worked out once for all the texts it is compared
/// with.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trigrams {
    pub(crate) text: String,
    /// Sorted. A text shorter than three characters is one trigram, padded with NUL.
    grams: Vec<[char; 3]>,
}

impl Trigrams {
    pub(crate) fn new(text: String) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let mut grams: Vec<[char; 3]> = match chars[..] {
            [] => Vec::new(),
            [a] => vec![[a, '\0', '\0']],
            [a, b] => vec![[a, b, '\0']],
            _ => chars.windows(3).map(|w| [w[0], w[1], w[2]]).collect(),
        };
        grams.sort_unstable();
        Self { text, grams }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Shared trigrams over all trigrams, repeats counted.
    ///
    /// Two empty texts are equal and score 1. Where a missing text is no evidence the caller asks
    /// [`is_empty`](Self::is_empty) first.
    pub(crate) fn similarity(&self, other: &Self) -> f64 {
        if self.text == other.text {
            return 1.0;
        }
        let shared = shared(&self.grams, &other.grams);
        let all = self.grams.len() + other.grams.len() - shared;
        shared as f64 / all as f64
    }
}

/// How many trigrams two sorted lists share. One that both hold several times counts as often as
/// the side that holds it less often.
fn shared(mut a: &[[char; 3]], mut b: &[[char; 3]]) -> usize {
    let mut shared = 0;
    while let ([x, rest_a @ ..], [y, rest_b @ ..]) = (a, b) {
        if x <= y {
            a = rest_a;
        }
        if y <= x {
            b = rest_b;
        }
        shared += usize::from(x == y);
    }
    shared
}

#[cfg(test)]
mod tests {
    use super::*;

    fn similarity(a: &str, b: &str) -> f64 {
        Trigrams::new(a.into()).similarity(&Trigrams::new(b.into()))
    }

    #[test]
    fn repeated_trigrams_count_as_often_as_both_sides_hold_them() {
        assert_eq!(similarity("aaaa", "aaaaa"), 2.0 / 3.0);
    }

    #[test]
    fn short_and_empty_texts() {
        assert_eq!(similarity("", ""), 1.0);
        assert_eq!(similarity("", "ab"), 0.0);
        assert_eq!(similarity("ab", "abc"), 0.0);
        assert_eq!(similarity("ab", "ab"), 1.0);
    }
}
