//! How much each address loads of the photos partners get from us. What this server has counted is there at once, that of
//! the Go service after a minute.

use std::collections::BTreeMap;

use abeds_db::image_cdn::{self, Usage};
use laravel::config::Section;
use laravel::prelude::*;
use serde::Serialize;

use crate::config::partner_api::Images;
use crate::http::answers::ok;
use crate::services::photos::{OwnPhotos, write_counters};

const USUAL_DAYS: i32 = 30;
const MOST_DAYS: i32 = 366;

#[laravel::query]
pub struct Period {
    #[default]
    days: i32,
}

#[derive(Default, Serialize)]
struct Total {
    requests: i64,
    bytes: i64,
}

#[derive(Serialize)]
struct Report {
    mode: String,
    days: i32,
    /// By outcome.
    totals: BTreeMap<String, Total>,
    rows: Vec<Usage>,
}

pub async fn index(
    images: Section<Images>,
    photos: Inject<OwnPhotos>,
    Query(period): Query<Period>,
) -> laravel::Result<Response> {
    let days = if period.days <= 0 {
        USUAL_DAYS
    } else {
        period.days.min(MOST_DAYS)
    };
    write_counters(photos).await?;
    let rows = image_cdn::usage(days).await?;
    let mut totals: BTreeMap<String, Total> = BTreeMap::new();
    for row in &rows {
        let total = totals.entry(row.outcome.clone()).or_default();
        total.requests += row.requests;
        total.bytes += row.bytes;
    }
    ok(&Report {
        mode: images.mode(),
        days,
        totals,
        rows,
    })
}
