//! The outline of a destination, as an operator draws it. A search looks for hotels inside it.

use abeds_auth::internal::Operator;
use abeds_db::geography;
use abeds_foundation::error::ApiError;
use axum::Extension;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::invalid;
use super::polygon::{Geometry, multi_polygon};
use crate::http::answers::{ok, refused};
use crate::http::operator::read_up_to;

/// The largest outline of a supplier has 1.2 MB, and one with line breaks and spaces is larger.
pub const MAX_BODY: usize = 4 << 20;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Form {
    geometry: Option<Geometry>,
}

#[derive(Serialize)]
struct Drawn<'a> {
    destination_id: &'a str,
    updated_by: &'a str,
}

pub async fn update(
    Extension(operator): Extension<Operator>,
    Params(destination): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let form: Form = read_up_to(MAX_BODY, &request)?;
    let geometry = form
        .geometry
        .ok_or_else(|| invalid("geometry", "geometry is required"))?;
    let outline = multi_polygon(&geometry).map_err(|reason| {
        let message = format!("geometry must be a valid GeoJSON Polygon or MultiPolygon: {reason}");
        invalid("geometry", &message)
    })?;
    if !geography::draw_outline(&destination, &outline, &operator.name).await? {
        let message = format!("no such destination: {destination}");
        return Err(refused(ApiError::not_found(message)));
    }
    ok(&Drawn {
        destination_id: &destination,
        updated_by: &operator.name,
    })
}

pub async fn destroy(Params(destination): Params<String>) -> laravel::Result<StatusCode> {
    if !geography::forget_outline(&destination).await? {
        let message = format!("destination {destination} has no override to remove");
        return Err(refused(ApiError::not_found(message)));
    }
    Ok(StatusCode::NO_CONTENT)
}
