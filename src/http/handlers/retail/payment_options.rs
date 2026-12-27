//! Whether and how the checkout can take cards.

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, ok};

pub async fn show(service: Inject<RetailService>, _: Authenticated<Agent>) -> laravel::Result<Response> {
    ok(&service.payment_options())
}
