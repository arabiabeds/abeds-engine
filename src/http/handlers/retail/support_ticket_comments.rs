//! What a user adds to a ticket.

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
    Params(ticket): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("ticket_id", &ticket)?;
    let NewComment { body } = read(&request)?;
    let ticket = service.comment_on_ticket(&who, id, &body).await?;
    answer(StatusCode::CREATED, &ticket)
}
