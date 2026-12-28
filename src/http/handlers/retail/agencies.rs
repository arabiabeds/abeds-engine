//! The user's own agency and those below it.

use abeds_db::retail_agencies::Agency;
use abeds_db::retail_users::RetailUser;
use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::retail::{Agent, answer, id, ok, read};

#[derive(Serialize)]
struct Agencies {
    agencies: Vec<Agency>,
}

#[derive(Serialize)]
struct Created {
    agency: Agency,
    admin: Option<RetailUser>,
}

pub async fn index(service: Inject<RetailService>, who: Authenticated<Agent>) -> laravel::Result<Response> {
    let agencies = service.agencies(&who).await?;
    ok(&Agencies { agencies })
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let (agency, admin) = service.create_agency(&who, read(&request)?).await?;
    answer(StatusCode::CREATED, &Created { agency, admin })
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
) -> laravel::Result<Response> {
    ok(&service.agency(&who, id("agency_id", &agency)?).await?)
}

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    ok(&service.update_agency(&who, agency_id, read(&request)?).await?)
}
