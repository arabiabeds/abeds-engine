//! What signing in needs: the session key, the portal and retail sign-in, and the partner keys.
//!
//! Portal and retail are built from one `SESSION_SECRET`; retail derives its own key from it.

use abeds_auth::Clients;
use abeds_auth::accounts::Accounts;
use abeds_auth::client::ClientRecord;
use abeds_auth::portal::{self, Portal, UserRecord};
use abeds_auth::retail::Retail;
use abeds_auth::session::SessionKey;
use abeds_foundation::seal::Sealer;
use laravel::config::Section;
use laravel::container::singleton;
use laravel::prelude::*;
use laravel::rate_limit::Limit;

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

/// The configured partner keys. The issued ones are added by [`reload_issued_keys`]. An
/// organization that does not exist stops the start.
#[singleton]
async fn clients(config: Section<SignIn>, api: Section<PartnerApi>) -> laravel::Result<Clients> {
    let slugs = abeds_db::organizations::ids_by_slug().await?;
    let configured = ClientRecord::parse_all(&config.api_clients)?
        .into_iter()
        .map(|client| client.resolve(&slugs));
    let clients = Clients::new(configured.collect::<Result<Vec<_>, _>>()?);
    Ok(match api.requests_per_minute {
        0 => clients,
        requests => clients.limited_to(Limit::per_minute(requests)),
    })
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

/// Reads the keys issued in the portal again. Another process may have issued or disabled one.
pub async fn reload_issued_keys(clients: Inject<Clients>, sealer: Inject<Sealer>) -> laravel::Result<()> {
    clients.reload_issued(&sealer).await
}

/// Whether browsers come over HTTPS, and cookies get the `Secure` flag. Production always counts as HTTPS: a wrong or missing
/// `APP_URL` must not quietly take the flag away.
pub(super) fn serves_https() -> bool {
    let app = &laravel::config().app;
    app.env.is_production() || app.url.to_ascii_lowercase().starts_with("https://")
}
