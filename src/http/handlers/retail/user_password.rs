//! The password of another user, set by an admin.

use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::retail::{Agent, done, id, read};

#[derive(Default, Deserialize)]
#[serde(default)]
struct NewPassword {
    password: String,
}

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(user): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let user_id = id("user_id", &user)?;
    let NewPassword { password } = read(&request)?;
    service.reset_password(&who, user_id, &password).await?;
    done()
}
