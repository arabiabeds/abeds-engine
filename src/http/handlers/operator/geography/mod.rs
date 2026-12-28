//! The map, as an operator corrects it: the name and the centre of a region, more spellings that find it, and the outline
//! of its destination. Suppliers send the rest, and a sync never touches a correction.

pub mod destination_outline;
mod polygon;
pub mod region_aliases;
pub mod region_correction;
pub mod regions;

use abeds_db::geography;
use abeds_foundation::error::ApiError;
use laravel::db;
use laravel::prelude::*;

use crate::http::answers::{answer, refused};

/// The region as it is now, which every change of it answers.
async fn shown(status: StatusCode, region_id: &str) -> laravel::Result<Response> {
    let region = geography::region(region_id).await?;
    answer(status, &region.ok_or_else(|| no_such_region(region_id))?)
}

fn no_such_region(region_id: &str) -> laravel::Error {
    refused(ApiError::not_found(format!("no such region: {region_id}")))
}

/// A row that needs its region cannot be written without it.
fn needs_region(error: laravel::Error, region_id: &str) -> laravel::Error {
    if db::is_foreign_key_violation(&error) {
        no_such_region(region_id)
    } else {
        error
    }
}

fn invalid(field: &str, message: &str) -> laravel::Error {
    refused(ApiError::invalid(message).with_field(field))
}
