//! The application the tests run against.

use abeds_auth::api_clients;
use abeds_auth::client::Clients;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// Seals the credentials of suppliers and the holds of the tests: 32 times the byte 7. No real one is sealed with it.
pub const CREDENTIALS_KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

/// Mail, cache, queue and the rest work inside the process. Only the database is a real one: the
/// test container's, where what a test writes is rolled back when it ends.
pub fn configure() -> ApplicationBuilder {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("AI_API_URL", ""),
            ("APP_DEBUG", "true"),
            ("BCRYPT_ROUNDS", "4"),
            ("BROADCAST_CONNECTION", "discard"),
            ("CACHE_STORE", "memory"),
            // No test may charge a card, whatever keys `.env` has.
            ("CHECKOUT_PROCESSING_CHANNEL_ID", ""),
            ("CHECKOUT_PUBLIC_KEY", ""),
            ("CHECKOUT_SECRET_KEY", ""),
            ("CHECKOUT_WEBHOOK_SECRET", ""),
            // Whatever `.env` names, a test reaches only the test container: see parity/test-db.
            ("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/abeds_test"),
            ("FEATURE_STORE", "memory"),
            ("IMAGE_CDN_MODE", "off"),
            ("INERTIA_SSR", "false"),
            ("MAIL_MAILER", "log"),
            ("MAILGUN_API_KEY", ""),
            ("OTEL_SDK_DISABLED", "true"),
            ("PAYMENT_GATEWAY", ""),
            ("QUEUE_CONNECTION", "sync"),
            ("RETAIL_CASES", "off"),
            ("SEARCH_ENGINE", "database"),
            ("SESSION_DRIVER", "memory"),
            ("SESSION_LOG_DIR", "off"),
            ("SMS_SENDER", "log"),
            ("STRIPE_PUBLISHABLE_KEY", ""),
            ("STRIPE_SECRET_KEY", ""),
            ("SUPPLIER_CREDENTIALS_KEY", CREDENTIALS_KEY),
            ("WORKFLOW_STORE", "memory"),
        ])
        .refresh_database()
}

/// Stores partner keys, in the form of `API_CLIENTS`. They work once the server is [prepared](crate::prepare).
pub async fn store_partner_keys(records: &str) -> laravel::Result<()> {
    let clients = laravel::resolve::<Clients>().await?;
    api_clients::import(&clients, records, false).await?;
    Ok(())
}
