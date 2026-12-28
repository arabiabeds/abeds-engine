//! Which suppliers a client or an agency may be served. The route says which of the two it is about.

use abeds_auth::internal::Operator;
use abeds_db::supplier_access::Holder;
use abeds_registry::Registry;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::ok;
use crate::http::operator::read;

pub async fn show(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Extension(holder): Extension<Holder>,
) -> laravel::Result<Response> {
    ok(&registry.access(&operator, holder).await?)
}

pub async fn update(
    registry: Inject<Registry>,
    Extension(operator): Extension<Operator>,
    Extension(holder): Extension<Holder>,
    request: Request,
) -> laravel::Result<Response> {
    let form = read(&request)?;
    ok(&registry.change_access(&operator, holder, form).await?)
}
