//! The invoice our accounting made for a booking.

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
    let invoice = service.invoice(&who, id("booking_id", &booking)?).await?;
    Ok(pdf(&invoice.filename, &wanted, invoice.pdf))
}
