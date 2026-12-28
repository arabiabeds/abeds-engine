//! The logo of an agency.

use abeds_retail::RetailService;
use laravel::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::retail::{Agent, done, id, read_up_to};

/// 512 KB of picture are about 700 KB of base64.
const MAX_BODY: usize = 1 << 20;

#[derive(Default, Deserialize)]
#[serde(default)]
struct NewLogo {
    data: String,
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
) -> laravel::Result<Response> {
    let logo = service.logo(&who, id("agency_id", &agency)?).await?;
    // The address stays the same when the picture changes, so a browser has to ask each time.
    let headers = [
        (CONTENT_TYPE, logo.content_type),
        (CACHE_CONTROL, "private, no-cache".to_owned()),
    ];
    Ok((headers, logo.data).into_response())
}

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let NewLogo { data } = read_up_to(MAX_BODY, &request)?;
    service.set_logo(&who, agency_id, data).await?;
    done()
}

pub async fn destroy(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
) -> laravel::Result<Response> {
    service.delete_logo(&who, id("agency_id", &agency)?).await?;
    done()
}
