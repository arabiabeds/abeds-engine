//! What an operator administers besides the business: the accounts of the portal, the tokens of programs, the addresses that
//! may load photos, and the session log to read. Compared with the Go service, see `parity/goldens/administration`. Needs
//! the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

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

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use abeds_foundation::seal::Sealer;
use abeds_sessionlog::Store;
use abeds_sessionlog::store::Settings;
use app::services::session_log::SessionLog;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::read::GzDecoder;
use laravel::db::DatabaseManager;
use laravel::testing::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::portal::{ask, clean, compare, cookie, set_up};

/// The tests use the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ROWS: &str = include_str!("../parity/goldens/administration/rows.sql");

fn on_the_clone() -> Application {
    portal::app_at(include_str!("../parity/goldens/administration/recorded_at"))
}

async fn open(app: &Application) -> laravel::Result<()> {
    set_up(app).await?;
    desk::script(include_str!("../parity/goldens/administration/setup.sql")).await
}

/// Unpacks the log that the Go service has written for `parity/goldens/sessionlog`.
async fn open_log(app: &Application, directory: &Path) -> laravel::Result<()> {
    #[derive(Deserialize)]
    struct Kept {
        files: BTreeMap<String, String>,
    }
    let kept = GzDecoder::new(fs::File::open("parity/goldens/sessionlog/store.json.gz")?);
    let kept: Kept = serde_json::from_reader(kept)?;
    for (name, content) in kept.files {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, STANDARD.decode(content).unwrap())?;
    }
    let databases: Arc<DatabaseManager> = app.resolve::<DatabaseManager>().await.into();
    let sealer = Sealer::new(&STANDARD.encode([7; 32]))?;
    let store = Store::open(databases, sealer, Settings::new(directory)).await?;
    app.swap(SessionLog(Some(store)));
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn operators_administer_the_portal_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let directory = tempfile::tempdir()?;
    open_log(&app, directory.path()).await?;
    let (steps, _) = compare(&app, "administration/requests.jsonl.gz", ROWS).await?;
    assert!(steps >= 2000, "{steps} steps");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn a_deployment_without_a_session_log_says_so(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    app.swap(SessionLog(None));
    let operator = cookie("parity-operator", None);
    let one = "/ses_20261130_b4db2f42d0d1363a404391584535e956";
    for address in ["", "/stats", one, &format!("{one}/entries/1"), &format!("{one}/export")] {
        let asked = format!("GET /internal/v1/sessions{address}");
        let (status, answer) = ask(&app, &operator, &asked, &Value::Null).await;
        let message = "the session log is not configured on this deployment (SESSION_LOG_DIR)";
        assert_eq!((status, &answer["error"]["message"]), (500, &json!(message)), "{asked}");
    }
    clean().await
}

/// The Go service fails on an organization that does not exist, and names the wrong field for an end in the past.
#[laravel::test(app = on_the_clone)]
async fn what_cannot_be_is_a_mistake_of_the_caller(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let owner = cookie("parity-owner", Some(9_000_004));
    let user = json!({"username": "parity-lost", "password": "made-up-password", "role": "viewer", "organization_id": 8_999_999});
    let token = |field: &str, end: Value| json!({"display_name": "Program", field: end});
    let requests = [
        ("POST /internal/v1/portal-users", user, "organization_id"),
        (
            "PUT /internal/v1/portal-users/9000011",
            json!({"organization_id": 8_999_999}),
            "organization_id",
        ),
        (
            "POST /internal/v1/tokens",
            token("expires_at", json!("2026-01-01T00:00:00Z")),
            "expires_at",
        ),
        (
            "POST /internal/v1/tokens",
            token("expires_at", json!("tomorrow")),
            "expires_at",
        ),
        (
            "POST /internal/v1/tokens",
            token("expires_in_days", json!(i64::MAX)),
            "expires_in_days",
        ),
    ];
    let mut fields = Vec::new();
    for (request, body, _) in &requests {
        let (status, answer) = ask(&app, &owner, request, body).await;
        fields.push((status, answer["error"]["field"].clone()));
    }
    clean().await?;
    let wanted = requests.iter().map(|(_, _, field)| (400, json!(field)));
    assert_eq!(fields, wanted.collect::<Vec<_>>());
    Ok(())
}

/// The new password opens the portal, and the old one does not any more.
#[laravel::test(app = on_the_clone)]
async fn a_new_password_counts_at_once(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    open(&app).await?;
    let operator = cookie("parity-operator", None);
    let sign_in = async |password: &str| {
        let form = json!({"username": "parity-fresh", "password": password});
        ask(&app, "", "POST /portal/login", &form).await.0
    };
    let user = json!({"username": "parity-fresh", "password": "made-up-password", "role": "viewer"});
    let (created, user) = ask(&app, &operator, "POST /internal/v1/portal-users", &user).await;
    let first = sign_in("made-up-password").await;
    let path = format!("POST /internal/v1/portal-users/{}/password", user["id"]);
    let (changed, _) = ask(&app, &operator, &path, &json!({"password": "another made-up one"})).await;
    let (old, new) = (sign_in("made-up-password").await, sign_in("another made-up one").await);
    clean().await?;
    assert_eq!((created, first, changed, old, new), (201, 200, 200, 401, 200));
    Ok(())
}
