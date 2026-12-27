//! What a booking costs us.
//!
//! The client pays the price of the hold, and our cost is that price less our margin. An operator
//! writes the margin down as rules. Exactly one rule decides: the one with the highest priority, among
//! equals the one with the narrower scope. Margins never add up, so a supplier with a rule of 20 % has
//! 20 % and not 20 % on top of the house's 15 %.
//!
//! Without a rule there is no cost, and without a cost no booking: a guess could not be told from a
//! right number once it is in the ledger.

use std::cmp::Reverse;

use abeds_db::markup_rules::MarkupRule;
use serde::Serialize;

use crate::amounts::round4;

/// What is sold, as far as a rule can ask about it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sale<'a> {
    pub supplier_code: &'a str,
    /// The API key of the client; empty for the portal.
    pub client_id: &'a str,
    pub property_id: &'a str,
    pub room_id: &'a str,
    pub currency: &'a str,
    pub price: f64,
}

/// The cost, and how it came about. It is stored next to the booking in this form, which the Go service
/// writes too.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Cost {
    #[serde(rename = "net_cost", skip_serializing_if = "is_zero")]
    pub amount: f64,
    sale_price: f64,
    #[serde(skip_serializing_if = "is_zero")]
    markup_amount: f64,
    /// The margin as a part of the cost, whatever the rule is measured against.
    #[serde(skip_serializing_if = "is_zero")]
    markup_percentage: f64,
    applied_rules: [String; 1],
    currency: String,
    /// The rule is measured against the sale price, so nothing had to be inverted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    factor_exact: bool,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum NoCost {
    #[error("no enabled markup rule matches")]
    NoRule,
    /// A cost below zero or above the price is a mistake in the rule.
    #[error("markup rule {rule} makes a cost of {cost} out of a price of {price}")]
    Impossible { rule: String, cost: f64, price: f64 },
}

impl Cost {
    pub fn of(sale: &Sale, rules: &[MarkupRule]) -> Result<Self, NoCost> {
        let matching = rules.iter().filter(|rule| matches(rule, sale));
        // The id decides last, so that two equal rules give the same answer every time.
        let rule = matching.min_by_key(|rule| (Reverse(rule.priority), Reverse(width(rule)), &rule.id));
        let rule = rule.ok_or(NoCost::NoRule)?;

        // One multiplication with this factor. Taking the percentage off the price instead can change
        // the last digit of the cost.
        let is_of_sale = rule.basis == "sale";
        let factor = if is_of_sale {
            1.0 - rule.percentage / 100.0
        } else {
            1.0 / (1.0 + rule.percentage / 100.0)
        };
        let cost = (sale.price - rule.fixed_amount) * factor;
        if !(0.0..=sale.price).contains(&cost) {
            return Err(NoCost::Impossible {
                rule: rule.id.clone(),
                cost,
                price: sale.price,
            });
        }
        let margin = sale.price - cost;
        Ok(Self {
            amount: round4(cost),
            sale_price: sale.price,
            markup_amount: round4(margin),
            markup_percentage: if cost == 0.0 { 0.0 } else { margin / cost * 100.0 },
            applied_rules: [rule.id.clone()],
            currency: sale.currency.to_owned(),
            factor_exact: is_of_sale,
        })
    }
}

/// A rule with a currency is about prices in that currency only, which is also what its fixed amount is
/// in.
fn matches(rule: &MarkupRule, sale: &Sale) -> bool {
    let is_of_currency = rule.currency.is_empty() || rule.currency == sale.currency;
    is_of_currency
        && match rule.scope.as_str() {
            "global" => true,
            "supplier" => rule.target_id == sale.supplier_code,
            "client" => rule.target_id == sale.client_id,
            "property" => rule.target_id == sale.property_id,
            "room" => rule.target_id == sale.room_id,
            _ => false,
        }
}

/// Higher for a narrower scope.
fn width(rule: &MarkupRule) -> u8 {
    match rule.scope.as_str() {
        "room" => 5,
        "property" => 4,
        "client" => 3,
        "supplier" => 2,
        _ => 1,
    }
}

fn is_zero(amount: &f64) -> bool {
    *amount == 0.0
}

#[cfg(test)]
mod tests {
    use abeds_foundation::json;

    use super::*;

    const SALE: Sale = Sale {
        supplier_code: "juniper",
        client_id: "key",
        property_id: "jp:1",
        room_id: "r",
        currency: "SAR",
        price: 619.06,
    };

    fn rule(id: &str, scope: &str, target: &str, percentage: f64) -> MarkupRule {
        MarkupRule {
            id: id.into(),
            scope: scope.into(),
            target_id: target.into(),
            basis: "sale".into(),
            percentage,
            ..Default::default()
        }
    }

    fn decides(rules: &[MarkupRule]) -> String {
        Cost::of(&SALE, rules).unwrap().applied_rules[0].clone()
    }

    #[test]
    fn the_house_margin_is_a_part_of_the_price() {
        let cost = Cost::of(&SALE, &[rule("house", "global", "", 15.0)]).unwrap();
        assert_eq!(
            String::from_utf8(json::to_vec(&cost).unwrap()).unwrap(),
            r#"{"net_cost":526.201,"sale_price":619.06,"markup_amount":92.859,"markup_percentage":17.64705882352942,"applied_rules":["house"],"currency":"SAR","factor_exact":true}"#
        );
    }

    #[test]
    fn a_margin_on_the_cost_is_inverted() {
        let rule = MarkupRule {
            basis: String::new(),
            fixed_amount: 19.06,
            ..rule("net", "global", "", 25.0)
        };
        let cost = Cost::of(&SALE, &[rule]).unwrap();
        assert_eq!((cost.amount, cost.factor_exact), (480.0, false));
    }

    #[test]
    fn one_rule_decides() {
        let house = rule("house", "global", "", 15.0);
        let supplier = rule("supplier", "supplier", "juniper", 20.0);
        let property = rule("property", "property", "jp:1", 10.0);
        let first = MarkupRule {
            priority: 1,
            ..rule("first", "global", "", 5.0)
        };
        assert_eq!(
            decides(&[house.clone(), supplier.clone(), property.clone(), first]),
            "first"
        );
        assert_eq!(decides(&[house.clone(), supplier.clone(), property]), "property");
        assert_eq!(decides(&[house.clone(), supplier]), "supplier");
        assert_eq!(decides(&[house.clone(), rule("a", "global", "", 1.0)]), "a");
        let others = [
            rule("s", "supplier", "iol", 1.0),
            rule("c", "client", "other", 1.0),
            rule("r", "room", "other", 1.0),
            rule("w", "word", "", 1.0),
            MarkupRule {
                currency: "USD".into(),
                ..rule("usd", "room", "r", 1.0)
            },
        ];
        assert_eq!(Cost::of(&SALE, &others), Err(NoCost::NoRule));
        assert_eq!(decides(&[&others[..], &[house]].concat()), "house");
    }

    #[test]
    fn a_rule_cannot_make_an_impossible_cost() {
        let fixed = |fixed_amount| MarkupRule {
            fixed_amount,
            ..rule("fixed", "global", "", 15.0)
        };
        for amount in [1000.0, -1000.0] {
            let cost = Cost::of(&SALE, &[fixed(amount)]);
            assert!(matches!(cost, Err(NoCost::Impossible { .. })), "{cost:?}");
        }
    }
}
