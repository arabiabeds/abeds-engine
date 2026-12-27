//! How a price went from the search to the booking.
//!
//! The client pays what it was quoted, whatever the supplier charges in the end. Both are written down
//! next to the booking, so that the margin we gave up can be seen later. A supplier that charges more
//! than it had confirmed also gets a dispute: that is money to claim back.

use abeds_db::creates::Dispute;
use abeds_db::holds::Hold;
use abeds_supplier::Price;
use serde::Serialize;

use crate::amounts::sum;

/// Below this a difference is rounding.
const TOLERANCE: f64 = 0.005;

/// The document, as the Go service writes it too. All amounts are in `currency`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct PriceChange {
    currency: String,
    #[serde(skip_serializing_if = "is_zero")]
    searched: f64,
    /// The supplier's price when the client asked for the quote.
    #[serde(skip_serializing_if = "is_zero")]
    quoted_supplier: f64,
    /// What the client pays.
    sale: f64,
    /// The supplier's price right before it was told to book.
    book_revalidated: f64,
    /// The most the supplier could have charged, when that is more than the client pays.
    #[serde(skip_serializing_if = "is_zero")]
    ceiling: f64,
    /// The price in the supplier's confirmation of the booking, in `booked_currency`.
    #[serde(skip_serializing_if = "is_zero")]
    booked: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    booked_currency: String,
    /// What we gave up of our margin, at the quote and in the end.
    #[serde(skip_serializing_if = "is_zero")]
    absorbed_at_quote: f64,
    #[serde(skip_serializing_if = "is_zero")]
    absorbed: f64,
}

/// The prices a hold was made with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Prices<'a> {
    pub supplier_code: &'a str,
    pub currency: &'a str,
    /// What the client pays.
    pub total: f64,
    /// What the supplier may charge at most.
    pub most: f64,
    pub searched_total: Option<f64>,
    pub supplier_total: Option<f64>,
}

impl<'a> Prices<'a> {
    pub fn of(hold: &'a Hold) -> Self {
        Self {
            supplier_code: &hold.supplier_code,
            currency: &hold.currency,
            total: hold.total,
            most: hold.total,
            searched_total: hold.searched_total,
            supplier_total: hold.supplier_total,
        }
    }
}

/// What a booking costs us in the end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Charged {
    pub amount: f64,
    pub change: PriceChange,
    pub dispute: Option<Dispute>,
}

impl Charged {
    /// `confirmed` is the supplier's last price before the booking, `booked` that of the booking itself,
    /// which not every supplier states.
    pub fn of(held: &Prices<'_>, confirmed: f64, booked: Option<&Price>) -> Self {
        let Prices {
            currency, total, most, ..
        } = *held;
        let quoted = held.supplier_total.unwrap_or_default();
        let booked = booked.filter(|price| price.amount > 0.0 && !price.currency.is_empty());
        let amount = match booked {
            Some(price) if price.currency.eq_ignore_ascii_case(currency) => price.amount,
            Some(price) => {
                tracing::error!(
                    supplier = held.supplier_code,
                    quoted = currency,
                    booked = price.currency,
                    "a supplier booked in another currency; the prices cannot be compared"
                );
                confirmed
            }
            None => confirmed,
        };

        let over = |price: f64| sum([price, -total]).max(0.0);
        let change = PriceChange {
            currency: currency.to_owned(),
            searched: held.searched_total.unwrap_or_default(),
            quoted_supplier: quoted,
            sale: total,
            book_revalidated: confirmed,
            ceiling: if most > total { most } else { 0.0 },
            booked: booked.map_or(0.0, |price| price.amount),
            booked_currency: booked.map(|price| price.currency.to_uppercase()).unwrap_or_default(),
            absorbed_at_quote: over(quoted),
            absorbed: over(amount),
        };
        let expected = if quoted > 0.0 { quoted } else { total };
        let dispute = (amount > expected + TOLERANCE).then(|| Dispute {
            expected,
            booked: amount,
            currency: currency.to_owned(),
            notes: format!(
                "Opened automatically: the supplier's price at book ({amount:.2} {currency}) is above its price \
                 at prebook ({expected:.2} {currency})."
            ),
        });
        Self {
            amount,
            change,
            dispute,
        }
    }
}

fn is_zero(amount: &f64) -> bool {
    *amount == 0.0
}
