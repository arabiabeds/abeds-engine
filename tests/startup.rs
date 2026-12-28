//! What the server prepares before it answers, and what is done to its database from outside. Needs the test database: see
//! `parity/test-db`.

use abeds_auth::Clients;
use abeds_foundation::seal::Sealer;
use app::config::platform::SignIn;
use app::services::session_log::SessionLog;
use app::services::sign_in;
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;

/// 32 times the byte 7.
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

fn configure() -> ApplicationBuilder {
    app::testing::configure().with_envs([
        ("API_CLIENTS", "live-key:live-secret:live:Partner::abeds"),
        ("PORTAL_USERS", "op:pw:operator,dev:pw:developer"),
        ("SESSION_SECRET", "synthetic-session-secret"),
        ("SUPPLIER_CREDENTIALS_KEY", KEY),
    ])
}

fn create() -> Application {
    configure().create()
}

fn with_unknown_organization() -> Application {
    configure()
        .with_env("API_CLIENTS", "live-key:live-secret:live:Partner::nobody")
        .create()
}

fn without_credentials_key() -> Application {
    configure().with_env("SUPPLIER_CREDENTIALS_KEY", "").create()
}

#[laravel::test(app = create)]
async fn the_configured_users_and_partners_can_sign_in(app: Application) -> laravel::Result<()> {
    app::prepare().await?;

    let role = db::query!("SELECT role FROM own_portal.portal_users WHERE username = 'op'")
        .scalar::<String>()
        .await?;
    assert_eq!(role.as_deref(), Some("operator"));
    let clients = app.resolve::<Clients>().await;
    assert_eq!(clients.find("live-key").unwrap().organization_id, 1);
    assert!(app.resolve::<SessionLog>().await.0.is_none());
    Ok(())
}

#[laravel::test(app = with_unknown_organization)]
async fn a_partner_of_an_unknown_organization_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("nobody"), "{error}");
}

#[laravel::test(app = without_credentials_key)]
async fn a_missing_credentials_key_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("SUPPLIER_CREDENTIALS_KEY"), "{error}");
}

/// The test database is made from the baseline. Without our own table it is what the Go service leaves behind.
#[laravel::test(app = create)]
async fn the_database_of_the_go_service_is_taken_over_once(app: Application) -> laravel::Result<()> {
    db::query!("DROP TABLE own_portal.migrations").statement().await?;
    for outcome in ["recorded now", "recorded before"] {
        let adopted = app.command("baseline:adopt").await;
        adopted.assert_successful().assert_output_contains(outcome);
    }

    db::query!("DROP TABLE own_portal.migrations").statement().await?;
    db::query!("DELETE FROM own_portal.schema_migrations WHERE file = '0005_search_indexes.sql'")
        .delete()
        .await?;
    let refused = app.command("baseline:adopt").await;
    refused
        .assert_failed()
        .assert_error_output_contains("not at the baseline");
    Ok(())
}

/// It would take the tables of other projects with it, wherever `DATABASE_URL` points.
#[laravel::test(app = create)]
async fn no_command_deletes_all_tables(app: Application) -> laravel::Result<()> {
    // The first one names a database that is not there. Where nothing refuses the command, it fails there and deletes nothing.
    for command in ["migrate:fresh --force --seed --database nowhere", "migrate:fresh"] {
        let refused = app.command(command).await;
        refused.assert_failed().assert_error_output_contains("switched off");
    }
    let users = db::query!("SELECT count(*) FROM own_portal.portal_users").scalar::<i64>();
    assert_eq!(users.await?, Some(0));
    Ok(())
}

fn with_an_unclear_switch() -> Application {
    configure().with_env("BOOKING_RECONCILE", "yes").create()
}

#[laravel::test(app = with_an_unclear_switch)]
async fn a_switch_that_is_neither_on_nor_off_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(
        error.contains(r#"BOOKING_RECONCILE must be on or off, got "yes""#),
        "{error}"
    );
}

/// Agents would find the page of our staff there.
#[test]
#[should_panic(expected = "`GET /login` is registered twice")]
fn a_host_that_two_sites_claim_stops_the_start() {
    let hosts = [
        ("RETAIL_HOST", "agents.example.com"),
        ("SESSION_LOG_HOST", "log.example.com, https://agents.example.com"),
    ];
    configure().with_envs(hosts).create();
}

fn with_cases_for_nobody() -> Application {
    configure()
        .with_envs([
            ("RETAIL_CASES", "on"),
            ("SF_INSTANCE_URL", "https://salesforce.parity.example"),
            ("SF_CLIENT_ID", "client"),
            ("SF_USERNAME", "abeds@parity.example"),
            ("SF_PRIVATE_KEY", ""),
            ("SF_CLIENT_SECRET", "secret"),
            ("SF_PASSWORD", " "),
        ])
        .create()
}

/// Agencies would wait for an answer to something nobody has read.
#[laravel::test(app = with_cases_for_nobody)]
async fn cases_without_a_way_to_sign_in_stop_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("SF_CLIENT_SECRET and SF_PASSWORD"), "{error}");
}

#[laravel::test(app = create)]
async fn a_key_issued_elsewhere_is_picked_up(app: Application) -> laravel::Result<()> {
    app::prepare().await?;
    let clients = app.resolve::<Clients>().await;
    issue("issued-key").await?;

    assert!(clients.find("issued-key").is_none());
    app.tick("reload-issued-keys").await?;
    assert_eq!(clients.find("issued-key").unwrap().name, "Issued");
    Ok(())
}

#[laravel::test(app = create)]
async fn an_issued_key_works_from_the_first_request(app: Application) -> laravel::Result<()> {
    sign_in::seed_portal_users(laravel::config().section::<SignIn>()).await?;
    issue("early-key").await?;

    app::prepare().await?;
    assert!(app.resolve::<Clients>().await.find("early-key").is_some());
    Ok(())
}

/// Issues a partner key the way another process does: in the database only.
async fn issue(key: &str) -> laravel::Result<()> {
    let (nonce, secret) = Sealer::new(KEY)?.seal_parts(b"issued-secret");
    db::query!(
        "INSERT INTO own_portal.api_credentials
             (organization_id, portal_user_id, name, api_key, secret_nonce, secret_ciphertext, mode)
         SELECT 1, id, 'Issued', {key}, {nonce}, {secret}, 'test'
         FROM own_portal.portal_users WHERE username = 'dev'"
    )
    .insert()
    .await?;
    Ok(())
}
