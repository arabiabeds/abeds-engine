//! The users of an agency.

use abeds_db::retail_users::RetailUser;
use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::retail::{Agent, answer, id, ok, read};

#[derive(Serialize)]
struct Users {
    users: Vec<RetailUser>,
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
) -> laravel::Result<Response> {
    let users = service.users(&who, id("agency_id", &agency)?).await?;
    ok(&Users { users })
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let user = service.create_user(&who, agency_id, read(&request)?).await?;
    answer(StatusCode::CREATED, &user)
}

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(user): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let user_id = id("user_id", &user)?;
    ok(&service.update_user(&who, user_id, read(&request)?).await?)
}
