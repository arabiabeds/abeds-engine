//! The bookings of a period as a file.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::report::Wanted;
use super::{Sheet, file};
use crate::http::retail::Agent;

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Query(wanted): Query<Wanted>,
    Query(sheet): Query<Sheet>,
) -> laravel::Result<Response> {
    let export = service.export_report(&who, wanted.into(), &sheet.format, &sheet.lang);
    Ok(file(export.await?))
}
