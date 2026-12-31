//! The whole application with made-up suppliers, to click through in a browser. Searches, quotes, bookings and
//! cancellations work on the real catalogue, and no supplier, mail, card or CRM service hears of them. Only the photos of
//! the hotels are fetched from where they are. It is no test: it serves until it is stopped, and then takes out what was
//! made meanwhile.
//!
//! ```text
//! cargo test --workspace --test serve -- --ignored
//!
//! http://127.0.0.1:8124          the portal: browser-viewer, browser-operator or browser-owner
//! http://retail.localhost:8124   the site of the agencies: agent@browser.example
//! ```
//!
//! The password of all of them is `made-up-password`, and the partner API takes the key `browser-partner` with the secret
//! `made-up-secret`. `parity/browser` lets the browser tests of the Go service loose on it. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

mod desk;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;

use std::sync::Arc;
use std::time::Duration;

use abeds_auth::client::Clients;
use abeds_partner_api::search::Searches;
use abeds_search::{Connections, SearchService};
use jiff::Timestamp;
use laravel::db;
use laravel::testing::prelude::*;
use made_up::MadeUp;
use made_up::patient::Patient;
use tokio::sync::Semaphore;

const ADDRESS: &str = "127.0.0.1:8124";
/// The suppliers, and how long each of them takes to search. The site of the agencies shows them as they come.
const SUPPLIERS: [(&str, u64); 4] = [("hyperguest", 300), ("expedia", 700), ("iol", 1100), ("juniper", 1800)];
/// Which rooms they have follows from this number too. With this one the hotel of the browser tests has some.
const ACCOUNT: i64 = 1;

fn on_the_clone() -> Application {
    desk::builder_at(&Timestamp::now().to_string())
        .with_envs([
            ("APP_URL", "http://127.0.0.1:8124"),
            ("BOOKING_RECONCILE", "off"),
            // A server fetches new ones when it starts, and the recordings were made with those of the clone.
            ("FX_RATES_URL", "off"),
            ("PARTNER_WEBHOOK_DELIVERY", "off"),
            ("RETAIL_HOST", "retail.localhost"),
        ])
        .create()
}

async fn clean() -> laravel::Result<()> {
    desk::clean().await?;
    desk::script(include_str!("../parity/browser/clean.sql")).await
}

/// Their prices are made up, and they confirm every one of them. A cancellation is free.
async fn connect_suppliers(search: &SearchService) -> laravel::Result<()> {
    let rooms = made_up::rooms_by_property().await?;
    let mut connections = Connections::default();
    for (code, milliseconds) in SUPPLIERS {
        let supplier = Patient {
            offers: MadeUp {
                code,
                account: ACCOUNT,
                is_by_room: false,
                delay: Duration::from_millis(milliseconds),
                rooms: rooms.clone(),
            },
            may_answer: Semaphore::new(Semaphore::MAX_PERMITS),
            ..Patient::default()
        };
        connections.insert_main(1, Arc::new(supplier));
    }
    search.change(|setup| setup.connections = Arc::new(connections));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "serves until it is stopped"]
async fn serve() -> laravel::Result<()> {
    let app = on_the_clone();
    let counted = app
        .scope(async || -> laravel::Result<i64> {
            // What a server that was killed has left.
            clean().await?;
            desk::script(include_str!("../parity/browser/setup.sql")).await?;
            let search = desk::open(&app).await?;
            connect_suppliers(&search).await?;
            // Our staff makes keys here that work at once, so they are those of the database.
            let clients = app.resolve::<Clients>().await;
            app.swap(desk::retail(&search)?.with_clients(clients.into()));
            app.swap(Searches::new(search));
            let counts = db::query!("SELECT coalesce(max(id), 0) FROM own_portal.mapping_stats");
            Ok(counts.scalar().await?.unwrap_or_default())
        })
        .await?;

    app.serve(ADDRESS).await?;

    // The first one has closed its connections.
    let app = on_the_clone();
    app.scope(async || {
        // Every server counts how much is mapped when nobody has for some hours.
        db::query!("DELETE FROM own_portal.mapping_stats WHERE id > {counted}")
            .delete()
            .await?;
        clean().await
    })
    .await
}
