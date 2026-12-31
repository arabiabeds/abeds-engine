//! The keys of the partner API as our staff looks after them, compared with the Go service: see
//! `parity/goldens/partner_keys`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "desk/portal.rs"]
mod portal;
#[path = "desk/post.rs"]
mod post;

use abeds_auth::client::Clients;
use abeds_auth::{Secret, partner};
use jiff::Timestamp;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::portal::{ask, clean, compare, cookie, set_up};

/// The tests use the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ROWS: &str = include_str!("../parity/goldens/partner_keys/rows.sql");
const KEYS: &str = "/internal/v1/partner-keys";

fn on_the_clone() -> Application {
    portal::app_at(include_str!("../parity/goldens/partner_keys/recorded_at"))
}

async fn open(app: &Application) -> laravel::Result<()> {
    set_up(app).await?;
    desk::script(include_str!("../parity/goldens/partner_keys/setup.sql")).await
}

#[laravel::test(app = on_the_clone)]
async fn operators_look_after_the_keys_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let (steps, _) = compare(&app, "partner_keys/requests.jsonl.gz", ROWS).await?;
    assert!(steps >= 1400, "{steps} steps");
    Ok(())
}

/// What an operator does counts at once: the secret they hand on works, and a disabled key does not.
#[laravel::test(app = on_the_clone)]
async fn a_change_of_a_key_counts_at_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let operator = cookie("parity-operator", None);
    let clients = app.resolve::<Clients>().await;
    let is_taken = |key: &str, secret: &str| {
        let found = partner::with_secret(&clients, key, &Secret::new(secret), Timestamp::now());
        found.map(|(_, until)| until.is_some())
    };
    let send = async |request: &str, body: Value| {
        let (status, answer) = ask(&app, &operator, &format!("POST {KEYS}{request}"), &body).await;
        assert!(status < 300, "{request}: {status} {answer}");
        answer
    };
    let secret_of = |answer: &Value| answer["api_secret"].as_str().unwrap().to_owned();

    let made = send(
        "",
        json!({"client_id": 9_000_004, "mode": "live", "modules": ["search"]}),
    )
    .await;
    let key = made["partner_key"]["api_key"].as_str().unwrap().to_owned();
    let first = secret_of(&made);
    assert!(
        key.starts_with("abeds_live_pk_") && first.starts_with("abeds_live_sk_"),
        "{key}"
    );
    assert_eq!(is_taken(&key, &first), Some(false));
    let client = clients.find(&key).unwrap();
    assert_eq!(client.modules.to_names(), Some(vec!["search".to_owned()]));

    let second = secret_of(&send(&format!("/{key}/rotate"), json!({"old_secret_ends": "after_24_hours"})).await);
    assert_eq!(is_taken(&key, &first), Some(true), "for another day");
    assert_eq!(is_taken(&key, &second), Some(false));
    let third = secret_of(&send(&format!("/{key}/rotate"), json!({"old_secret_ends": "now"})).await);
    assert_eq!((is_taken(&key, &first), is_taken(&key, &second)), (None, None));
    assert_eq!(is_taken(&key, &third), Some(false));

    send(&format!("/{key}/disable"), Value::Null).await;
    assert_eq!(is_taken(&key, &third), None);
    send(&format!("/{key}/enable"), Value::Null).await;
    assert_eq!(is_taken(&key, &third), Some(false));

    // Nobody can read a secret again.
    for address in [KEYS.to_owned(), format!("{KEYS}/{key}/events")] {
        let (_, answer) = ask(&app, &operator, &format!("GET {address}"), &Value::Null).await;
        assert!(!answer.to_string().contains("_sk_"), "{answer}");
    }
    clean().await
}
