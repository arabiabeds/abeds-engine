//! How this server searches. The variables and their defaults are the Go service's; only `SEARCH_KEPT_OFFERS` is our own.

use laravel::config::Section;

#[derive(Clone, Section)]
pub struct Search {
    /// How many hotels of a place are priced. Every one of them costs supplier calls.
    #[env("SEARCH_CANDIDATE_CAP", default = 1000)]
    pub candidate_cap: i64,

    /// How long the hotels of a place are remembered, such as `2m` or `90s`; `0` turns that off.
    #[env("SEARCH_CANDIDATE_CACHE_TTL", default = "2m")]
    pub candidate_cache_ttl: String,

    /// How long a supplier gets.
    #[env("SUPPLIER_TIMEOUT_MS", default = 8000)]
    pub supplier_timeout_ms: u64,

    /// How many supplier calls of one search are open at a time; `0` for the default.
    #[env("SEARCH_FANOUT_CONCURRENCY", default = 20)]
    pub fanout_concurrency: usize,

    /// The shortest time between two pages of a streamed search.
    #[env("SEARCH_PROGRESSIVE_WINDOW_MS", default = 250)]
    pub stream_window_ms: u64,

    /// How many offers can be quoted at a time, over all searches; `0` for the default of 200,000.
    #[env("SEARCH_OFFER_REGISTRY_CAPACITY", default = 0)]
    pub offer_capacity: usize,

    /// How many offers the searches hold that are kept for their next page: the portal's together, and those of the
    /// agencies together. A thousand take about 1.2 MB. Beyond it the oldest search goes before its time. `0` for the
    /// default of 500,000.
    #[env("SEARCH_KEPT_OFFERS", default = 0)]
    pub kept_offers: usize,

    /// Where the exchange rates come from; `off` leaves them as they are in the database.
    #[env("FX_RATES_URL", default = "https://open.er-api.com/v6/latest/USD")]
    pub fx_rates_url: String,
}
