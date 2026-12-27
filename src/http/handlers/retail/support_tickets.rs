//! What a user wants from our staff.

use abeds_retail::{RetailService, TicketPage};
use laravel::prelude::*;
use serde::Serialize;

use super::Page;
use crate::http::retail::{Agent, answer, id, ok, read};

#[derive(Serialize)]
struct Tickets {
    total: i64,
    tickets: Vec<TicketPage>,
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let (total, tickets) = service.tickets(&who, page.limit, page.offset).await?;
    ok(&Tickets { total, tickets })
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let ticket = service.open_ticket(&who, read(&request)?).await?;
    answer(StatusCode::CREATED, &ticket)
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(ticket): Params<String>,
) -> laravel::Result<Response> {
    ok(&service.ticket(&who, id("ticket_id", &ticket)?).await?)
}
