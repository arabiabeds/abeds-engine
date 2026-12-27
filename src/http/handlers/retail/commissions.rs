//! What we owe an agency for card payments.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::Page;
use crate::http::retail::{Agent, ok};

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    ok(&service.commissions(&who, page.limit, page.offset).await?)
}
