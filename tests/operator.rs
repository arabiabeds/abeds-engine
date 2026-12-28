//! What our own staff does over the portal and the Internal Control API, compared with the Go service: the session of the
//! portal, the agencies with their users, payments, invoices and settings, the clients of the partner API, and the
//! suppliers. See `parity/goldens/operator`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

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

use abeds_foundation::seal::Sealer;
use abeds_registry::Registry;
use app::testing::CREDENTIALS_KEY;
use laravel::http::Method;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::portal::{SITE, ask, clean, compare, cookie, rows, set_up};

/// The tests use the same rows, so they take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ROWS: &str = include_str!("../parity/goldens/operator/rows.sql");

fn on_the_clone() -> Application {
    portal::app_at(include_str!("../parity/goldens/operator/recorded_at"))
}

#[laravel::test(app = on_the_clone)]
async fn operators_look_after_agencies_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    set_up(&app).await?;
    let (steps, letters) = compare(&app, "operator/retail.jsonl.gz", ROWS).await?;
    assert!(steps > 2000 && letters > 50, "{steps} steps, {letters} letters");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn operators_look_after_clients_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    set_up(&app).await?;
    let (steps, _) = compare(&app, "operator/clients.jsonl.gz", ROWS).await?;
    assert!(steps >= 2500, "{steps} steps");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn operators_look_after_suppliers_as_in_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let search = set_up(&app).await?;
    desk::script(include_str!("../parity/goldens/operator/suppliers.sql")).await?;
    search.reload_access().await?;
    app.swap(Registry::new(search, Sealer::new(CREDENTIALS_KEY)?));
    let (steps, _) = compare(&app, "operator/suppliers.jsonl.gz", ROWS).await?;
    assert!(steps >= 3000, "{steps} steps");
    Ok(())
}

#[laravel::test(app = on_the_clone)]
async fn a_page_of_another_site_changes_nothing(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    set_up(&app).await?;
    let cookie = cookie("parity-operator", None);
    let write = async |from: &str| {
        let request = app.request(Method::PUT, format!("{SITE}/internal/v1/retail/settings"));
        let request = request.header("cookie", &cookie);
        let request = request.header("sec-fetch-site", from);
        request.body(r#"{"cancel_buffer_hours":48}"#).await.status().as_u16()
    };

    let before = rows(ROWS).await?;
    let (cross, same_site) = (write("cross-site").await, write("same-site").await);
    let untouched = rows(ROWS).await? == before;
    let (own, typed) = (write("same-origin").await, write("none").await);
    clean().await?;
    assert_eq!((cross, same_site, own, typed), (403, 403, 200, 200));
    assert!(untouched);
    Ok(())
}

/// The Go service fails on these, because the table refuses them.
#[laravel::test(app = on_the_clone)]
async fn an_amount_that_no_table_takes_is_a_mistake_of_the_caller(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    set_up(&app).await?;
    let write = async |method: Method, target: &str, body: Value| {
        let request = app.request(method, format!("{SITE}/internal/v1/clients{target}"));
        let request = request.header("authorization", "Bearer abeds_int_made-up-writes");
        let response = request.json(&body).await;
        (response.status().as_u16(), response.json()["error"]["field"].clone())
    };

    let mut answers = Vec::new();
    for limit in [-1.0, 1e12] {
        let form = json!({"name": "Too much", "country_code": "AE", "credit_limit_usd": limit});
        answers.push(write(Method::POST, "", form.clone()).await);
        answers.push(write(Method::PUT, "/9000001", form).await);
    }
    for amount in [0.004, 1e12] {
        answers.push(write(Method::POST, "/9000001/payments", json!({"amount_usd": amount})).await);
    }
    clean().await?;
    for (status, field) in &answers[..4] {
        assert_eq!((*status, field), (400, &json!("credit_limit_usd")));
    }
    for (status, field) in &answers[4..] {
        assert_eq!((*status, field), (400, &json!("amount_usd")));
    }
    Ok(())
}

/// The Go service writes such a profile, fails to use it, and takes it back.
#[laravel::test(app = on_the_clone)]
async fn a_supplier_without_a_code_cannot_be_reached(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let search = set_up(&app).await?;
    desk::script(include_str!("../parity/goldens/operator/suppliers.sql")).await?;
    app.swap(Registry::new(search, Sealer::new(CREDENTIALS_KEY)?));
    let operator = cookie("parity-operator", None);
    let supplier = "/internal/v1/suppliers/9000004";
    let profile = json!({"secret": {"api_key": "made-up", "shared_secret": "made-up"}, "enabled": true});

    let before = rows(ROWS).await?;
    let (refused, answer) = ask(&app, &operator, &format!("PUT {supplier}/profiles/1"), &profile).await;
    let untouched = rows(ROWS).await? == before;
    let (accounts, _) = ask(&app, &operator, &format!("GET {supplier}/accounts"), &Value::Null).await;
    let code = json!({"name": "Parity without a code", "code": "parity_none"});
    let (named, _) = ask(&app, &operator, &format!("PUT {supplier}"), &code).await;
    let (enabled, _) = ask(&app, &operator, &format!("PUT {supplier}/profiles/1"), &profile).await;
    clean().await?;
    assert_eq!((refused, accounts, named, enabled), (409, 200, 200, 200), "{answer}");
    assert!(untouched);
    Ok(())
}

/// Otherwise the logins of our own organization would open for whoever forgets to choose.
#[laravel::test(app = on_the_clone)]
async fn a_platform_owner_chooses_an_organization_before_its_logins(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let search = set_up(&app).await?;
    desk::script(include_str!("../parity/goldens/operator/suppliers.sql")).await?;
    app.swap(Registry::new(search, Sealer::new(CREDENTIALS_KEY)?));
    let profile = json!({"secret": {"api_key": "made-up", "shared_secret": "made-up"}, "enabled": true});
    let supplier = "/internal/v1/suppliers/9000001";
    let logins = format!("GET {supplier}/credentials");
    let operator = cookie("parity-operator", None);
    ask(&app, &operator, &format!("PUT {supplier}/profiles/1"), &profile).await;

    let (undecided, _) = ask(&app, &cookie("parity-owner", None), &logins, &Value::Null).await;
    let (decided, _) = ask(&app, &cookie("parity-owner", Some(9_000_004)), &logins, &Value::Null).await;
    clean().await?;
    assert_eq!((undecided, decided), (403, 200));
    Ok(())
}
