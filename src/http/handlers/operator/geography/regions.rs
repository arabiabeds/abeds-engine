//! The regions with what an operator made of them.

use abeds_db::geography::{self, Filter, Region};
use laravel::prelude::*;
use serde::Serialize;

use super::{invalid, shown};
use crate::http::answers::ok;

const USUAL: i64 = 25;
const MOST: i64 = 100;
/// A page further back takes seconds: a filter finds the region sooner.
const LAST_OFFSET: i64 = 10_000;

#[laravel::query]
pub struct Wanted {
    #[default]
    q: String,
    #[default]
    r#type: String,
    #[default]
    country_code: String,
    #[default]
    only_customised: String,
    #[default]
    limit: i64,
    #[default]
    offset: i64,
}

#[derive(Serialize)]
struct Regions {
    total: u64,
    returned: usize,
    limit: i64,
    offset: i64,
    only_customised: bool,
    regions: Vec<Region>,
}

pub async fn index(Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let offset = wanted.offset.max(0);
    if offset > LAST_OFFSET {
        let message = "offset must not exceed 10000; narrow the query with filters";
        return Err(invalid("offset", message));
    }
    let limit = if wanted.limit <= 0 {
        USUAL
    } else {
        wanted.limit.min(MOST)
    };
    let mut filter = Filter {
        text: wanted.q.trim(),
        kind: wanted.r#type.trim(),
        country_code: wanted.country_code.trim(),
        is_customized: wanted.only_customised == "true",
    };
    // Nobody needs the first page of a million regions, but everybody what our own people changed.
    if filter.text.is_empty() && filter.kind.is_empty() && filter.country_code.is_empty() {
        filter.is_customized = true;
    }
    let regions = geography::page(&filter, offset.unsigned_abs(), limit.unsigned_abs()).await?;
    ok(&Regions {
        total: geography::count(&filter).await?,
        returned: regions.len(),
        limit,
        offset,
        only_customised: filter.is_customized,
        regions,
    })
}

pub async fn show(Params(region): Params<String>) -> laravel::Result<Response> {
    shown(StatusCode::OK, &region).await
}
