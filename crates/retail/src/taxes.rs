//! The supplier's taxes and fees as an agency sees them.
//!
//! ```text
//! room price    = total - what the total includes      with our markup and the rounding
//! included      = the supplier's own amounts, never marked up
//! at property   = what the guest pays at the hotel, beside the total
//! ```
//!
//! Taxes are not scaled by our markup: that would state a tax nobody receives. The room price is what remains, so the
//! rows always add up to the total. Nothing here names the supplier.

use abeds_db::booking_room;
use abeds_search::offer::TaxLine;
use abeds_search::{TaxLabels, TaxText, round2};
use serde::Serialize;

/// Expedia's included amounts are charges for recovering taxes and not the taxes themselves, and it wants them shown as
/// one figure.
pub(crate) const TAX_RECOVERY: &str = "tax_recovery";

/// The category of a line nobody has mapped to one of our types.
const OTHER: &str = "other";

/// One block for a rate. Every total is in `currency`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Taxes<'a> {
    pub currency: &'a str,
    /// Left out when it cannot be told honestly: an included line is in another currency, or the included lines are as
    /// much as the price.
    #[serde(skip_serializing_if = "is_zero")]
    pub room_price: f64,
    /// The same for what the agency pays.
    #[serde(skip_serializing_if = "is_zero")]
    pub net_room_price: f64,
    pub included_total: f64,
    pub included: Vec<TaxItem<'a>>,
    /// The included lines are shown as one figure, never one by one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub included_combined: bool,
    /// Without the lines in other currencies.
    pub at_property_total: f64,
    pub at_property: Vec<TaxItem<'a>>,
    pub total: f64,
    /// The total and what the guest pays at the hotel.
    pub grand_total: f64,
    /// The code of the legal text these lines must be shown with.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub notice: &'a str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaxItem<'a> {
    /// The supplier's own word, for when there is no label.
    pub name: &'a str,
    /// `tax` or `fee`.
    pub kind: &'a str,
    pub category: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<&'a TaxText>,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub description: &'a str,
    pub amount: f64,
    pub currency: &'a str,
    /// What the hotel itself asks for, as the supplier states it. Never converted.
    #[serde(skip_serializing_if = "is_zero")]
    pub local_amount: f64,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub local_currency: &'a str,
}

impl<'a> Taxes<'a> {
    /// The included lines a customer may see beside their sum.
    pub(crate) fn shown_one_by_one(&self) -> &[TaxItem<'a>] {
        if self.included_combined { &[] } else { &self.included }
    }
}

impl TaxItem<'_> {
    /// What the customer reads: our own text, or else the supplier's.
    pub(crate) fn name_in(&self, language: &str) -> &str {
        let ours = self.label.map_or("", |label| match language {
            "tr" if !label.tr.is_empty() => &label.tr,
            _ => &label.en,
        });
        let texts = [ours, self.description, self.name];
        texts.into_iter().find(|text| !text.is_empty()).unwrap_or_default()
    }
}

/// Whose lines they are and what they belong to.
#[derive(Clone, Copy)]
pub(crate) struct Priced<'a> {
    pub supplier_code: &'a str,
    pub labels: &'a TaxLabels,
    pub currency: &'a str,
    /// What the customer pays, and what the agency does.
    pub sale: f64,
    pub net: f64,
}

/// The lines of a quote or of a booking, in the currency of its price for the agency. What the hotel asks for itself
/// stays as it is, and so does a line without an exchange rate: that one is shown and not added up.
///
/// `from` is the currency of the lines that name none.
pub(crate) fn lines_in<'a>(
    currency: &'a str,
    lines: &'a [booking_room::TaxLine],
    from: &'a str,
    convert: impl Fn(f64, &str, &str) -> Option<f64>,
) -> Vec<TaxLine<'a>> {
    let in_currency = |line| {
        let mut line = TaxLine::from(line);
        if line.currency.trim().is_empty() {
            line.currency = from;
        }
        if !line.currency.eq_ignore_ascii_case(currency)
            && let Some(amount) = convert(line.amount, line.currency, currency)
        {
            line.amount = round2(amount);
            line.currency = currency;
        }
        line
    };
    lines.iter().map(in_currency).collect()
}

/// `None` when the supplier stated nothing. Every line is rounded first and the totals add up the rounded ones, so that
/// what is shown adds up.
pub(crate) fn taxes<'a>(lines: &[TaxLine<'a>], priced: Priced<'a>) -> Option<Taxes<'a>> {
    let lines = merged(lines);
    if lines.is_empty() {
        return None;
    }
    let Priced {
        supplier_code,
        labels,
        currency,
        sale,
        net,
    } = priced;
    let is_ours = |code: &str| code.trim().eq_ignore_ascii_case(currency.trim());
    let (mut included, mut at_property) = (Vec::new(), Vec::new());
    let (mut included_total, mut at_property_total) = (0.0, 0.0);
    let mut is_complete = true;
    for line in lines {
        let label = labels.label(supplier_code, line.name);
        let item = TaxItem {
            name: line.name,
            kind: line.kind,
            category: label.map_or(OTHER, |label| &label.category),
            label: label.map(|label| &label.text),
            description: line.description.trim(),
            amount: round2(line.amount),
            currency: if line.currency.is_empty() {
                currency
            } else {
                line.currency
            },
            local_amount: if line.local_currency.is_empty() {
                0.0
            } else {
                round2(line.local_amount)
            },
            local_currency: line.local_currency,
        };
        let (items, total) = if line.included {
            is_complete &= is_ours(item.currency);
            (&mut included, &mut included_total)
        } else {
            (&mut at_property, &mut at_property_total)
        };
        if is_ours(item.currency) {
            *total += item.amount;
        }
        items.push(item);
    }
    let (included_total, at_property_total) = (round2(included_total), round2(at_property_total));
    let without_taxes = |price: f64| {
        if is_complete && price > included_total {
            round2(price - included_total)
        } else {
            0.0
        }
    };
    let notice = labels.notice(supplier_code);
    Some(Taxes {
        currency,
        room_price: without_taxes(sale),
        net_room_price: without_taxes(net),
        included_total,
        included,
        included_combined: notice == TAX_RECOVERY,
        at_property_total,
        at_property,
        total: sale,
        grand_total: round2(sale + at_property_total),
        notice,
    })
}

/// Adds up the lines that say the same: a booking of several rooms states its taxes room by room. A line without a
/// name and an amount says nothing.
fn merged<'a>(lines: &[TaxLine<'a>]) -> Vec<TaxLine<'a>> {
    let is_same = |a: &TaxLine, b: &TaxLine| {
        let is_same_code = |a: &str, b: &str| a.trim().to_uppercase() == b.trim().to_uppercase();
        a.included == b.included
            && a.kind == b.kind
            && a.name.trim().to_lowercase() == b.name.trim().to_lowercase()
            && a.description.trim() == b.description.trim()
            && is_same_code(a.currency, b.currency)
            && is_same_code(a.local_currency, b.local_currency)
    };
    let mut merged: Vec<TaxLine> = Vec::with_capacity(lines.len());
    for line in lines
        .iter()
        .filter(|line| !line.name.trim().is_empty() || line.amount != 0.0)
    {
        match merged.iter_mut().find(|other| is_same(other, line)) {
            Some(other) => {
                other.amount += line.amount;
                other.local_amount += line.local_amount;
            }
            None => merged.push(*line),
        }
    }
    merged
}

fn is_zero(amount: &f64) -> bool {
    *amount == 0.0
}
