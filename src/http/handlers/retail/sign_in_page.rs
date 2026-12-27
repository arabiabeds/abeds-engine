//! The page where agents sign in.

use abeds_auth::portal::safe_next;
use abeds_auth::retail::Retail;
use jiff::Timestamp;
use laravel::http::Redirect;
use laravel::prelude::*;

use crate::http::web_files;

#[laravel::query]
pub struct Wanted {
    /// The address on this site that the user came for.
    #[default]
    next: String,
}

pub async fn show(retail: Inject<Retail>, Query(wanted): Query<Wanted>, request: Request) -> laravel::Result<Response> {
    let elsewhere = if retail.principal(request.headers(), Timestamp::now()).await.is_some() {
        Some("/")
    } else if !wanted.next.is_empty() && safe_next(&wanted.next).is_none() {
        // The script of the page only looks at the first two letters, and a browser takes `/\elsewhere.example` for
        // another site: somebody could send an agent a link to our sign-in that ends at a copy of it.
        Some("/login")
    } else {
        None
    };
    match elsewhere {
        Some(address) => Ok(Redirect::to(address).status(StatusCode::SEE_OTHER).into_response()),
        None => web_files::page("retail/login.html").await,
    }
}
