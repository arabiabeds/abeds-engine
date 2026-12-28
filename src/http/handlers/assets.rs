//! What the pages of a site load. The routes say which files a site has.

use laravel::prelude::*;

use crate::http::web_files;

#[laravel::query]
pub struct Named {
    /// The hash of the content that the page wanted.
    v: Option<String>,
}

/// The address says which file it is, the same way as the folder.
pub async fn show(Query(named): Query<Named>, request: Request) -> laravel::Result<Response> {
    let path = request.path().trim_start_matches('/');
    web_files::asset(path, named.v.as_deref()).await
}
