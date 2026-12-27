//! The ledger of an agency as a file.

use abeds_retail::RetailService;
use laravel::prelude::*;

use super::{Sheet, file};
use crate::http::retail::{Agent, id};

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(agency): Params<String>,
    Query(sheet): Query<Sheet>,
) -> laravel::Result<Response> {
    let agency_id = id("agency_id", &agency)?;
    let export = service.export_ledger(&who, agency_id, &sheet.format, &sheet.lang);
    Ok(file(export.await?))
}
