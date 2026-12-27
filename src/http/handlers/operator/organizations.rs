//! The organizations a platform owner can work in.

use abeds_db::organizations::{self, Organization};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::ok;

#[derive(Serialize)]
struct Organizations {
    organizations: Vec<Organization>,
}

pub async fn index() -> laravel::Result<Response> {
    let organizations = organizations::all().await?;
    ok(&Organizations { organizations })
}
