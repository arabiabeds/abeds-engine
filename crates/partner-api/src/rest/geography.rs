//! `/geography`: regions, one region, and suggestions for a destination field.

use std::sync::Arc;

use abeds_auth::Module;
use abeds_content::suggest;
use abeds_db::regions::Filter;
use axum::Router;
use axum::extract::{Path, RawQuery};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{MethodRouter, get};

use super::guard::Guard;
use super::input::Query;
use super::output::{Failure, answer};
use crate::geography::{self, Include};
use crate::v1::geography::SuggestionList;

pub fn routes(guard: &Arc<Guard>) -> Router {
    let open = |route: MethodRouter| guard.protect(Some(Module::Geography), route);
    let mut router = Router::new()
        // Two older paths that clients still call.
        .route("/api/v1/regions/search", open(get(regions)))
        .route("/api/v1/expedia/autocomplete", open(get(suggestions)));
    for api in ["/client/v1", "/api/v1"] {
        router = router
            .route(&format!("{api}/geography/regions"), open(get(regions)))
            .route(&format!("{api}/geography/regions/{{region_id}}"), open(get(region)))
            .route(&format!("{api}/geography/autocomplete"), open(get(suggestions)));
    }
    router
}

async fn regions(RawQuery(query): RawQuery) -> Result<Response, Failure> {
    let query = Query::parse(query.as_deref());
    let kinds: Vec<String> = query.list("type").into_iter().map(str::to_lowercase).collect();
    let filter = Filter {
        text: query.text("q").trim(),
        kinds: &kinds,
        country_code: query.text("country_code").trim(),
    };
    let regions = geography::regions(&filter, query.number("limit", 0), query.number("offset", 0)).await?;
    Ok(answer(StatusCode::OK, &regions))
}

async fn region(Path(region_id): Path<String>, RawQuery(query): RawQuery) -> Result<Response, Failure> {
    let query = Query::parse(query.as_deref());
    let include = Include::of(query.list("include"));
    Ok(answer(
        StatusCode::OK,
        &geography::region_of(&region_id, include).await?,
    ))
}

async fn suggestions(RawQuery(query): RawQuery) -> Result<Response, Failure> {
    let query = Query::parse(query.as_deref());
    let items = suggest(query.text("q"), query.number("limit", 0)).await?;
    Ok(answer(StatusCode::OK, &SuggestionList { items }))
}
