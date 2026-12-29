//! When a change of a partner key counts: what it takes away at once, also while nothing can be read again, and what it adds
//! only under the supplier rules of its client. Needs the test database: see `parity/test-db`.
//!
//! A reading fails here because of a row it cannot understand. Writes go on, as they do when the database is only slow or
//! goes away between the two.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::client::Clients;
use abeds_auth::portal::Session;
use abeds_auth::session::SessionKey;
use abeds_auth::{Secret, partner};
use abeds_foundation::seal::Sealer;
use abeds_search::SearchService;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::http::Method;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use tokio::time::timeout;

const KEYS: &str = "first-key:first-secret:live:First; other-key:other-secret:live:Other";
const FIRST: (&str, &str) = ("first-key", "first-secret");
const OTHER: (&str, &str) = ("other-key", "other-secret");
/// The client of the first key, and one without a key who may be sold one supplier only.
const CLIENT: i64 = 9_100_001;
const RESTRICTED: i64 = 9_100_002;

fn create() -> Application {
    app::testing::configure()
        .with_envs([
            ("API_CLIENTS", ""),
            ("PORTAL_USERS", "op:pw:operator"),
            ("SESSION_SECRET", "synthetic-session-secret"),
        ])
        .create()
}

/// One server with an operator at its portal.
struct Desk {
    app: Application,
    clients: Arc<Clients>,
    search: Arc<SearchService>,
    cookie: String,
}

impl Desk {
    async fn open(app: Application) -> laravel::Result<Self> {
        db::query!(
            "INSERT INTO own_portal.clients (id, organization_id, name, api_key) OVERRIDING SYSTEM VALUE
             VALUES ({CLIENT}, 1, 'First', 'first-key'), ({RESTRICTED}, 1, 'Restricted', NULL)"
        )
        .insert()
        .await?;
        restrict(RESTRICTED).await?;
        app::testing::store_partner_keys(KEYS).await?;
        let session = Session {
            username: "op".to_owned(),
            expires_at: Timestamp::now() + SignedDuration::from_hours(1),
            selected_organization_id: None,
        };
        let cookie = session.seal(&SessionKey::new("synthetic-session-secret"));
        Ok(Self {
            clients: app.resolve::<Clients>().await.into(),
            search: app.resolve::<SearchService>().await.into(),
            cookie: format!("abeds_session={cookie}"),
            app,
        })
    }

    async fn send(&self, request: &str, body: Value) -> Value {
        let (method, path) = request.split_once(' ').unwrap();
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let request = self.app.request(method, format!("/internal/v1{path}"));
        let request = request.header("cookie", &self.cookie);
        let answer = if body.is_null() {
            request.await
        } else {
            request.json(&body).await
        };
        assert!(answer.status().is_success(), "{path}: {}", answer.text());
        serde_json::from_str(&answer.text()).unwrap_or_default()
    }

    /// Changes the first key, and answers whether the server says that this counts.
    async fn change(&self, request: &str, body: Value) -> bool {
        let (method, action) = request.split_once(' ').unwrap();
        in_force(
            &self
                .send(&format!("{method} /partner-keys/first-key{action}"), body)
                .await,
        )
    }

    /// Gives a key another secret, and answers with it and whether it counts.
    async fn rotate(&self, key: &str, old_ends: &str) -> (String, bool) {
        let body = json!({"old_secret_ends": old_ends});
        let answer = self.send(&format!("POST /partner-keys/{key}/rotate"), body).await;
        (answer["api_secret"].as_str().unwrap().to_owned(), in_force(&answer))
    }

    /// What the list says of a key.
    async fn is_listed_in_force(&self, key: &str) -> bool {
        let list = self.send("GET /partner-keys", Value::Null).await;
        assert!(!list.to_string().contains("secret-"), "{list}");
        let mut keys = list["partner_keys"].as_array().unwrap().iter();
        in_force(keys.find(|listed| listed["api_key"] == key).unwrap())
    }

    fn takes(&self, key: &str, secret: &str) -> bool {
        partner::with_secret(&self.clients, key, &Secret::new(secret), Timestamp::now()).is_some()
    }

    /// The suppliers that whoever has this key may be sold.
    fn suppliers_of(&self, key: &str) -> Option<Vec<String>> {
        self.search
            .setup()
            .access_of(key)
            .expect("the rules are read")
            .suppliers
    }
}

/// The key stands by itself in some answers and beside its secret in the others.
fn in_force(answer: &Value) -> bool {
    let key = answer.get("partner_key").unwrap_or(answer);
    key["in_force"].as_bool().expect("every answer says it")
}

async fn restrict(client_id: i64) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO own_portal.supplier_access_rules (organization_id, client_id, supplier_codes)
         VALUES (1, {client_id}, ARRAY['juniper'])"
    )
    .insert()
    .await
    .map(drop)
}

/// From now on the keys cannot be read. The row is of another organization, so our operator does not see it.
async fn break_keys() -> laravel::Result<()> {
    db::query!(
        "WITH elsewhere AS (
             INSERT INTO own_portal.organizations (id, slug, name) OVERRIDING SYSTEM VALUE
             VALUES (9100, 'elsewhere', 'Elsewhere') RETURNING id
         )
         INSERT INTO own_portal.api_credentials
             (organization_id, name, api_key, mode, modules, secret_ciphertext, secret_nonce)
         SELECT id, 'Damaged', 'damaged-key', 'live', ARRAY[NULL]::text[], '', '' FROM elsewhere"
    )
    .insert()
    .await
    .map(drop)
}

/// From now on the supplier rules cannot be read.
async fn break_rules() -> laravel::Result<()> {
    db::query!(
        "WITH damaged AS (
             INSERT INTO own_portal.clients (organization_id, name, api_key) VALUES (1, 'Damaged', 'damaged-client')
             RETURNING id
         )
         INSERT INTO own_portal.supplier_access_rules (organization_id, client_id, supplier_codes)
         SELECT 1, id, ARRAY[NULL]::text[] FROM damaged"
    )
    .insert()
    .await
    .map(drop)
}

async fn mend_rules() -> laravel::Result<()> {
    db::query!("DELETE FROM own_portal.supplier_access_rules WHERE supplier_codes = ARRAY[NULL]::text[]")
        .delete()
        .await?;
    db::query!("DELETE FROM own_portal.clients WHERE api_key = 'damaged-client'")
        .delete()
        .await
        .map(drop)
}

/// Another server ends the secret of the first key at once and stores this one.
async fn replaced_elsewhere(secret: &str) -> laravel::Result<()> {
    let (nonce, ciphertext) = Sealer::new(app::testing::CREDENTIALS_KEY)?.seal_parts(secret.as_bytes());
    db::query!(
        "UPDATE own_portal.api_credentials SET secret_ciphertext = {ciphertext}, secret_nonce = {nonce}
         WHERE api_key = 'first-key'"
    )
    .update()
    .await
    .map(drop)
}

#[laravel::test(app = create)]
async fn what_a_change_takes_away_ends_without_a_reading(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    app::prepare().await?;
    break_keys().await?;
    break_rules().await?;
    assert!(desk.clients.reload().await.is_err());

    let (second, counts) = desk.rotate(FIRST.0, "after_24_hours").await;
    assert!(counts && desk.takes(FIRST.0, &second) && desk.takes(FIRST.0, FIRST.1));
    assert!(
        desk.change("PUT ", json!({"name": "First", "modules": ["content"]}))
            .await
    );
    let modules = desk.clients.find(FIRST.0).unwrap().modules.to_names();
    assert_eq!(modules, Some(vec!["content".to_owned()]));
    assert!(desk.takes(FIRST.0, FIRST.1), "it still has its time");

    let (third, counts) = desk.rotate(FIRST.0, "now").await;
    assert!(counts && desk.takes(FIRST.0, &third));
    assert!(!desk.takes(FIRST.0, &second) && !desk.takes(FIRST.0, FIRST.1));

    assert!(desk.change("POST /disable", Value::Null).await);
    assert!(!desk.takes(FIRST.0, &third) && desk.takes(OTHER.0, OTHER.1));
    assert!(desk.clients.reload().await.is_err());
    assert!(!desk.takes(FIRST.0, &third));
    Ok(())
}

/// A reading that began before the change has the key in it. The change waits, and nothing can bring the key back. It is
/// made also when whoever asked for it has hung up.
#[laravel::test(app = create)]
async fn a_change_waits_for_its_turn_and_outlives_its_request(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    app::prepare().await?;
    let reading = desk.clients.turn().await;
    {
        let mut disabling = pin!(desk.change("POST /disable", Value::Null));
        assert!(timeout(Duration::from_millis(100), &mut disabling).await.is_err());
        assert!(desk.takes(FIRST.0, FIRST.1));
    }
    drop(reading);
    // Turns are given in the order they were asked for.
    drop(desk.clients.turn().await);
    assert!(!desk.takes(FIRST.0, FIRST.1));
    Ok(())
}

/// Without the rule of its client a new key could buy from every supplier.
#[laravel::test(app = create)]
async fn a_new_key_waits_for_the_supplier_rules(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    app::prepare().await?;
    break_rules().await?;
    let made = desk.send("POST /partner-keys", json!({"client_id": RESTRICTED, "mode": "live"}));
    let made = made.await;
    let key = made["partner_key"]["api_key"].as_str().unwrap();
    let secret = made["api_secret"].as_str().expect("it is shown only once");
    assert!(!in_force(&made) && !desk.takes(key, secret));
    assert!(desk.takes(FIRST.0, FIRST.1));
    assert!(!desk.is_listed_in_force(key).await && desk.is_listed_in_force(FIRST.0).await);

    let (secret, counts) = desk.rotate(key, "now").await;
    desk.clients.reload().await?;
    assert!(!counts && !desk.takes(key, &secret));
    // The others change all the same.
    replaced_elsewhere("secret-2").await?;
    desk.clients.reload().await?;
    assert!(desk.takes(FIRST.0, "secret-2") && !desk.takes(FIRST.0, FIRST.1));

    mend_rules().await?;
    desk.clients.reload().await?;
    assert!(desk.takes(key, &secret) && desk.is_listed_in_force(key).await);
    assert_eq!(desk.suppliers_of(key), Some(vec!["juniper".to_owned()]));

    // An enabled key is a new one.
    desk.send(&format!("POST /partner-keys/{key}/disable"), Value::Null)
        .await;
    break_rules().await?;
    let enable = format!("POST /partner-keys/{key}/enable");
    assert!(!in_force(&desk.send(&enable, Value::Null).await) && !desk.takes(key, &secret));
    mend_rules().await?;
    assert!(in_force(&desk.send(&enable, Value::Null).await) && desk.takes(key, &secret));
    Ok(())
}

/// Nobody can search or book then anyway, and a partner can still read and cancel.
#[laravel::test(app = create)]
async fn keys_work_when_the_supplier_rules_were_never_read(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    break_rules().await?;
    desk.clients.reload().await?;
    assert!(desk.takes(FIRST.0, FIRST.1));
    assert!(desk.search.setup().access_of(FIRST.0).is_none());
    Ok(())
}

/// Two servers share the table, and this one has not read what the other one did.
#[laravel::test(app = create)]
async fn a_change_brings_back_no_secret_that_another_server_ended(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    app::prepare().await?;
    replaced_elsewhere("secret-2").await?;
    assert!(!desk.is_listed_in_force(FIRST.0).await && desk.is_listed_in_force(OTHER.0).await);
    break_keys().await?;

    assert!(desk.change("PUT ", json!({"name": "First"})).await);
    assert!(desk.takes(FIRST.0, "secret-2") && !desk.takes(FIRST.0, FIRST.1));

    replaced_elsewhere("secret-3").await?;
    let (newest, counts) = desk.rotate(FIRST.0, "after_24_hours").await;
    assert!(counts && desk.takes(FIRST.0, &newest) && desk.takes(FIRST.0, "secret-3"));
    assert!(!desk.takes(FIRST.0, "secret-2") && desk.is_listed_in_force(FIRST.0).await);

    // A secret that nobody can open: the one this server remembers is not a replacement.
    db::query!("UPDATE own_portal.api_credentials SET secret_ciphertext = '' WHERE api_key = 'first-key'")
        .update()
        .await?;
    assert!(!desk.change("PUT ", json!({"name": "First"})).await);
    assert!(!desk.takes(FIRST.0, &newest));
    Ok(())
}

#[laravel::test(app = create)]
async fn an_enabled_key_waits_also_where_nobody_saw_it_disabled(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    app::prepare().await?;
    db::query!("UPDATE own_portal.api_credentials SET status = 'revoked' WHERE api_key = 'first-key'")
        .update()
        .await?;
    restrict(CLIENT).await?;
    break_rules().await?;
    assert!(!desk.change("POST /enable", Value::Null).await);
    assert!(!desk.takes(FIRST.0, FIRST.1));
    mend_rules().await?;
    desk.clients.reload().await?;
    assert!(desk.takes(FIRST.0, FIRST.1));
    assert_eq!(desk.suppliers_of(FIRST.0), Some(vec!["juniper".to_owned()]));

    // Enabling one that works takes nothing away.
    break_keys().await?;
    assert!(desk.change("POST /enable", Value::Null).await);
    assert!(desk.takes(FIRST.0, FIRST.1));
    Ok(())
}

#[laravel::test(app = create)]
async fn the_key_of_a_developer_ends_with_the_account(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    app::prepare().await?;
    let mut accounts = Vec::new();
    for username in ["ada", "bob", "eve"] {
        let form = json!({"username": username, "password": "a made-up password", "role": "developer"});
        let id = desk.send("POST /portal-users", form).await["id"].as_i64().unwrap();
        let key = db::query!("SELECT api_key FROM own_portal.api_credentials WHERE portal_user_id = {id}");
        accounts.push((id, key.scalar::<String>().await?.unwrap()));
    }
    let [(ada, of_ada), (bob, of_bob), (_, of_eve)] = &accounts[..] else {
        unreachable!()
    };
    assert!(accounts.iter().all(|(_, key)| desk.clients.find(key).is_some()));

    break_keys().await?;
    desk.send(&format!("PUT /portal-users/{ada}"), json!({"status": "disabled"}))
        .await;
    desk.send(&format!("DELETE /portal-users/{bob}"), Value::Null).await;
    assert!(desk.clients.find(of_ada).is_none() && desk.clients.find(of_bob).is_none());
    assert!(desk.clients.find(of_eve).is_some() && desk.takes(FIRST.0, FIRST.1));
    Ok(())
}

#[laravel::test(app = create)]
async fn a_saved_supplier_rule_says_whether_it_counts(app: Application) -> laravel::Result<()> {
    let desk = Desk::open(app).await?;
    app::prepare().await?;
    let change = format!("PUT /clients/{CLIENT}/supplier-access");
    let nothing = json!({"restricted": true, "supplier_codes": []});
    break_rules().await?;
    let saved = desk.send(&change, nothing.clone()).await;
    assert_eq!(
        (&saved["restricted"], &saved["rules_loaded"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(desk.suppliers_of(FIRST.0), None);
    mend_rules().await?;
    assert_eq!(desk.send(&change, nothing).await["rules_loaded"], true);
    assert_eq!(desk.suppliers_of(FIRST.0), Some(Vec::new()));
    Ok(())
}
