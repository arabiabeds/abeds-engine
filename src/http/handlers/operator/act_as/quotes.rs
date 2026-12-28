//! The price of an offer for an agency, before an operator books it for them.

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::ok;
use crate::http::operator::read;
use crate::http::sessions::Session;

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let session = Session::of(&request);
    let quoted = service
        .desk(&operator)
        .quote_on_behalf(session.0, read(&request)?)
        .await?;
    ok(&quoted)
}
