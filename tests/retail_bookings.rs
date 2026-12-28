//! Quotes and bookings of made-up agencies over the API of the retail site, compared with what the Go service answers,
//! asks its suppliers and writes: see `parity/goldens/retail_bookings`. Needs the clone `abeds_catalogue`: see
//! `parity/goldens/catalogue`.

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

fn on_the_clone() -> Application {
    desk::app_at(include_str!("../parity/goldens/retail_bookings/recorded_at"))
}

#[laravel::test(app = on_the_clone)]
async fn agents_book_what_they_book_with_the_go_service(app: Application) -> laravel::Result<()> {
    let count = replay::compare(&app, "retail_bookings/bookings.jsonl.gz").await?;
    assert!(count > 1500, "only {count} requests were compared");
    Ok(())
}
