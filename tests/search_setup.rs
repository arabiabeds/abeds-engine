//! What an operator changes reaches the running search. Needs the test database: see
//! `parity/test-db`.

use std::collections::BTreeMap;

use abeds_search::SearchService;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

fn with_a_wrong_duration() -> Application {
    app::testing::configure()
        .with_env("SEARCH_CANDIDATE_CACHE_TTL", "soon")
        .create()
}

#[laravel::test(app = app::testing::create)]
async fn a_client_s_new_rule_is_picked_up(app: Application) -> laravel::Result<()> {
    app::prepare().await?;
    let search = app.resolve::<SearchService>().await;
    let suppliers = || search.setup().access.clone().unwrap().of("ruled-key").suppliers;
    assert_eq!(suppliers(), None);

    db::query!("INSERT INTO own_portal.clients (organization_id, name, api_key) VALUES (1, 'Ruled', 'ruled-key')")
        .statement()
        .await?;
    db::query!(
        "INSERT INTO own_portal.supplier_access_rules (organization_id, client_id, supplier_codes)
         SELECT 1, id, '{{iol}}' FROM own_portal.clients WHERE api_key = 'ruled-key'"
    )
    .statement()
    .await?;
    app.tick("reload-search-setup").await?;
    assert_eq!(suppliers(), Some(vec!["iol".to_owned()]));
    Ok(())
}

#[laravel::test(app = app::testing::create)]
async fn an_operator_sees_and_maps_an_unknown_tax_name(app: Application) -> laravel::Result<()> {
    app::prepare().await?;
    let search = app.resolve::<SearchService>().await;
    let tax_type = || search.setup().tax_labels.find("juniper", "City tax").0.to_owned();
    let seen = async || {
        db::query!(
            "SELECT seen_count FROM own_portal.tax_unmapped WHERE supplier_code = 'juniper' AND name = 'city tax'"
        )
        .scalar::<i64>()
        .await
    };
    assert_eq!(tax_type(), "");
    app.tick("reload-search-setup").await?;
    assert_eq!(seen().await?, Some(1));
    tax_type();
    app.tick("reload-search-setup").await?;
    assert_eq!(seen().await?, Some(1));

    db::query!(
        "INSERT INTO own_portal.tax_types (code, category, label_en, label_tr)
         VALUES ('test_city_tax', 'tax', 'City tax', 'Şehir vergisi')"
    )
    .statement()
    .await?;
    db::query!(
        "INSERT INTO own_portal.tax_name_mappings (supplier_code, name, tax_type)
         VALUES ('juniper', 'city tax', 'test_city_tax')"
    )
    .statement()
    .await?;
    app.tick("reload-search-setup").await?;
    assert_eq!(tax_type(), "test_city_tax");
    Ok(())
}

#[laravel::test(app = app::testing::create)]
async fn the_last_exchange_rates_stay_when_there_are_none(app: Application) -> laravel::Result<()> {
    let set = async |per_usd: f64| {
        db::query!("DELETE FROM own_portal.fx_rates").statement().await?;
        db::query!("INSERT INTO own_portal.fx_rates (currency_code, rate_per_usd) VALUES ('USD', 1), ('EUR', {per_usd}::float8)")
            .statement()
            .await
    };
    set(0.5).await?;
    app::prepare().await?;
    let search = app.resolve::<SearchService>().await;
    let euros = || search.setup().fx.convert(10.0, "USD", "EUR");
    assert_eq!(euros(), Some(5.0));
    set(0.8).await?;
    app.tick("reload-search-setup").await?;
    assert_eq!(euros(), Some(8.0));

    db::query!("DELETE FROM own_portal.fx_rates").statement().await?;
    assert!(app.tick("reload-search-setup").await.is_err());
    assert_eq!(euros(), Some(8.0));
    Ok(())
}

#[laravel::test(app = with_a_wrong_duration)]
async fn a_wrong_setting_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("SEARCH_CANDIDATE_CACHE_TTL"), "{error}");
}

const RATES: &str = "rates.example/usd";

fn with_a_source_of_rates() -> Application {
    app::testing::configure()
        .with_env("FX_RATES_URL", format!("https://{RATES}"))
        .create()
}

#[laravel::test(app = with_a_source_of_rates)]
async fn exchange_rates_come_from_their_source(app: Application) -> laravel::Result<()> {
    db::query!("DELETE FROM own_portal.fx_rates").statement().await?;
    db::query!(
        "INSERT INTO own_portal.fx_rates (currency_code, rate_per_usd) VALUES ('USD', 1), ('EUR', 0.5), ('SAR', 3.75)"
    )
    .statement()
    .await?;
    app::prepare().await?;
    let search = app.resolve::<SearchService>().await;
    let rates = || search.setup().fx.rates();

    // GBP is none of our currencies, and 0 is no rate.
    let answer = |result: &str, base: &str| {
        json!({"result": result, "base_code": base, "time_last_update_unix": 1_900_000_000,
               "rates": {"USD": 1, "EUR": 0.92345678, "SAR": 0, "GBP": 0.8}})
    };
    let refresh = async |answer: Value| {
        let _http = client::fake().with(RATES, answer);
        app.tick("refresh-exchange-rates").await
    };
    refresh(answer("success", "USD")).await?;
    let expected = BTreeMap::from([("EUR", 0.92345678), ("SAR", 3.75), ("USD", 1.0)]);
    let expected = expected
        .into_iter()
        .map(|(code, rate)| (code.to_owned(), rate))
        .collect();
    assert_eq!(rates(), expected);
    assert_eq!(search.setup().fx.updated_at.unwrap().as_second(), 1_900_000_000);

    for refused in [
        answer("error", "USD"),
        answer("success", "EUR"),
        json!({"result": "success"}),
    ] {
        assert!(refresh(refused).await.is_err());
    }
    let _http = client::fake().with(RATES, 503);
    assert!(app.tick("refresh-exchange-rates").await.is_err());
    assert_eq!(rates(), expected);
    Ok(())
}
