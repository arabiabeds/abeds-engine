//! The page where our staff and the developers of partners sign in.

use abeds_auth::portal::{Portal, safe_next};
use jiff::Timestamp;
use laravel::config::Section;
use laravel::prelude::*;

use super::session::is_enabled;
use crate::config::sites::{Site, Sites};
use crate::http::operator::see_other;
use crate::http::web_files;

#[laravel::query]
pub struct Wanted {
    /// The address on this site that the user came for.
    #[default]
    next: String,
}

/// The host of the session log has a page of its own, and the accounts are the same.
pub async fn show(
    portal: Inject<Portal>,
    sites: Section<Sites>,
    Query(wanted): Query<Wanted>,
    request: Request,
) -> laravel::Result<Response> {
    is_enabled(&portal).await?;
    if portal.principal(request.headers(), Timestamp::now()).await.is_some() {
        return Ok(see_other("/"));
    }
    // The script of the page goes there after the sign-in. It only looks at the first two letters and lets
    // `/\elsewhere.example` through, so somebody could send a link to our sign-in that ends at a copy of it.
    if !wanted.next.is_empty() && safe_next(&wanted.next).is_none() {
        return Ok(see_other("/login"));
    }
    let is_log = sites.at(&request.host()) == Site::SessionLog;
    web_files::page(if is_log { "log/login.html" } else { "login.html" }).await
}
