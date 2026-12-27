//! The signed-in user's own password.

use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::retail::{Agent, done, read};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Passwords {
    current_password: String,
    new_password: String,
}

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let passwords: Passwords = read(&request)?;
    service
        .change_password(&who, &passwords.current_password, &passwords.new_password)
        .await?;
    done()
}
