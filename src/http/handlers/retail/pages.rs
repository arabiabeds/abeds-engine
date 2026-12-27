//! The page of the retail site. It is one document for every address of the site, and its script draws the rest.

use abeds_auth::retail::Retail;
use jiff::Timestamp;
use laravel::http::Redirect;
use laravel::prelude::*;
use url::form_urlencoded::byte_serialize;

use crate::http::web_files;

/// Sends whoever is not signed in to the sign-in, which brings them back.
pub async fn show(retail: Inject<Retail>, request: Request) -> laravel::Result<Response> {
    if retail.principal(request.headers(), Timestamp::now()).await.is_some() {
        return web_files::page("retail/index.html").await;
    }
    let address = match request.path() {
        "/" => "/login".to_owned(),
        path => format!("/login?next={}", byte_serialize(path.as_bytes()).collect::<String>()),
    };
    Ok(Redirect::to(address).status(StatusCode::SEE_OTHER).into_response())
}
