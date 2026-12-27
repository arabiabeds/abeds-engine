//! The clients and agencies an operator can choose from to search as.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use abeds_search::act_as::Subject;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;

const USUAL: usize = 50;
const MOST: usize = 100;

#[laravel::query]
pub struct Wanted {
    #[default]
    q: String,
    #[default]
    limit: String,
}

#[derive(Serialize)]
struct Subjects {
    subjects: Vec<Subject>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Query(wanted): Query<Wanted>,
) -> laravel::Result<Response> {
    let limit = wanted.limit.parse().ok().filter(|limit| *limit > 0).unwrap_or(USUAL);
    let desk = service.desk(&operator);
    let subjects = desk.subjects(wanted.q.trim(), limit.min(MOST)).await?;
    ok(&Subjects { subjects })
}
