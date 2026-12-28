//! `own_portal.markup_rules`: which margin we have on what we sell.

use laravel::Result;
use laravel::db;

/// One rule, as an operator wrote it. What the words mean is for the booking to say.
#[derive(Clone, Debug, Default, PartialEq, db::FromRow)]
pub struct MarkupRule {
    pub id: String,
    /// `global`, `supplier`, `client`, `property` or `room`, and the code or id it is about.
    pub scope: String,
    pub target_id: String,
    /// `sale` when the percentage is a part of the sale price, empty when it is a part of the cost.
    pub basis: String,
    pub percentage: f64,
    pub fixed_amount: f64,
    /// Only prices in this currency; empty for all.
    pub currency: String,
    pub priority: i64,
}

/// Every rule that is switched on, in no order.
pub async fn enabled() -> Result<Vec<MarkupRule>> {
    db::query!(
        "SELECT rule_id AS id, scope, coalesce(target_id, '') AS target_id, coalesce(basis, '') AS basis,
                percentage::float8 AS percentage, fixed_amount::float8 AS fixed_amount,
                coalesce(currency, '')::text AS currency, priority::bigint AS priority
         FROM own_portal.markup_rules WHERE enabled"
    )
    .select_as()
    .await
}
