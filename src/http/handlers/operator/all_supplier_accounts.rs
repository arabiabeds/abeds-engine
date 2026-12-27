//! The logins at every supplier.

use abeds_auth::internal::Operator;
use abeds_registry::Registry;
use axum::Extension;
use laravel::prelude::*;

use crate::http::answers::ok;

pub async fn index(registry: Inject<Registry>, Extension(operator): Extension<Operator>) -> laravel::Result<Response> {
    ok(&registry.all_accounts(&operator).await?)
}
