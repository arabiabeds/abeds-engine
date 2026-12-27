//! Bookings of made-up agencies that are given back: by the agency over the API of the retail site, and by an operator
//! on the portal, over the partner API. Compared with what the Go service answers, asks its suppliers and writes: see
//! `parity/goldens/retail_cancel`. Needs the clone `abeds_catalogue`: see `parity/goldens/catalogue`.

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

use laravel::testing::prelude::*;

fn on_the_clone() -> Application {
    desk::app_at(include_str!("../parity/goldens/retail_cancel/recorded_at"))
}

#[laravel::test(app = on_the_clone)]
async fn agencies_get_back_what_the_go_service_gives_them(app: Application) -> laravel::Result<()> {
    let rows_of = include_str!("../parity/goldens/retail_cancel/rows.sql");
    let count = cancels::compare(&app, "retail_cancel/cancels.jsonl.gz", rows_of).await?;
    assert!(count > 4000, "only {count} steps were compared");
    Ok(())
}
