//! What an agency can still spend.

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, id, ok};

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
) -> laravel::Result<Response> {
    ok(&service.credit(&who, id("agency_id", &agency)?).await?)
}
