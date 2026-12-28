//! The root agencies, which are customers of ours, and what is below them.

use abeds_auth::internal::Operator;
use abeds_db::retail_agencies::Agency;
use abeds_db::retail_users::RetailUser;
use abeds_retail::{OperatedAgency, RetailService};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Agencies {
    agencies: Vec<OperatedAgency>,
}

#[derive(Serialize)]
struct Created {
    agency: Agency,
    admin: Option<RetailUser>,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
) -> laravel::Result<Response> {
    let agencies = service.desk(&operator).agencies().await?;
    ok(&Agencies { agencies })
}

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    request: Request,
) -> laravel::Result<Response> {
    let (agency, admin) = service.desk(&operator).create_agency(read(&request)?).await?;
    answer(StatusCode::CREATED, &Created { agency, admin })
}

/// The agency with everything below it.
pub async fn show(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(agency): Params<String>,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let agencies = service.desk(&operator).agency_tree(agency_id).await?;
    ok(&Agencies { agencies })
}

pub async fn update(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(agency): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let change = read(&request)?;
    ok(&service.desk(&operator).update_agency(agency_id, change).await?)
}
