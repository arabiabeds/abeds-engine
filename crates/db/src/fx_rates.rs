//! `own_portal.fx_rates`: what one US dollar buys.

use std::collections::BTreeMap;

use jiff::Timestamp;
use laravel::Result;
use laravel::db;

#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct FxRate {
    pub currency_code: String,
    pub per_usd: f64,
    pub updated_at: Timestamp,
}

/// Every rate that can be used. An empty answer means that no price can be converted; a caller that
/// starts up with it should refuse to.
pub async fn all() -> Result<Vec<FxRate>> {
    db::query!(
        "SELECT upper(btrim(currency_code)) AS currency_code, rate_per_usd::float8 AS per_usd, updated_at
         FROM own_portal.fx_rates
         WHERE btrim(currency_code) <> '' AND rate_per_usd > 0
         ORDER BY 1"
    )
    .select_as()
    .await
}

/// Writes new rates and returns how many the table took.
///
/// Only a currency that is in the table gets one. Which currencies we work with is an operator's
/// decision, and a source knows far more of them. A rate of 0 or less is no rate and is left out.
pub async fn update(per_usd: &BTreeMap<String, f64>, source: &str, as_of: Timestamp) -> Result<u64> {
    let usable: BTreeMap<_, _> = per_usd.iter().filter(|(_, rate)| **rate > 0.0).collect();
    let rates = serde_json::to_string(&usable)?;
    db::query!(
        "UPDATE own_portal.fx_rates f SET rate_per_usd = v.value::numeric, source = {source}, updated_at = {as_of}
         FROM jsonb_each_text({rates}::text::jsonb) v
         WHERE f.currency_code = v.key"
    )
    .update()
    .await
}
