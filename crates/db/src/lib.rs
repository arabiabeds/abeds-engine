//! The only place with SQL against `own_portal`.
//!
//! A function that writes money takes the transaction as an argument: outside one, the framework
//! repeats a statement after a lost connection, writes included. The caller opens the transaction
//! and commits it, so what belongs together (a reservation, a booking, its ledger rows) is written
//! together.
//!
//! The Go service writes the same tables while both run. Statements, lock order ([`credit`]) and
//! the text a number is bound as ([`Money`]) follow it.

mod amenities;
pub mod api_credentials;
pub mod attempts;
pub mod baseline;
pub mod batch_runs;
pub mod booking_changes;
pub mod booking_lines;
pub mod booking_room;
pub mod bookings;
pub mod cancellations;
pub mod canonical_merges;
pub mod canonical_splits;
pub mod catalogue_facts;
pub mod change_requests;
pub mod client_links;
pub mod clients;
pub mod connections;
pub mod creates;
pub mod credit;
pub mod destination_proposals;
pub mod destinations;
pub mod follow_ups;
pub mod fx_rates;
pub mod geography;
pub mod holds;
pub mod hotel_candidates;
pub mod hotel_proposals;
pub mod hotels;
pub mod image_cdn;
pub mod incidents;
pub mod internal_tokens;
pub mod mapping_imports;
pub mod mapping_proposals;
pub mod mapping_stats;
pub mod market;
pub mod markup_rules;
pub mod matching_audits;
pub mod messages;
mod money;
pub mod notifications;
pub mod open_buildings;
pub mod open_places;
pub mod operator_actions;
pub mod organizations;
mod outline_parts;
pub mod partner_events;
pub mod partner_keys;
mod password_hash;
mod pattern;
pub mod photo_hashes;
pub mod portal_users;
pub mod price_disputes;
pub mod properties;
pub mod property_evidence;
pub mod regions;
pub mod retail_agencies;
pub mod retail_bookings;
pub mod retail_cancellations;
pub mod retail_cases;
pub mod retail_disputes;
pub mod retail_invoices;
pub mod retail_ledger;
pub mod retail_logos;
pub mod retail_notifications;
pub mod retail_offers;
pub mod retail_payments;
pub mod retail_reports;
pub mod retail_settings;
pub mod retail_support;
pub mod retail_users;
pub mod room_cancellations;
pub mod room_candidates;
pub mod room_proposals;
pub mod room_settlements;
pub mod rooms;
pub mod stats;
pub mod subjects;
pub mod suggestions;
pub mod supplier_access;
pub mod supplier_accounts;
pub mod supplier_profiles;
pub mod supplier_terms;
pub mod suppliers;
pub mod tax_names;
mod text_array;
mod to_the_end;
pub mod webhooks;
pub mod zone_candidates;

pub use amenities::AmenityDictionary;
/// Starts a task that can use the database. One started with `tokio::spawn` cannot: the framework
/// finds its connections through the task it runs in.
pub use laravel::task::spawn;
pub use laravel::{Error, Result};
pub use money::Money;
pub use password_hash::PasswordHash;
pub use to_the_end::to_the_end;

// Embedded in the binary at compile time, like the schema below; `build.rs` watches both.
laravel::db::migrations!(pub fn migrations = "database/migrations");

/// The baseline schema a new database starts from. A database the Go service built must go through
/// [`baseline::adopt`] first, or the framework loads this schema into it.
#[must_use]
pub fn schema() -> laravel::db::SchemaDumps {
    laravel::db::schema!("database/schema")
}

/// Fails when the database does not answer.
pub async fn ping() -> Result<()> {
    laravel::db::query!("SELECT 1").select().await.map(drop)
}
