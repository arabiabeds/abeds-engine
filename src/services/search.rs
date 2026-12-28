//! The search of this server: how it searches, and what an operator can change while it runs.
//!
//! The Go service writes the same tables, and nothing tells this process about a change. So
//! everything is read again every half minute.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use abeds_db::{fx_rates, suppliers, tax_names};
use abeds_retail::RetailService;
use abeds_search::{FxTable, SearchService, Settings, Setup, SupplierPriority, TaxLabel, TaxLabels, TaxText};
use jiff::{SignedDuration, Timestamp};
use laravel::config::Section;
use laravel::container::singleton;
use laravel::prelude::*;

use crate::config::search::Search;

const DEFAULT_CONCURRENCY: NonZeroUsize = NonZeroUsize::new(20).unwrap();
const DEFAULT_OFFER_CAPACITY: usize = 200_000;
const DEFAULT_KEPT_OFFERS: usize = 500_000;
const DEFAULT_SUPPLIER_TIMEOUT: Duration = Duration::from_secs(8);

/// Starts with an empty setup, in which no client can search yet: see [`reload_setup`].
///
/// No supplier is connected, because the service that will speak to them does not exist yet.
#[singleton]
async fn search(config: Section<Search>) -> laravel::Result<SearchService> {
    Ok(SearchService::new(settings(&config)?, Setup::default()))
}

fn settings(config: &Search) -> laravel::Result<Settings> {
    let or = |number, default| if number == 0 { default } else { number };
    let supplier_timeout = match config.supplier_timeout_ms {
        0 => DEFAULT_SUPPLIER_TIMEOUT,
        ms => Duration::from_millis(ms),
    };
    Ok(Settings {
        candidate_cap: config.candidate_cap,
        candidate_lifetime: lifetime(&config.candidate_cache_ttl)?,
        supplier_timeout,
        concurrency: NonZeroUsize::new(config.fanout_concurrency).unwrap_or(DEFAULT_CONCURRENCY),
        stream_window: Duration::from_millis(config.stream_window_ms),
        offer_capacity: or(config.offer_capacity, DEFAULT_OFFER_CAPACITY),
        kept_offers: or(config.kept_offers, DEFAULT_KEPT_OFFERS),
    })
}

fn lifetime(text: &str) -> laravel::Result<SignedDuration> {
    match text.trim() {
        "" => Ok(SignedDuration::from_mins(2)),
        "0" => Ok(SignedDuration::ZERO),
        text => text
            .parse()
            .ok()
            .filter(|lifetime| !SignedDuration::is_negative(lifetime))
            .ok_or_else(|| {
                let message = format!("SEARCH_CANDIDATE_CACHE_TTL must be a duration such as 2m or 90s, got {text:?}");
                laravel::Error::msg(message)
            }),
    }
}

/// Reads everything an operator can change. A part that cannot be read stays as it was, and the
/// first failure is reported after the others were read.
pub async fn reload_setup(search: Inject<SearchService>) -> laravel::Result<()> {
    let results = [
        search.reload_access().await,
        reload_rates(&search).await,
        reload_priorities(&search).await,
        reload_tax_names(&search).await,
    ];
    results.into_iter().collect()
}

/// Frees what the searches of the last half hour found, those of the agencies too. The memory would be free only when
/// somebody searches again.
pub async fn forget_old(search: Inject<SearchService>, retail: Inject<RetailService>) -> laravel::Result<()> {
    search.forget_old(Timestamp::now());
    retail.forget_old_searches();
    Ok(())
}

pub(super) async fn reload_rates(search: &SearchService) -> laravel::Result<()> {
    let rates = fx_rates::all().await?;
    // Old rates are better than none: without any no two currencies can be compared.
    if rates.is_empty() {
        return Err(laravel::Error::msg("there are no exchange rates"));
    }
    let mut table = FxTable::new(rates.iter().map(|rate| (&*rate.currency_code, rate.per_usd)));
    table.updated_at = rates.iter().map(|rate| rate.updated_at).max();
    search.change(|setup| setup.fx = Arc::new(table));
    Ok(())
}

async fn reload_priorities(search: &SearchService) -> laravel::Result<()> {
    let suppliers = suppliers::all().await?;
    let ranked = suppliers.iter().map(|supplier| (&*supplier.code, supplier.priority));
    let priority = SupplierPriority::new(ranked);
    search.change(|setup| setup.priority = Arc::new(priority));
    Ok(())
}

/// Also puts the names nobody has mapped yet where an operator sees them.
pub async fn reload_tax_names(search: &SearchService) -> laravel::Result<()> {
    let current = search.setup().tax_labels.clone();
    for (supplier_code, name) in current.take_unmapped() {
        tracing::info!(supplier_code, name, "a supplier's tax name is not mapped");
        tax_names::record_unmapped(&supplier_code, &name).await?;
    }

    let mut labels = TaxLabels::default();
    for mapped in tax_names::mapped().await? {
        let label = TaxLabel {
            tax_type: mapped.tax_type.into(),
            category: mapped.category.into(),
            text: TaxText {
                en: mapped.label_en.into(),
                tr: mapped.label_tr.into(),
            },
        };
        labels.insert(&mapped.supplier_code, &mapped.name, label);
    }
    for notice in tax_names::notices().await? {
        labels.insert_notice(&notice.supplier_code, &notice.notice);
    }
    if !labels.is_same(&current) {
        search.change(|setup| setup.tax_labels = Arc::new(labels));
    }
    Ok(())
}
