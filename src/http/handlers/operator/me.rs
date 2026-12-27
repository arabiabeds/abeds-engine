//! The signed-in portal user, and which screens the portal shows them.

use abeds_auth::Modules;
use abeds_auth::portal::{Portal, Role};
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use laravel::prelude::*;
use serde::Serialize;

use super::session::is_enabled;
use crate::http::answers::{ok, refused};

/// The pages show what stands here and never work out themselves what somebody may do.
#[derive(Serialize)]
struct Me {
    username: String,
    role: Role,
    can_view_suppliers: bool,
    can_switch_organization: bool,
    screens: Vec<&'static str>,
    can_search_as: bool,
    /// 0 for nobody's choice.
    selected_organization_id: i64,
}

pub async fn show(portal: Inject<Portal>, modules: Inject<Modules>, request: Request) -> laravel::Result<Response> {
    is_enabled(&portal).await?;
    let user = portal.principal(request.headers(), Timestamp::now()).await;
    let user = user.ok_or_else(|| refused(ApiError::unauthorized("no active portal session")))?;
    ok(&Me {
        role: user.role,
        can_view_suppliers: user.is_operator(),
        can_switch_organization: user.can_switch_organization(),
        screens: user.screens(&modules),
        can_search_as: user.can_search_as(&modules),
        selected_organization_id: user.selected_organization_id.unwrap_or_default(),
        username: user.username,
    })
}
