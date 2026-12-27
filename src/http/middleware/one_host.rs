//! Refuses a request that says it was made to another host than the one it names.

use laravel::http::header::HOST;
use laravel::http::{Next, middleware};
use laravel::prelude::*;

/// The framework picks the site by `X-Forwarded-Host` when a proxy sends one. Ours passes the host on as it is, so another
/// one in that header comes from the caller. The answer would be a page of one site at the address of another, and
/// Cloudflare could keep it there for everybody.
///
/// The partner API is answered before this. Partners may call it through a proxy of their own that names their host, and
/// no answer of it depends on one.
#[middleware]
pub async fn check_host(request: Request, next: Next) -> laravel::Result<Response> {
    let forwarded = request.header("x-forwarded-host");
    if forwarded.is_some() && forwarded != request.header(HOST) {
        return Err(laravel::abort(400));
    }
    Ok(next.run(request).await)
}
