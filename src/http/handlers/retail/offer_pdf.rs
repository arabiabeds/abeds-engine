//! An offer as the customer gets it.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::{Paper, pdf};
use crate::http::retail::{Agent, id};

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(offer): Params<String>,
    Query(wanted): Query<Paper>,
) -> laravel::Result<Response> {
    let id = id("offer_id", &offer)?;
    let document = service.offer_document(&who, id, &wanted.lang).await?;
    let filename = document.filename.clone();
    Ok(pdf(&filename, &wanted, document.to_pdf().await?))
}
