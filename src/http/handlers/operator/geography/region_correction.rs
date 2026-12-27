//! What an operator says about a region instead of the supplier.

use abeds_auth::internal::Operator;
use abeds_db::geography::{self, Correction};
use abeds_foundation::error::ApiError;
use axum::Extension;
use laravel::prelude::*;

use super::{invalid, needs_region, shown};
use crate::http::answers::refused;
use crate::http::operator::read;

const LONGEST_COUNTRY_CODE: usize = 8;

/// Replaces the whole correction. A field that is missing or empty shows what the supplier sent again.
pub async fn update(
    Extension(operator): Extension<Operator>,
    Params(region): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form: Correction = read(&request)?;
    let correction = Correction {
        name: given(form.name),
        name_full: given(form.name_full),
        country_code: given(form.country_code),
        notes: given(form.notes),
        ..form
    };
    check(&correction)?;
    let written = geography::correct(&region, &correction, &operator.name).await;
    written.map_err(|error| needs_region(error, &region))?;
    shown(StatusCode::OK, &region).await
}

pub async fn destroy(Params(region): Params<String>) -> laravel::Result<Response> {
    if !geography::forget_correction(&region).await? {
        let message = format!("region {region} has no override to remove");
        return Err(refused(ApiError::not_found(message)));
    }
    shown(StatusCode::OK, &region).await
}

fn check(correction: &Correction) -> laravel::Result<()> {
    let (latitude, longitude) = (correction.center_latitude, correction.center_longitude);
    if latitude.is_some_and(|latitude| latitude.abs() > 90.0) {
        return Err(invalid("center_latitude", "center_latitude must be between -90 and 90"));
    }
    if longitude.is_some_and(|longitude| longitude.abs() > 180.0) {
        let message = "center_longitude must be between -180 and 180";
        return Err(invalid("center_longitude", message));
    }
    // The other half would be the supplier's, and both together a place that nobody meant.
    if latitude.is_some() != longitude.is_some() {
        let message = "center_latitude and center_longitude must be set together or both left empty";
        return Err(refused(ApiError::invalid(message)));
    }
    let country_code = correction.country_code.as_deref().unwrap_or_default();
    if country_code.chars().count() > LONGEST_COUNTRY_CODE {
        return Err(invalid("country_code", "country_code is at most 8 characters"));
    }
    Ok(())
}

fn given(text: Option<String>) -> Option<String> {
    let text = text?.trim().to_owned();
    (!text.is_empty()).then_some(text)
}
