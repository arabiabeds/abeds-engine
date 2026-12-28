//! A new password for an account of the portal, set by an operator.

use abeds_auth::accounts::Accounts;
use abeds_auth::internal::Operator;
use axum::Extension;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::answers::{id, ok};
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    password: String,
}

pub async fn store(
    accounts: Inject<Accounts>,
    Extension(operator): Extension<Operator>,
    Params(user): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let user_id = id("user_id", &user)?;
    let Form { password } = read(&request)?;
    let user = accounts.set_password(&operator, user_id, &password).await?;
    ok(&user)
}
