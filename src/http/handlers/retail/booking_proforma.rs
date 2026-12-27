//! What the agency owes for a booking, on paper.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::{Paper, pdf};
use crate::http::retail::{Agent, id};

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(booking): Params<String>,
    Query(wanted): Query<Paper>,
) -> laravel::Result<Response> {
    let proforma = service
        .proforma(&who, id("booking_id", &booking)?, &wanted.lang)
        .await?;
    let filename = proforma.filename.clone();
    Ok(pdf(&filename, &wanted, proforma.to_pdf().await?))
}
