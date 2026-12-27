//! Keeps the exchange rates current. Every price that is shown in another currency than the supplier's
//! is converted with them.
//!
//! The Go service refreshes the same table from the same source. Both write the source's own numbers
//! and its own time, so it does not matter which of them comes last, or how many servers do this.

use std::collections::BTreeMap;
use std::time::Duration;

use abeds_db::fx_rates;
use abeds_search::SearchService;
use jiff::Timestamp;
use laravel::config::Section;
use laravel::http::client;
use laravel::prelude::*;
use serde::Deserialize;

use super::search::reload_rates;
use crate::config::search::Search;

const PATIENCE: Duration = Duration::from_secs(15);

/// The answer of ExchangeRate-API's open endpoint: what one dollar buys in some 160 currencies.
#[derive(Deserialize)]
struct Answer {
    result: String,
    base_code: String,
    rates: BTreeMap<String, f64>,
    time_last_update_unix: i64,
}

/// Fetches the rates, stores them and lets this server search with them at once. After a failure the
/// old ones stay: a rate of yesterday is better than none.
pub async fn refresh(config: Section<Search>, search: Inject<SearchService>) -> laravel::Result<()> {
    let source = config.fx_rates_url.trim();
    if source == "off" {
        return Ok(());
    }
    let answer: Answer = client::get(source)
        .timeout(PATIENCE)
        .ensure_successful()
        .await?
        .json()?;
    // Rates of another base would make every price wrong and still look like rates.
    if answer.result != "success" || answer.base_code != "USD" {
        let message = format!(
            "the source of the exchange rates answers {:?} for {:?}",
            answer.result, answer.base_code
        );
        return Err(laravel::Error::msg(message));
    }
    let as_of = Timestamp::from_second(answer.time_last_update_unix)?;
    let updated = fx_rates::update(&answer.rates, source, as_of).await?;
    if updated == 0 {
        return Err(laravel::Error::msg("the source has no rate for any of our currencies"));
    }
    reload_rates(&search).await?;
    tracing::info!(updated, %as_of, "the exchange rates are up to date");
    Ok(())
}
