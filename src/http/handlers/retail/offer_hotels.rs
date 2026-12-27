//! The hotels in an offer.

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, id, ok};

/// Takes a hotel out, with all its rooms.
pub async fn destroy(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params((offer, property)): Params<(String, String)>,
) -> laravel::Result<Response> {
    let id = id("offer_id", &offer)?;
    ok(&service.delete_offer_hotel(&who, id, &property).await?)
}
