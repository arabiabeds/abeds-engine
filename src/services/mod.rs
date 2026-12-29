//! The services built from the configuration, each once per process.
//!
//! A function marked `#[singleton]` registers what it returns, so nothing calls it by name: a
//! handler or a tick asks for the type.

pub mod bookings;
pub mod exchange_rates;
pub mod mailgun;
pub mod mapping;
pub mod partner_api;
pub mod payments;
pub mod photos;
pub mod registry;
pub mod retail;
pub mod salesforce;
pub mod search;
pub mod session_log;
pub mod sign_in;
pub mod webhooks;

/// The value of a setting that is `on` or `off`, or one of the words that the Go service takes for them. A word that is neither is an error: somebody meant one of
/// them, and guessing wrong would either leave work undone or do it in two services at once.
fn is_on(name: &str, word: &str) -> laravel::Result<bool> {
    match &*word.trim().to_ascii_lowercase() {
        "on" | "1" | "true" | "yes" | "y" => Ok(true),
        "off" | "0" | "false" | "no" | "n" => Ok(false),
        word => Err(laravel::Error::msg(format!("{name} must be on or off, got {word:?}"))),
    }
}
