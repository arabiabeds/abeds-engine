//! The partner API as the server starts it: REST at the address of the portal and gRPC on its port, with the
//! application's services and database. Needs the test database: see `parity/test-db`.

use abeds_foundation::image_links::ImageLinks;
use abeds_partner_api::pb::content_service_client::ContentServiceClient;
use abeds_partner_api::pb::search_service_client::SearchServiceClient;
use abeds_partner_api::pb::{GetStatsRequest, SearchRequest};
use app::services::partner_api::listen;
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use serde_json::json;
use sha2::{Digest as _, Sha512};

const SHARED_KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

fn with_a_free_port() -> Application {
    configure().create()
}

fn with_our_images() -> Application {
    configure()
        .with_envs([
            ("IMAGE_CDN_MODE", "rewrite"),
            ("IMAGE_CDN_BASE_URL", "https://images.example"),
        ])
        .create()
}

fn with_images_from_nowhere() -> Application {
    configure().with_env("IMAGE_CDN_MODE", "rewrite").create()
}

fn configure() -> ApplicationBuilder {
    app::testing::configure().with_envs([
        ("SESSION_SECRET", "synthetic-session-secret"),
        ("SUPPLIER_CREDENTIALS_KEY", SHARED_KEY),
        ("GRPC_PORT", "0"),
    ])
}

fn with_a_misspelt_module() -> Application {
    configure().with_env("ENABLED_MODULES", "serach").create()
}

fn with_a_limit() -> Application {
    configure().with_env("PARTNER_REQUESTS_PER_MINUTE", "2").create()
}

/// Starts with two partners.
async fn prepare() -> laravel::Result<()> {
    let keys = "live-key:live-secret:live:Partner::abeds;other-key:other-secret:live:Other::abeds";
    app::testing::store_partner_keys(keys).await?;
    app::prepare().await
}

fn without_grpc() -> Application {
    configure().with_env("GRPC_ENABLED", "false").create()
}

/// Both searches look the place up in the database, which only works inside the application.
#[laravel::test(app = with_a_free_port)]
async fn a_partner_is_answered_either_way(app: Application) -> laravel::Result<()> {
    prepare().await?;
    let grpc = listen(app.clone()).await?.unwrap();
    let serving = tokio::spawn(grpc.serving);

    let place = json!({"destination": "Nowhere", "checkin": "2099-06-01", "checkout": "2099-06-03"});
    let answer = app.post("/client/v1/search/by-location").json(place);
    let answer = answer.header("authorization", signed()).await;
    let body: serde_json::Value = serde_json::from_str(&answer.text())?;
    assert_eq!(
        (&body["status"], &body["total_matched"]),
        (&json!("SUCCESS"), &json!(0)),
        "{body}"
    );

    let address = format!("http://{}", grpc.address);
    let mut client = SearchServiceClient::connect(address).await.unwrap();
    let request = signed_call(SearchRequest {
        destination: "Nowhere".to_owned(),
        checkin: "2099-06-01".to_owned(),
        checkout: "2099-06-03".to_owned(),
        ..Default::default()
    });
    let answer = client.search(request).await.unwrap().into_inner();
    assert_eq!((&*answer.status, answer.total_matched), ("SUCCESS", 0));
    assert!(!serving.is_finished());
    Ok(())
}

/// REST and gRPC count together, and each key for itself.
#[laravel::test(app = with_a_limit)]
async fn a_key_has_so_many_requests_a_minute(app: Application) -> laravel::Result<()> {
    prepare().await?;
    app.freeze_time();
    let grpc = listen(app.clone()).await?.unwrap();
    tokio::spawn(grpc.serving);
    let mut content = ContentServiceClient::connect(format!("http://{}", grpc.address))
        .await
        .unwrap();
    let stats = |signature| app.get("/client/v1/stats").header("authorization", signature);

    stats(signed()).await.assert_ok();
    content.get_stats(signed_call(GetStatsRequest {})).await.unwrap();

    let message = "too many requests; try again in 30 seconds";
    let refused = stats(signed()).await;
    refused.assert_status(429).assert_header("retry-after", "30");
    refused.assert_json_path("error.code", "rate_limited");
    refused.assert_json_path("error.message", message);
    let refused = content.get_stats(signed_call(GetStatsRequest {})).await.unwrap_err();
    assert_eq!(
        (refused.code(), refused.message()),
        (tonic::Code::ResourceExhausted, message)
    );

    stats(signed_by("other")).await.assert_ok();
    // A guest waits for a booking, so the limit is never in its way.
    let bookings = app.get("/client/v1/bookings").header("authorization", signed());
    bookings.await.assert_ok();

    app.travel(30.seconds());
    stats(signed()).await.assert_ok();
    stats(signed()).await.assert_status(429);
    Ok(())
}

#[laravel::test(app = without_grpc)]
async fn grpc_can_be_switched_off(app: Application) -> laravel::Result<()> {
    assert!(listen(app).await?.is_none());
    Ok(())
}

/// The key of the links follows from the shared one, so the Go service can open them.
#[laravel::test(app = with_our_images)]
async fn a_partner_gets_images_by_our_address(app: Application) -> laravel::Result<()> {
    prepare().await?;
    db::query!(
        r#"INSERT INTO own_portal.properties (property_id, name, raw_payload)
           VALUES ('pictured', 'Pictured', '{{"images": [{{"links": {{"1000px": {{"href": "https://x.example/a.jpg"}}}}}}]}}')"#
    )
    .statement()
    .await?;
    let answer = app.get("/client/v1/content/properties/pictured");
    let answer = answer.header("authorization", signed()).await;
    let property: serde_json::Value = serde_json::from_str(&answer.text())?;
    let links = ImageLinks::with_shared_key(SHARED_KEY, "https://images.example")?;
    assert_eq!(property["hero_image"], links.link("https://x.example/a.jpg"));
    Ok(())
}

#[laravel::test(app = with_images_from_nowhere)]
async fn images_need_an_address() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("IMAGE_CDN_BASE_URL"), "{error}");
}

#[laravel::test(app = with_a_misspelt_module)]
async fn an_unknown_module_stops_the_start() {
    let error = app::prepare().await.unwrap_err().to_string();
    assert!(error.contains("serach"), "{error}");
}

/// The role's settings on the test container differ, so these can only come from the connection.
#[laravel::test(app = with_a_free_port)]
async fn every_session_of_the_database_has_its_limits() -> laravel::Result<()> {
    let settings = db::query!(
        "SELECT concat_ws(' ', current_setting('jit'), current_setting('application_name'),
                          current_setting('statement_timeout'),
                          current_setting('client_connection_check_interval'))"
    );
    assert_eq!(
        settings.scalar::<String>().await?.as_deref(),
        Some("off abeds-engine 1h 1s")
    );
    Ok(())
}

fn signed_call<Message>(message: Message) -> tonic::Request<Message> {
    let mut request = tonic::Request::new(message);
    request
        .metadata_mut()
        .insert("authorization", signed().parse().unwrap());
    request
}

fn signed() -> String {
    signed_by("live")
}

fn signed_by(partner: &str) -> String {
    let now = laravel::now().timestamp().as_second();
    let signature: String = Sha512::digest(format!("{partner}-key{partner}-secret{now}"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("ABEDS apikey={partner}-key,signature={signature},timestamp={now}")
}
