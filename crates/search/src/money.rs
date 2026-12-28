//! The rounding every amount and star of a search answer goes through, and the order of amounts.

use std::cmp::Ordering;

/// Rounds to cents, half away from zero, in the Go service's operation order.
///
/// Do not replace it with decimal arithmetic, which gives other cents: 1.005 becomes 1.0 here,
/// because `1.005 * 100.0` is just below 100.5.
pub fn round2(amount: f64) -> f64 {
    (amount * 100.0).round() / 100.0
}

/// Rounds to one decimal, half away from zero: the precision of a star rating.
pub(crate) fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// Orders two amounts. A negative zero equals zero, as in a plain comparison; anything that is no
/// number has a place of its own, because a sort needs an order without gaps.
pub(crate) fn compare(a: f64, b: f64) -> Ordering {
    // Adding zero turns a negative zero into a plain one and changes nothing else.
    (a + 0.0).total_cmp(&(b + 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_away_from_zero() {
        assert_eq!(round2(0.125), 0.13);
        assert_eq!(round2(-0.125), -0.13);
        assert_eq!(round1(4.25), 4.3);
    }

    #[test]
    fn both_zeros_are_equal() {
        assert_eq!(compare(-0.0, 0.0), Ordering::Equal);
        assert_eq!(compare(-0.0, -0.01), Ordering::Greater);
        assert_eq!(compare(f64::NAN, f64::INFINITY), Ordering::Greater);
    }
}
