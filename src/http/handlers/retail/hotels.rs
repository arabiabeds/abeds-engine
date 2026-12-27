//! One hotel's own page.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::OpenedFrom;
use crate::http::retail::{Agent, ok};

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(hotel): Params<String>,
    Query(from): Query<OpenedFrom>,
) -> laravel::Result<Response> {
    ok(&service.hotel(&who, &hotel, &from.sid).await?)
}
