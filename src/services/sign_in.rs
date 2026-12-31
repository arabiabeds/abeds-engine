//! What signing in needs: the session key, the portal and retail sign-in, and the partner keys with their access tokens.
//!
//! Portal and retail are built from one `SESSION_SECRET`; retail derives its own key from it.

use std::sync::Arc;

use abeds_auth::access_token::Signer;
use abeds_auth::accounts::Accounts;
use abeds_auth::client::{Clients, SupplierRules};
use abeds_auth::portal::{self, Portal, UserRecord};
use abeds_auth::retail::Retail;
use abeds_auth::session::SessionKey;
use abeds_foundation::seal::Sealer;
use abeds_search::SearchService;
use async_trait::async_trait;
use jiff::SignedDuration;
use laravel::config::Section;
use laravel::container::singleton;
use laravel::prelude::*;
use laravel::rate_limit::Limit;

use super::is_on;
use crate::config::partner_api::PartnerApi;
use crate::config::platform::SignIn;

/// One key for the whole process: without a secret it is random, and a second one would not accept
/// the sessions of the first.
#[singleton]
async fn session_key(config: Section<SignIn>) -> laravel::Result<SessionKey> {
    Ok(SessionKey::new(&config.session_secret))
}

#[singleton]
async fn sealer(config: Section<SignIn>) -> laravel::Result<Sealer> {
    let key = config.credentials_key.as_deref();
    let key = key.ok_or_else(|| laravel::Error::msg("SUPPLIER_CREDENTIALS_KEY is not set"))?;
    Ok(Sealer::new(key.trim())?)
}

#[singleton]
async fn portal(key: Inject<SessionKey>) -> laravel::Result<Portal> {
    Ok(Portal::new(SessionKey::clone(&key), serves_https()))
}

#[singleton]
async fn retail(key: Inject<SessionKey>) -> laravel::Result<Retail> {
    Ok(Retail::new(&key, serves_https()))
}

/// The supplier rules, which the search has.
struct SearchRules(Arc<SearchService>);

#[async_trait]
impl SupplierRules for SearchRules {
    async fn reload(&self) -> laravel::Result<()> {
        self.0.reload_access().await
    }

    fn are_loaded(&self) -> bool {
        self.0.setup().access.is_some()
    }
}

/// The partner keys. There are none before the first [`reload_partner_keys`].
#[singleton]
async fn clients(
    config: Section<SignIn>,
    api: Section<PartnerApi>,
    sealer: Inject<Sealer>,
    search: Inject<SearchService>,
) -> laravel::Result<Clients> {
    let clients = Clients::stored(Sealer::clone(&sealer));
    let mut clients = clients.under(Arc::new(SearchRules(search.into())));
    if let Some(signer) = token_signer(&config)? {
        clients = clients.with_tokens(signer);
    }
    Ok(match api.requests_per_minute {
        0 => clients,
        requests => clients.limited_to(Limit::per_minute(requests)),
    })
}

/// `None` where access tokens are switched off.
fn token_signer(config: &SignIn) -> laravel::Result<Option<Signer>> {
    // Also a wrong lifetime or key of tokens that are off would stop the next start with them, so it is told now.
    let lifetime = config.token_lifetime.trim();
    let lifetime: SignedDuration = lifetime.parse().map_err(|_| {
        let message = format!("PARTNER_TOKEN_TTL must be a duration such as 1h or 90m, got {lifetime:?}");
        laravel::Error::msg(message)
    })?;
    let signer = match config.token_key.trim() {
        "" => Signer::with_shared_key(config.credentials_key.as_deref().unwrap_or_default(), lifetime),
        key => Signer::new(key.as_bytes(), lifetime),
    };
    let signer = signer?;
    Ok(is_on("PARTNER_OAUTH", &config.access_tokens)?.then_some(signer))
}

#[singleton]
async fn accounts(clients: Inject<Clients>, sealer: Inject<Sealer>) -> laravel::Result<Accounts> {
    Ok(Accounts::new(clients.into(), Sealer::clone(&sealer)))
}

/// Creates the configured portal users in a database that has none.
pub async fn seed_portal_users(config: &SignIn) -> laravel::Result<()> {
    let users = UserRecord::parse_all(&config.portal_users)?;
    let created = portal::seed(&users, &abeds_db::organizations::ids_by_slug().await?).await?;
    if created > 0 {
        tracing::info!(created, "portal users created from PORTAL_USERS");
    }
    Ok(())
}

/// Reads the partner keys again. Another process may have changed one.
pub async fn reload_partner_keys(clients: Inject<Clients>) -> laravel::Result<()> {
    clients.reload().await
}

/// Whether browsers come over HTTPS, and cookies get the `Secure` flag. Production always counts as HTTPS: a wrong or missing
/// `APP_URL` must not quietly take the flag away.
pub(super) fn serves_https() -> bool {
    let app = &laravel::config().app;
    app.env.is_production() || app.url.to_ascii_lowercase().starts_with("https://")
}
