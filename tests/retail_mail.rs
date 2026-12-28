//! The e-mails to made-up agencies, compared with those of the Go service: see `parity/goldens/retail_mail`. Needs the
//! clone `abeds_catalogue`: see `parity/goldens/catalogue`. Nothing leaves this machine.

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

/// Both tests have the same made-up agencies.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn on_the_clone() -> Application {
    post::app_at(include_str!("../parity/goldens/retail_mail/recorded_at"))
}

#[laravel::test(app = on_the_clone)]
async fn agencies_read_what_the_go_service_writes_about_their_bookings(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let count = replay::compare(&app, "retail_mail/mail.jsonl.gz").await?;
    assert!(count > 1000, "only {count} steps were compared");
    Ok(())
}

/// Half of these bookings were paid by card.
#[laravel::test(app = on_the_clone)]
async fn agencies_read_what_the_go_service_writes_about_their_refunds(app: Application) -> laravel::Result<()> {
    let _turn = TURN.lock().await;
    let rows_of = include_str!("../parity/goldens/retail_cards/rows.sql");
    let count = cancels::compare(&app, "retail_mail/cancels.jsonl.gz", rows_of).await?;
    assert!(count > 1500, "only {count} steps were compared");
    Ok(())
}
