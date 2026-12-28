//! What this process has done and what it holds, in the text format of Prometheus.

use abeds_db::connections;
use abeds_foundation::metrics::{Reading, text};
use abeds_search::SearchService;
use jiff::Timestamp;
use laravel::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use laravel::prelude::*;

pub async fn show(search: Inject<SearchService>) -> laravel::Result<Response> {
    let gauge = |name, help, value| Reading {
        name,
        help,
        kind: "gauge",
        value,
    };
    let offers = search.offer_stats(Timestamp::now());
    let connections = connections::count().await?;
    let database = &laravel::config().database;
    let pool = database
        .connections
        .get(&database.default)
        .map_or(0, |pool| pool.max_connections);

    let mut readings = vec![
        gauge(
            "abeds_offer_registry_entries",
            "Offers in memory that can be quoted.",
            offers.offers as u64,
        ),
        gauge(
            "abeds_offer_registry_capacity",
            "How many offers the memory has room for.",
            offers.capacity as u64,
        ),
        Reading {
            name: "abeds_offer_registry_live_evicted_total",
            help: "Offers dropped before they expired, because there was no room. Whoever quotes one is refused.",
            kind: "counter",
            value: offers.live_evicted,
        },
        gauge(
            "abeds_db_pool_acquired_conns",
            "Connections to the database at work.",
            connections.acquired.unsigned_abs(),
        ),
        gauge(
            "abeds_db_pool_idle_conns",
            "Connections to the database that wait for work.",
            connections.idle.unsigned_abs(),
        ),
        gauge(
            "abeds_db_pool_max_conns",
            "How many connections to the database there may be.",
            pool.into(),
        ),
    ];
    if let Some(memory) = resident_memory().await {
        let name = "process_resident_memory_bytes";
        readings.push(gauge(name, "Memory that this process holds.", memory));
    }
    let headers = [
        (CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8"),
        (CACHE_CONTROL, "no-store"),
    ];
    Ok((headers, text(&readings)).into_response())
}

/// `None` where the system does not tell it in this file, as on a Mac.
async fn resident_memory() -> Option<u64> {
    let status = tokio::fs::read_to_string("/proc/self/status").await.ok()?;
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kilobytes: u64 = line.trim().trim_end_matches(" kB").parse().ok()?;
    Some(kilobytes * 1024)
}
