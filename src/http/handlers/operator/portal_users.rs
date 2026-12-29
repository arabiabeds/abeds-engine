//! The accounts of the portal: our own staff, and the developers of our partners.

use std::sync::Arc;

use abeds_auth::accounts::{AccountChange, Accounts};
use abeds_auth::internal::Operator;
use abeds_db::portal_users::Account;
use abeds_db::to_the_end;
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Users {
    users: Vec<Account>,
}

pub async fn index(accounts: Inject<Accounts>, Extension(operator): Extension<Operator>) -> laravel::Result<Response> {
    let users = accounts.list(&operator).await?;
    ok(&Users { users })
}

pub async fn store(
    accounts: Inject<Accounts>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let user = accounts.create(&operator, &read(&request)?).await?;
    answer(StatusCode::CREATED, &user)
}

pub async fn update(
    accounts: Inject<Accounts>,
    Extension(operator): Extension<Operator>,
    Params(user): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let user_id = id("user_id", &user)?;
    let change: AccountChange = read(&request)?;
    let accounts: Arc<Accounts> = accounts.into();
    let work = async move { accounts.update(&operator, user_id, &change).await };
    ok(&to_the_end(work).await??)
}

pub async fn destroy(
    accounts: Inject<Accounts>,
    Extension(operator): Extension<Operator>,
    Params(user): Params<String>,
) -> laravel::Result<Response> {
    let user_id = id("user_id", &user)?;
    let accounts: Arc<Accounts> = accounts.into();
    to_the_end(async move { accounts.delete(&operator, user_id).await }).await??;
    Ok(StatusCode::NO_CONTENT.into_response())
}
