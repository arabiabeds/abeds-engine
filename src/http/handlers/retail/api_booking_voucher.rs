//! The voucher of a booking of the agency's API client.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::{Paper, pdf};
use crate::http::retail::Agent;

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(itinerary_id): Params<String>,
    Query(wanted): Query<Paper>,
) -> laravel::Result<Response> {
    let with_price = wanted.price == "1";
    let voucher = service.api_voucher(&who, &itinerary_id, &wanted.lang, with_price);
    let voucher = voucher.await?;
    let filename = voucher.filename.clone();
    Ok(pdf(&filename, &wanted, voucher.to_pdf().await?))
}
