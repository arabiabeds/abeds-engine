//! The e-mail with a wish goes to the supplier once more.

use abeds_booking::BookingService;
use laravel::prelude::*;

use super::change_requests::Done;
use crate::http::answers::{ok, refused};

pub async fn store(bookings: Inject<BookingService>, Params(id): Params<String>) -> laravel::Result<Response> {
    let asked = BookingService::ask_supplier_again(&bookings.into(), id.trim()).await;
    ok(&Done {
        success: true,
        change_request: asked.map_err(refused)?,
    })
}
