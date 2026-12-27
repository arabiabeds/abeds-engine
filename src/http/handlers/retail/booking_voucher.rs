//! The voucher of a booking, for the guest and the hotel.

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
    let id = id("booking_id", &booking)?;
    let voucher = service.voucher(&who, id, &wanted.lang, wanted.price == "1").await?;
    let filename = voucher.filename.clone();
    Ok(pdf(&filename, &wanted, voucher.to_pdf().await?))
}
