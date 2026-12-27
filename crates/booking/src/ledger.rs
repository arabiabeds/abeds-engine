//! An amount in the three currencies we keep our books in.

use abeds_db::bookings::Ledger;
use abeds_foundation::error::ApiError;
use abeds_search::{FxTable, round2};

use crate::amounts::round4;
use crate::stay::invalid;

/// Like [`ledger`], for a client that can choose another currency.
pub(crate) fn in_books(amount: f64, currency: &str, rates: &FxTable) -> Result<Ledger, ApiError> {
    ledger(amount, currency, rates).ok_or_else(|| {
        let message = format!("currency {currency} has no exchange rate configured");
        invalid("currency", message)
    })
}

/// `None` when one of the currencies has no rate. The amounts have as many decimals as their columns:
/// two for SAR, four for the others.
fn ledger(amount: f64, currency: &str, rates: &FxTable) -> Option<Ledger> {
    let into = |to| Some((rates.convert(amount, currency, to)?, rates.convert(1.0, currency, to)?));
    let (sar, to_sar_rate) = into("SAR")?;
    let (usd, to_usd_rate) = into("USD")?;
    let (eur, to_eur_rate) = into("EUR")?;
    Some(Ledger {
        sar: round2(sar),
        usd: round4(usd),
        eur: round4(eur),
        to_sar_rate,
        to_usd_rate,
        to_eur_rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_amount_has_its_rate() {
        let rates = FxTable::new([("USD", 1.0), ("SAR", 3.75), ("EUR", 0.92)]);
        let amounts = ledger(619.066, "sar", &rates).unwrap();
        let expected = Ledger {
            sar: 619.07,
            usd: 165.0843,
            eur: 151.8775,
            to_sar_rate: 1.0,
            to_usd_rate: 1.0 / 3.75,
            to_eur_rate: 0.92 / 3.75,
        };
        assert_eq!(amounts, expected);
        assert_eq!(ledger(1.0, "TRY", &rates), None);
        assert_eq!(ledger(1.0, "USD", &FxTable::new([("USD", 1.0), ("SAR", 3.75)])), None);
    }
}
