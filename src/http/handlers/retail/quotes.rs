//! Asking the supplier for the price of the rates an agent picked.

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, ok, read};
use crate::http::sessions::Session;

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let Session(recorder) = Session::of(&request);
    ok(&*service.quote(&who, recorder, read(&request)?).await?)
}
