//! The organization a platform owner works in. It is part of their session, so choosing one answers with a new cookie.

use abeds_auth::portal::{Portal, PortalPrincipal};
use abeds_db::organizations::{self, Organization};
use abeds_foundation::error::ApiError;
use axum::Extension;
use laravel::http::header::SET_COOKIE;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::http::answers::{done, ok, refused};
use crate::http::operator::read;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Choice {
    organization_id: i64,
}

#[derive(Serialize)]
struct Chosen {
    organization: Organization,
}

pub async fn store(
    portal: Inject<Portal>,
    Extension(mut user): Extension<PortalPrincipal>,
    request: Request,
) -> laravel::Result<Response> {
    let Choice { organization_id } = read(&request)?;
    if organization_id <= 0 {
        let error = ApiError::invalid("organization_id must be a positive integer");
        return Err(refused(error.with_field("organization_id")));
    }
    let organization = organizations::find(organization_id).await?;
    let organization = organization.ok_or_else(|| refused(ApiError::not_found("no such Organization")))?;
    if !organization.active {
        return Err(refused(ApiError::invalid("inactive Organizations cannot be selected")));
    }
    // Nobody works in an organization without a trace.
    organizations::note_visit(organization.id, &user.username, true).await?;
    user.selected_organization_id = Some(organization.id);
    let cookie = portal.session_cookie(request.headers(), &user);
    Ok(ok(&Chosen { organization })?.with_header(SET_COOKIE, cookie))
}

pub async fn destroy(
    portal: Inject<Portal>,
    Extension(mut user): Extension<PortalPrincipal>,
    request: Request,
) -> laravel::Result<Response> {
    let left = user.selected_organization_id.take();
    let left = left.ok_or_else(|| refused(ApiError::invalid("no Organization context is selected")))?;
    organizations::note_visit(left, &user.username, false).await?;
    let cookie = portal.session_cookie(request.headers(), &user);
    Ok(done()?.with_header(SET_COOKIE, cookie))
}
