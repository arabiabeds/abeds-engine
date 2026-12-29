//! The REST side of v1.
//!
//! ```text
//! request -> gateway    path, preflight, headers, compression, log
//!         -> router     one route per endpoint, `no such endpoint` for the rest
//!         -> guard      who is calling, and whether they bought the module
//!         -> session    the session log, for the endpoints that take part in it
//!         -> handler    input -> work -> output
//! ```
//!
//! Partners' clients were written against the Go service, so its answers to odd requests are part of
//! the contract too: a wrong method is a 404, a double slash is a redirect, an unreadable number in
//! a query string counts as not sent. axum answers most of these differently, which is why its own
//! extractors for queries and JSON bodies are not used here.
//!
//! One rule is left to whoever adds a route: the Go service looks at path and method together, axum
//! at the path first. `/bookings/quote` only takes a `POST`, so a `GET` there is a booking with the
//! id `quote`, and the route has to say so.

pub mod booking;
pub mod change;
pub mod content;
pub mod gateway;
pub mod geography;
pub mod guard;
pub mod input;
pub mod messaging;
pub mod meta;
pub mod oauth;
pub mod output;
pub mod search;
pub mod session;
pub mod webhooks;

/// Whether an address is one of the partner API's, also one that does not exist.
#[must_use]
pub fn belongs_here(path: &str) -> bool {
    path == "/health" || ["/client/v1/", "/api/v1/"].iter().any(|api| path.starts_with(api))
}
