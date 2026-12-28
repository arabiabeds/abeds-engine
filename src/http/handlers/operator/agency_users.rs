//! The users of any agency.

use abeds_auth::internal::Operator;
use abeds_db::retail_users::RetailUser;
use abeds_retail::RetailService;
use axum::Extension;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Users {
    users: Vec<RetailUser>,
}

/// Comes along with a change, for a user who cannot set a new one themselves.
#[derive(Default, Deserialize)]
#[serde(default)]
struct NewPassword {
    password: String,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(agency): Params<String>,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let users = service.desk(&operator).users(agency_id).await?;
    ok(&Users { users })
}

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(agency): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let user = service.desk(&operator).create_user(agency_id, read(&request)?).await?;
    answer(StatusCode::CREATED, &user)
}

pub async fn update(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(user): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let user_id = id("user_id", &user)?;
    let change = read(&request)?;
    let NewPassword { password } = read(&request)?;
    let user = service.desk(&operator).update_user(user_id, change, &password).await?;
    ok(&user)
}
