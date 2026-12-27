//! Bookings of made-up API clients in the hands of the agencies that are linked to them, compared with what the Go
//! service answers, asks its suppliers, writes, and tells the agency: see `parity/goldens/retail_api`. Needs the clone
//! `abeds_catalogue`: see `parity/goldens/catalogue`. Nothing leaves this machine.

#[path = "desk/cancels.rs"]
mod cancels;
mod desk;
#[path = "../crates/search/tests/golden/mod.rs"]
#[allow(dead_code)]
mod golden;
#[path = "../crates/search/tests/made_up/mod.rs"]
mod made_up;
#[path = "desk/post.rs"]
mod post;
#[path = "desk/replay.rs"]
mod replay;

use laravel::testing::prelude::*;

const CLEAN: &str = include_str!("../parity/goldens/retail_api/clean.sql");

/// Both tests have the same made-up agencies.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn on_the_clone() -> Application {
    desk::app_at(include_str!("../parity/goldens/retail_api/bookings.recorded_at"))
}

fn with_letters() -> Application {
    post::app_at(include_str!("../parity/goldens/retail_api/change.recorded_at"))
}

#[laravel::test(app = on_the_clone)]
async fn agencies_do_for_a_client_what_they_do_with_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    desk::script(CLEAN).await?;
    let rows_of = include_str!("../parity/goldens/retail_api/rows.sql");
    let count = cancels::compare(&app, "retail_api/bookings.jsonl.gz", rows_of).await?;
    desk::script(CLEAN).await?;
    assert!(count > 3500, "only {count} steps were compared");
    Ok(())
}

/// The new stay is booked on the site, so the agency gets one e-mail about both.
#[laravel::test(app = with_letters)]
async fn agencies_change_for_a_client_what_they_change_with_the_go_service(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    desk::script(CLEAN).await?;
    let count = replay::compare(&app, "retail_api/change.jsonl.gz").await?;
    desk::script(CLEAN).await?;
    assert!(count > 2500, "only {count} steps were compared");
    Ok(())
}
