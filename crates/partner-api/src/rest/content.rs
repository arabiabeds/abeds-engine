//! `/content/properties`: the list, one property, its rooms, and the supplier's own document.

use std::sync::Arc;

use abeds_auth::Module;
use abeds_db::properties::Filter;
use axum::Router;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{MethodRouter, get};

use super::guard::{Caller, Guard};
use super::input::Query;
use super::output::{Failure, answer, stored};
use crate::content::{Contents, Paging};

type Engine = State<Arc<Contents>>;

pub fn routes(contents: Arc<Contents>, guard: &Arc<Guard>) -> Router {
    let open = |route: MethodRouter<Arc<Contents>>| guard.protect(Some(Module::Content), route);
    let mut router = Router::new()
        // Two older paths that clients still call.
        .route("/api/v1/properties/{property_id}", open(get(document)))
        .route("/api/v1/expedia/properties/{property_id}", open(get(property)));
    for api in ["/client/v1", "/api/v1"] {
        let list = format!("{api}/content/properties");
        router = router
            .route(&list, open(get(properties)))
            .route(&format!("{list}/{{property_id}}"), open(get(property)))
            .route(&format!("{list}/{{property_id}}/rooms"), open(get(rooms)))
            .route(&format!("{list}/{{property_id}}/raw"), open(get(document)));
    }
    router.with_state(contents)
}

async fn properties(
    State(contents): Engine,
    Caller { 0: caller, .. }: Caller,
    RawQuery(query): RawQuery,
) -> Result<Response, Failure> {
    let query = Query::parse(query.as_deref());
    let property_ids: Vec<String> = query.list("ids").into_iter().map(str::to_owned).collect();
    let filter = Filter {
        property_ids: &property_ids,
        text: query.text("q").trim(),
        city: query.text("city").trim(),
        country_code: query.text("country_code").trim(),
        star_min: query.decimal("star_min"),
        star_max: query.decimal("star_max"),
    };
    let paging = Paging {
        limit: query.number("limit", 0),
        offset: query.number("offset", 0),
        cursor: query.text("cursor"),
    };
    Ok(answer(
        StatusCode::OK,
        &contents.properties(&filter, paging, &caller).await?,
    ))
}

async fn property(
    State(contents): Engine,
    Caller { 0: caller, .. }: Caller,
    Path(property_id): Path<String>,
) -> Result<Response, Failure> {
    Ok(answer(StatusCode::OK, &contents.property(&property_id, &caller).await?))
}

async fn rooms(
    State(contents): Engine,
    Caller { 0: caller, .. }: Caller,
    Path(property_id): Path<String>,
) -> Result<Response, Failure> {
    Ok(answer(StatusCode::OK, &contents.rooms(&property_id, &caller).await?))
}

async fn document(Path(property_id): Path<String>) -> Result<Response, Failure> {
    Ok(stored(abeds_content::document(&property_id).await?))
}
