//! What the server prepares before it answers, and what is done to its database from outside. Needs the test database: see
//! `parity/test-db`.

use abeds_auth::{Clients, api_clients};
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
        ("PORTAL_USERS", "op:pw:operator,dev:pw:developer"),
        ("SESSION_SECRET", "synthetic-session-secret"),
        ("SUPPLIER_CREDENTIALS_KEY", KEY),
        ("API_CLIENTS", ""),
    ])
}

fn create() -> Application {
    configure().create()
}

/// Two partners, as they stand in the setting that held them before the table.
const RECORDS: &str = "live-key:live-secret:live:Partner:search|booking:abeds; test-key:test-secret:test";

fn with_records() -> Application {
    configure().with_env("API_CLIENTS", RECORDS).create()
}

fn without_credentials_key() -> Application {
    configure().with_env("SUPPLIER_CREDENTIALS_KEY", "").create()
}

#[laravel::test(app = create)]
async fn the_configured_users_and_the_stored_partners_can_sign_in(app: Application) -> laravel::Result<()> {
    app::testing::store_partner_keys(RECORDS).await?;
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

/// The partners who stand in the setting only are refused until somebody copies them.
#[laravel::test(app = with_records)]
async fn the_keys_of_the_setting_are_copied_once_and_by_hand(app: Application) -> laravel::Result<()> {
    app::prepare().await?;
    let clients = app.resolve::<Clients>().await;
    assert!(!clients.has_partner());

    let tried = app.command("partner-keys:import --dry-run").await;
    tried
        .assert_successful()
        .assert_output_contains("To copy: live-key, test-key");
    tried.assert_output_contains("Live keys of no client, whose live bookings are refused: live-key");
    assert!(!tried.output().contains("secret"), "{}", tried.output());
    clients.reload().await?;
    assert!(!clients.has_partner(), "a dry run writes nothing");

    let copied = app.command("partner-keys:import").await;
    copied
        .assert_successful()
        .assert_output_contains("Copied: live-key, test-key");
    clients.reload().await?;
    let live = clients.find("live-key").unwrap();
    assert_eq!(
        (live.secret.expose(), &*live.name, live.organization_id),
        ("live-secret", "Partner", 1)
    );
    assert_eq!(live.modules.to_names().unwrap(), ["search", "booking"]);
    let test = clients.find("test-key").unwrap();
    assert_eq!((&*test.name, test.modules.to_names()), ("test-key", None));
    let events = db::query!("SELECT count(*) FROM own_portal.api_credential_events WHERE action = 'imported'");
    assert_eq!(events.scalar::<i64>().await?, Some(2));

    let again = app.command("partner-keys:import").await;
    again
        .assert_successful()
        .assert_output_contains("There already: live-key, test-key");

    // An operator's change stands.
    db::query!("UPDATE own_portal.api_credentials SET name = 'Renamed', updated_at = now() WHERE api_key = 'live-key'")
        .update()
        .await?;
    let kept = app.command("partner-keys:import").await;
    kept.assert_successful()
        .assert_output_contains("left as they are: live-key");

    // Any other difference is somebody else's work, and nobody here can say which of the two is right.
    db::query!("UPDATE own_portal.api_credentials SET mode = 'live', status = 'revoked' WHERE api_key = 'test-key'")
        .update()
        .await?;
    let refused = app.command("partner-keys:import").await;
    refused
        .assert_failed()
        .assert_error_output_contains("test-key (mode, disabled)");
    Ok(())
}

/// Half of the partners would be in the table, and the others would be looked for in vain.
#[laravel::test(app = create)]
async fn an_import_takes_all_or_nothing(app: Application) -> laravel::Result<()> {
    let clients = app.resolve::<Clients>().await;
    for (records, reason) in [
        ("", "nothing to import"),
        (" ; ", "nothing to import"),
        ("\"a:b:live\"", "quote character"),
        ("good:secret:live;bad:hidden:live:Partner::nobody", "nobody"),
        ("good:secret:live;bad:hidden:live:Partner::999", "organization 999"),
        ("good:secret:live;bad:hidden:liv", "neither \"live\" nor \"test\""),
        ("good:secret:live;bad:hidden:live:Partner:serach", "unrecognized module"),
        ("good:secret:live;good:hidden:live", "duplicate"),
        ("good:secret:live;bad:hidden", "record 2 has 2"),
    ] {
        let error = api_clients::import(&clients, records, false)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{records:?}: {error}");
        assert!(!error.contains("hidden") && !error.contains("serach"), "{error}");
    }
    let long = format!("good:secret:live;{}:hidden:live", "k".repeat(129));
    let error = api_clients::import(&clients, &long, false)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("128"), "{error}");
    let stored = db::query!("SELECT count(*) FROM own_portal.api_credentials").scalar::<i64>();
    assert_eq!(stored.await?, Some(0));
    Ok(())
}

/// One damaged row costs one partner. When nothing can be opened, the key of this server is the wrong one, and what works
/// goes on.
#[laravel::test(app = create)]
async fn a_key_that_cannot_be_opened_is_left_out_alone(app: Application) -> laravel::Result<()> {
    app::testing::store_partner_keys(RECORDS).await?;
    app::prepare().await?;
    let clients = app.resolve::<Clients>().await;
    db::query!("UPDATE own_portal.api_credentials SET secret_ciphertext = '\\x00' WHERE api_key = 'live-key'")
        .update()
        .await?;
    clients.reload().await?;
    assert!(clients.find("live-key").is_none() && clients.find("test-key").is_some());

    db::query!("UPDATE own_portal.api_credentials SET secret_ciphertext = '\\x00'")
        .update()
        .await?;
    let error = clients.reload().await.unwrap_err().to_string();
    assert!(error.contains("SUPPLIER_CREDENTIALS_KEY"), "{error}");
    assert!(clients.find("test-key").is_some());

    // Nothing is sealed with it either, or it would look saved and nobody could read it.
    let error = app::testing::store_partner_keys("new:secret:live")
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("restore the key"), "{error}");
    Ok(())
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
    configure().with_env("BOOKING_RECONCILE", "perhaps").create()
}

#[laravel::test(app = with_an_unclear_switch)]
async fn a_switch_that_is_neither_on_nor_off_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(
        error.contains(r#"BOOKING_RECONCILE must be on or off, got "perhaps""#),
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
    app.tick("reload-partner-keys").await?;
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
