//! The rooms in an offer. Every answer is the whole offer, because its sums change with each of them.

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, id, ok, read};

/// Adds rates of a search.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(offer): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("offer_id", &offer)?;
    ok(&service.add_offer_lines(&who, id, &read(&request)?).await?)
}

/// Changes what the agent puts on top.
pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params((offer, line)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let (offer, line) = (id("offer_id", &offer)?, id("line_id", &line)?);
    ok(&service.price_offer_line(&who, offer, line, read(&request)?).await?)
}

pub async fn destroy(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params((offer, line)): Params<(String, String)>,
) -> laravel::Result<Response> {
    let (offer, line) = (id("offer_id", &offer)?, id("line_id", &line)?);
    ok(&service.delete_offer_line(&who, offer, line).await?)
}
