//! The numbers on the first page.

use abeds_booking::BookingService;
use abeds_db::stats::{Overview, Volume};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{ok, refused};

#[derive(Serialize)]
struct Stats {
    #[serde(flatten)]
    overview: Overview,
    currency_volumes: Vec<Volume>,
}

pub async fn show(bookings: Inject<BookingService>) -> laravel::Result<Response> {
    let (overview, currency_volumes) = bookings.overview().await.map_err(refused)?;
    ok(&Stats {
        overview,
        currency_volumes,
    })
}
