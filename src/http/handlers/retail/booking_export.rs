//! The list of bookings as a file.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::bookings::Wanted;
use super::{Sheet, file};
use crate::http::retail::Agent;

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
    Query(sheet): Query<Sheet>,
) -> laravel::Result<Response> {
    let list = wanted.into();
    let export = service.export_bookings(&who, &list, &sheet.format, &sheet.lang);
    Ok(file(export.await?))
}
