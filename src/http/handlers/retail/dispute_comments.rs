//! What an agency adds to a dispute in words.

use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::retail::{Agent, answer, id, read};

#[derive(Default, Deserialize)]
#[serde(default)]
struct NewComment {
    body: String,
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(dispute): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("dispute_id", &dispute)?;
    let NewComment { body } = read(&request)?;
    let dispute = service.comment_on_dispute(&who, id, &body).await?;
    answer(StatusCode::CREATED, &dispute)
}
