//! What agents offer to their customers before anything is booked.

use abeds_retail::{OfferPage, RetailService};
use laravel::prelude::*;
use serde::Serialize;

use super::Page;
use crate::http::retail::{Agent, answer, done, id, ok, read};

#[laravel::query]
pub struct Wanted {
    /// A part of the title or of the customer's name.
    #[default]
    q: String,
}

#[derive(Serialize)]
struct Offers {
    total: i64,
    offers: Vec<OfferPage>,
}

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
    Query(page): Query<Page>,
) -> laravel::Result<Response> {
    let (total, offers) = service.offers(&who, &wanted.q, page.limit, page.offset).await?;
    ok(&Offers { total, offers })
}

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let offer = service.create_offer(&who, read(&request)?).await?;
    answer(StatusCode::CREATED, &offer)
}

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(offer): Params<String>,
) -> laravel::Result<Response> {
    ok(&service.offer(&who, id("offer_id", &offer)?).await?)
}

pub async fn update(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(offer): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("offer_id", &offer)?;
    ok(&service.update_offer(&who, id, read(&request)?).await?)
}

pub async fn destroy(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(offer): Params<String>,
) -> laravel::Result<Response> {
    service.delete_offer(&who, id("offer_id", &offer)?).await?;
    done()
}
