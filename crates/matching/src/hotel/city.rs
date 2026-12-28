//! The city names suppliers write for one place. A hotel in Istanbul is filed under the city by one
//! supplier and under its district by another.

use std::collections::{HashMap, HashSet};

use crate::text::normalize_name;

/// One or two hotels carrying two spellings can be a wrong merge; three are a naming habit.
const HOTELS_MIN: u64 = 3;

/// Two spellings that members of one hotel carry side by side, and how many hotels do.
#[derive(Clone, Debug)]
pub struct CitySpellings {
    pub a: String,
    pub b: String,
    pub hotels: u64,
}

/// The city spellings our merges have shown to name one place: "Fatih" and "Istanbul", which no
/// similarity reaches. Each pair is held once, under its smaller name.
#[derive(Clone, Debug, Default)]
pub struct CityPairs(HashMap<String, HashSet<String>>);

impl CityPairs {
    /// Counts the hotels of a pair over all its spellings: "ISTANBUL" and "İstanbul" are one name
    /// here. Two spellings of one name agree already and are left out.
    pub fn learn(spellings: &[CitySpellings]) -> Self {
        let mut hotels: HashMap<(String, String), u64> = HashMap::new();
        for spelling in spellings {
            let (a, b) = (normalize_name(&spelling.a), normalize_name(&spelling.b));
            if !a.is_empty() && !b.is_empty() && a != b {
                *hotels.entry(if a < b { (a, b) } else { (b, a) }).or_default() += spelling.hotels;
            }
        }
        let mut pairs: HashMap<String, HashSet<String>> = HashMap::new();
        for ((a, b), _) in hotels.into_iter().filter(|(_, hotels)| *hotels >= HOTELS_MIN) {
            pairs.entry(a).or_default().insert(b);
        }
        Self(pairs)
    }

    /// Whether two normalised names were learned to be one place.
    pub(super) fn contains(&self, a: &str, b: &str) -> bool {
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        self.0.get(a).is_some_and(|others| others.contains(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_is_learned_once_three_hotels_carry_it() {
        let spelling = |a: &str, b: &str, hotels| CitySpellings {
            a: a.into(),
            b: b.into(),
            hotels,
        };
        let pairs = CityPairs::learn(&[
            spelling("Fatih", "İstanbul", 2),
            spelling("ISTANBUL", "fatih", 1),
            spelling("Makkah", "Mecca", 2),
        ]);
        assert!(pairs.contains("istanbul", "fatih"));
        assert!(!pairs.contains("makkah", "mecca"));
    }
}
