//! Sums and shares of amounts of money.
//!
//! They are rounded to a millionth and not to cents: a currency with three decimals keeps them, and
//! the rest that adding doubles leaves is gone (72.22 + 75.24 is 147.45999999999998). A total is
//! later compared with the sum of its rooms, where such a rest would read as a changed price.

use abeds_db::booking_room::TaxLine;
use abeds_search::normalize_currency;

pub(crate) fn sum(amounts: impl IntoIterator<Item = f64>) -> f64 {
    // Not `Iterator::sum`, which starts at -0.0.
    to_millionth(amounts.into_iter().fold(0.0, |total, amount| total + amount))
}

/// `amount` as the same part of `to` that it is of `from`. Without a positive `from` there is no part,
/// and the amount stays.
pub(crate) fn scaled(amount: f64, to: f64, from: f64) -> f64 {
    if from <= 0.0 {
        return amount;
    }
    to_millionth(amount * to / from)
}

/// Rounds to the four decimals that a cost and an amount in USD or EUR are stored with.
pub(crate) fn round4(amount: f64) -> f64 {
    (amount * 1e4).round() / 1e4
}

pub(crate) fn to_millionth(amount: f64) -> f64 {
    (amount * 1e6).round() / 1e6
}

/// What the tax lines of a price add up to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TaxTotals {
    pub all: f64,
    /// The lines that are not part of the price: the guest pays them at the property.
    pub due_at_property: f64,
}

/// Adds up the lines in `currency`. A line without a currency is in that one; a line in another one
/// is left out, because a converted tax is not what the property will ask for.
#[must_use]
pub fn tax_totals(lines: &[TaxLine], currency: &str) -> TaxTotals {
    let currency = normalize_currency(currency);
    let mut totals = TaxTotals::default();
    for line in lines {
        if !line.currency.is_empty() && normalize_currency(&line.currency) != currency {
            continue;
        }
        totals.all += line.amount;
        if !line.included {
            totals.due_at_property += line.amount;
        }
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_has_no_rest() {
        assert_eq!(sum([72.22, 75.24]), 147.46);
        assert_eq!(sum([1.234, 1.001]), 2.235);
        assert!(sum([]).is_sign_positive());
    }

    #[test]
    fn a_part_of_nothing_stays() {
        assert_eq!(scaled(30.0, 90.0, 100.0), 27.0);
        assert_eq!(scaled(30.0, 90.0, 0.0), 30.0);
    }

    #[test]
    fn a_tax_in_another_currency_is_not_added() {
        let line = |amount, currency: &str, included| TaxLine {
            amount,
            currency: currency.into(),
            included,
            ..Default::default()
        };
        let lines = [
            line(10.0, "SAR", true),
            line(5.0, " sar", false),
            line(2.0, "", false),
            line(99.0, "USD", false),
        ];
        let expected = TaxTotals {
            all: 17.0,
            due_at_property: 7.0,
        };
        assert_eq!(tax_totals(&lines, "SAR"), expected);
    }
}
