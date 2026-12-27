//! How long the pages take, for whoever watches the service.

use std::time::Instant;

use abeds_foundation::metrics;
use laravel::http::Next;
use laravel::prelude::*;

/// Counts the answers of the routes it stands on. The partner API counts its own.
#[laravel::http::middleware]
pub async fn measured(request: Request, next: Next) -> laravel::Result<Response> {
    let route = request.current_route();
    let route = route.map(|route| format!("{} {}", request.method(), route.uri()));
    let started = Instant::now();
    let response = next.run(request).await;
    if let Some(route) = route {
        metrics::request(&route, response.status().as_u16(), started.elapsed());
    }
    Ok(response)
}
