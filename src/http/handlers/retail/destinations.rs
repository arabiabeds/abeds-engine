//! Places and hotels for what an agent has typed so far.

use abeds_retail::{Destination, RetailService};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::retail::{Agent, ok};

#[laravel::query]
pub struct Typed {
    #[default]
    q: String,
}

#[derive(Serialize)]
struct Destinations {
    destinations: Vec<Destination>,
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(typed): Query<Typed>,
) -> laravel::Result<Response> {
    let destinations = service.destinations(&who, &typed.q).await?;
    ok(&Destinations { destinations })
}
