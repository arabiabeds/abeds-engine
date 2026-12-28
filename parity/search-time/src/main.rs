//! The partner search as a server to send load to: the real routes, sign-in, session log and database
//! reads, with the made-up suppliers of the tests. `go/` is the same around the Go service.
//!
//! It serves until it is stopped. See the README for how to measure.

#![allow(dead_code, reason = "the shared test modules hold more than this needs")]

#[path = "../../../crates/search/tests/golden/mod.rs"]
mod golden;
#[path = "../../../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "../../../crates/partner-api/tests/shop/mod.rs"]
mod shop;

use std::sync::Arc;
use std::time::Duration;

use abeds_auth::portal::Portal;
use abeds_auth::session::SessionKey;
use abeds_partner_api::rest::gateway;
use abeds_partner_api::rest::guard::Guard;
use abeds_partner_api::rest::search::routes;
use axum::extract::{Request, State};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::Response;
use axum::serve::ListenerExt as _;
use laravel::{Application, Result};
use shop::Shop;
use tokio::net::TcpListener;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "jemalloc")]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[tokio::main]
async fn main() -> Result<()> {
    // As many connections as both services have.
    let application = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", made_up::DATABASE), ("DB_MAX_CONNECTIONS", "25")])
        .create();
    let shop = application
        .scope(async || -> Result<Shop> {
            let mut shop = Shop::open(&application).await?;
            // Both services keep the offers of 15 minutes, up to 200,000.
            shop.service = made_up::service_keeping(200_000, 500_000).await?;
            Ok(shop)
        })
        .await?;
    let guard = Arc::new(Guard {
        clients: shop::clients(),
        portal: Arc::new(Portal::new(SessionKey::new("synthetic-session-secret"), false)),
    });
    let searches = shop.searches(Duration::from_secs(20));
    let router = gateway::serve(routes(searches, &guard, &shop.sessions()), false);
    let router = router.layer(from_fn_with_state(application.clone(), in_application));

    let address = std::env::var("SERVE_ADDRESS").unwrap_or_else(|_| "127.0.0.1:18202".to_owned());
    let listener = TcpListener::bind(address).await?;
    // The framework's own server sends at once too.
    let listener = listener.tap_io(|connection| drop(connection.set_nodelay(true)));
    println!("listening");
    Ok(axum::serve(listener, router).await?)
}

async fn in_application(State(application): State<Application>, request: Request, next: Next) -> Response {
    application.scope(async move || next.run(request).await).await
}
