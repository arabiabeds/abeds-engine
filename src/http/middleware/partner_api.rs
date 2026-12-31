//! The partner API at the address of the portal.

use abeds_partner_api::rest::belongs_here;
use abeds_partner_api::rest::oauth::CallerNetwork;
use laravel::http::{Middleware, Next};
use laravel::prelude::*;
use tower::ServiceExt as _;

use crate::config::sites::{Site, Sites};
use crate::http::caller;
use crate::services::partner_api::Rest;

/// Hands a request for the partner API to its own router and leaves everything else alone.
///
/// The pages of the portal call that API at their own address, and partners use the same one. The router is not a part of
/// the framework's, which would change what it hands on: it takes spaces away and makes nothing of an empty text. So this
/// stands in front of all other middleware.
pub struct PartnerApi {
    pub sites: Sites,
}

impl Middleware for PartnerApi {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        if !belongs_here(request.path()) || self.sites.at(&request.host()) != Site::Portal {
            return Ok(next.run(request).await);
        }
        let network = CallerNetwork(caller::network(&request));
        request.extensions_mut().insert(network);
        let router = laravel::resolve::<Rest>().await?.0.clone();
        let answer = router.oneshot(request.into_http()).await;
        Ok(Response::new(answer.unwrap_or_else(|never| match never {})))
    }
}
