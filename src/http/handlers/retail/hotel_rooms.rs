//! The photos and taxes of the rooms a search offers in a hotel, and the rooms that are not free.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::OpenedFrom;
use crate::http::retail::{Agent, ok};

pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(hotel): Params<String>,
    Query(from): Query<OpenedFrom>,
) -> laravel::Result<Response> {
    ok(&service.hotel_rooms(&who, &hotel, &from.sid).await?)
}
