//! Changes of one agency at the same moment. Needs the clone `abeds_catalogue`, because in the test database
//! everything a test does is one transaction: see `parity/goldens/catalogue`.

use std::sync::Arc;

use abeds_auth::retail::{RetailPrincipal, Role};
use abeds_db::{PasswordHash, retail_agencies, retail_users};
use abeds_foundation::error::ApiError;
use abeds_retail::{AgencyChange, NewPayment, RetailService, UserChange};
use laravel::db;
use laravel::testing::prelude::*;

const ROUNDS: usize = 40;

fn on_the_clone() -> Application {
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("CACHE_STORE", "memory"),
            ("DATABASE_URL", "postgres://postgres@127.0.0.1:5435/abeds_catalogue"),
            ("OTEL_SDK_DISABLED", "true"),
            ("SESSION_LOG_DIR", "off"),
            ("SUPPLIER_CREDENTIALS_KEY", app::testing::CREDENTIALS_KEY),
        ])
        .create()
}

#[laravel::test(app = on_the_clone)]
async fn two_changes_at_once_do_not_miss_each_other(app: Application) -> laravel::Result<()> {
    clean().await?;
    let service: Arc<RetailService> = app.resolve::<RetailService>().await.into();
    let root = agency(None).await?;
    let below = agency(Some(root)).await?;
    let boss = principal(user(root, "boss@parity.example").await?).await?;
    let (ada, bob) = (
        user(below, "ada@parity.example").await?,
        user(below, "bob@parity.example").await?,
    );

    // Each takes away one of the last two admins. Both would leave the agency without any.
    for _ in 0..ROUNDS {
        let demote = |id| {
            let change = UserChange {
                role: Some("viewer".to_owned()),
                ..Default::default()
            };
            service.update_user(&boss, id, change)
        };
        let (first, second) = tokio::join!(demote(ada), demote(bob));
        let refused = [&first, &second]
            .into_iter()
            .filter_map(|changed| changed.as_ref().err());
        let refused: Vec<_> = refused.map(|error| error.downcast_ref::<ApiError>().unwrap()).collect();
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].message, "the agency must keep at least one active admin");
        db::query!("UPDATE own_portal.retail_users SET role = 'admin' WHERE agency_id = {below}")
            .update()
            .await?;
    }

    // A payment is in the currency the agency has, and with a payment the currency stays.
    for round in 0..ROUNDS {
        let agency_id = agency(Some(root)).await?;
        let change = AgencyChange {
            credit_currency: Some("EUR".to_owned()),
            ..Default::default()
        };
        let payment = NewPayment {
            amount: 10.0,
            note: String::new(),
        };
        let (changed, paid) = tokio::join!(
            service.update_agency(&boss, agency_id, change),
            service.record_payment(&boss, agency_id, payment)
        );
        let paid = paid?;
        let currency = changed.map(|agency| agency.credit_currency);
        match currency {
            Ok(currency) => assert_eq!((&*currency, &*paid.currency), ("EUR", "EUR"), "{round}"),
            Err(error) => {
                assert!(error.is::<ApiError>(), "{error:?}");
                assert_eq!(paid.currency, "USD", "{round}");
            }
        }
    }
    clean().await
}

async fn principal(user_id: i64) -> laravel::Result<RetailPrincipal> {
    let user = retail_users::find(user_id).await?.unwrap();
    let role = Role::Admin;
    Ok(RetailPrincipal { user, role })
}

async fn agency(parent_id: Option<i64>) -> laravel::Result<i64> {
    let new = retail_agencies::NewAgency {
        organization_id: 1,
        parent_id,
        name: format!("Agency {}", next_number()),
        contact_email: String::new(),
        contact_phone: String::new(),
        default_language: "en".to_owned(),
        default_currency: "USD".to_owned(),
        commission_percent: Some(5.0),
        country_code: None,
        card_commission_mode: "deduct_at_payment".to_owned(),
        credit_limit: 0.0,
        credit_currency: "USD".to_owned(),
    };
    db::transaction(async |tx| retail_agencies::create(tx, &new, "test").await).await
}

fn next_number() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

async fn user(agency_id: i64, email: &str) -> laravel::Result<i64> {
    let new = retail_users::NewUser {
        email: email.to_owned(),
        full_name: "Somebody".to_owned(),
        password_hash: PasswordHash::from("pbkdf2-sha256$1$AA$AA".to_owned()),
        role: "admin".to_owned(),
        language: None,
    };
    db::transaction(async |tx| retail_users::create(tx, agency_id, &new, "test").await).await
}

/// Also sets the counters, so everything made here has an id that this takes out again.
async fn clean() -> laravel::Result<()> {
    let sql = include_str!("../parity/goldens/agencies/clean.sql");
    for sql in sql.split(";\n").filter(|sql| !sql.trim().is_empty()) {
        let sql = db::AssertSqlSafe(sql.to_owned());
        db::default_connection()?.query(sql).statement().await?;
    }
    Ok(())
}
