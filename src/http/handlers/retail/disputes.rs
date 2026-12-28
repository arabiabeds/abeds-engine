//! What agencies complain about.

use abeds_retail::{DisputePage, RetailService, WantedDisputes};
use laravel::prelude::*;
use serde::Serialize;

use super::Page;
use crate::http::retail::{Agent, answer, id, ok, read};

/// Zero, or anything that is no number, asks for all.
#[laravel::query]
pub struct Wanted {
    #[default]
    booking_id: i64,
    #[default]
    agency_id: i64,
    #[default]
    status: String,
}

#[derive(Serialize)]
struct Disputes {
    total: i64,
    disputes: Vec<DisputePage>,
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let wanted = WantedDisputes {
        booking_id: wanted.booking_id,
        agency_id: wanted.agency_id,
        status: wanted.status,
    };
    let (total, disputes) = service.disputes(&who, wanted, page.limit, page.offset).await?;
    ok(&Disputes { total, disputes })
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let dispute = service.raise_dispute(&who, read(&request)?).await?;
    answer(StatusCode::CREATED, &dispute)
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(dispute): Params<String>,
) -> laravel::Result<Response> {
    ok(&service.dispute(&who, id("dispute_id", &dispute)?).await?)
}
