//! Currency conversion, for comparing offers and for showing them in the requested currency.

use std::borrow::Cow;
use std::collections::BTreeMap;

use hashbrown::HashMap;
use jiff::Timestamp;

/// Exchange rates as units per 1 USD.
///
/// A currency without a rate is never guessed: a wrong price looks as plausible as a right one, and
/// nothing after it can tell them apart.
#[derive(Default)]
pub struct FxTable {
    per_usd: HashMap<String, f64>,
    /// When the newest of the rates was set; `None` when nobody said.
    pub updated_at: Option<Timestamp>,
}

impl FxTable {
    /// Normalises the codes, so that a lookup does not depend on their spelling. A rate that is not
    /// positive is dropped, which makes its currency an unknown one.
    pub fn new<'a>(rates: impl IntoIterator<Item = (&'a str, f64)>) -> Self {
        let per_usd = rates
            .into_iter()
            .map(|(code, rate)| (normalize(code).into_owned(), rate))
            .filter(|(code, rate)| !code.is_empty() && *rate > 0.0)
            .collect();
        Self {
            per_usd,
            updated_at: None,
        }
    }

    /// Every rate by its currency, for a caller that converts on its own.
    pub fn rates(&self) -> BTreeMap<String, f64> {
        self.per_usd.iter().map(|(code, rate)| (code.clone(), *rate)).collect()
    }

    /// Converts an amount, or returns `None` when either currency has no rate, even when both are
    /// the same. An amount already in the wanted currency comes back unchanged to the last bit.
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        let (from, to) = (normalize(from), normalize(to));
        let from_rate = self.per_usd.get(from.as_ref())?;
        let to_rate = self.per_usd.get(to.as_ref())?;
        if from == to {
            return Some(amount);
        }
        // The ratio first: multiplying before dividing can change the last bit.
        Some(amount * (to_rate / from_rate))
    }
}

/// Trims and upper-cases a code. It borrows a clean one, because this runs for the currency of
/// every offer.
pub fn normalize(code: &str) -> Cow<'_, str> {
    let code = code.trim();
    if code.bytes().all(|b| b.is_ascii_uppercase()) {
        Cow::Borrowed(code)
    } else {
        Cow::Owned(code.to_uppercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_known_currencies_only() {
        let table = FxTable::new([("USD", 1.0), ("sar ", 3.75)]);
        assert_eq!(table.convert(123.45, "SAR", "sar"), Some(123.45));
        assert_eq!(table.convert(10.0, "USD", "SAR"), Some(37.5));
        assert_eq!(table.convert(10.0, "XXX", "XXX"), None);
    }
}
