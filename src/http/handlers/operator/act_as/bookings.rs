//! What an operator books for an agency.

use std::sync::Arc;

use abeds_auth::internal::Operator;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::answer;
use crate::http::operator::read;
use crate::http::sessions::Session;

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let session = Session::of(&request);
    let service: Arc<RetailService> = service.into();
    let booked = service.book_on_behalf(&operator, session.0, read(&request)?).await?;
    answer(StatusCode::CREATED, &booked)
}
