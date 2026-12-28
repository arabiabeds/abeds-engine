//! What a browser is told about every answer of this server.

use laravel::http::header::{
    CONTENT_SECURITY_POLICY, HeaderName, HeaderValue, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_FRAME_OPTIONS,
};
use laravel::http::{Middleware, Next};
use laravel::prelude::*;

use crate::config::sites::{Site, Sites};

/// Scripts come from here. Nothing else is run, whatever a hotel or a guest wrote into a name. Styles stand in the
/// markup, so those are allowed there. Cloudflare, in front of us, adds the two scripts of its own.
const FOR_STAFF: &str = "default-src 'self'; \
    script-src 'self' https://static.cloudflareinsights.com https://challenges.cloudflare.com; \
    style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: https:; \
    font-src 'self'; \
    connect-src 'self' https://cloudflareinsights.com; \
    frame-ancestors 'none'; \
    base-uri 'none'; \
    form-action 'self'; \
    object-src 'none'";

/// The same with the card providers, whose own frames take the number of the card.
const FOR_AGENTS: &str = "default-src 'self'; \
    script-src 'self' https://static.cloudflareinsights.com https://challenges.cloudflare.com https://js.stripe.com \
    https://cdn.checkout.com; \
    style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: https:; \
    font-src 'self'; \
    connect-src 'self' https://cloudflareinsights.com https://api.stripe.com https://*.checkout.com; \
    frame-src https://js.stripe.com https://hooks.stripe.com https://*.checkout.com; \
    frame-ancestors 'none'; \
    base-uri 'none'; \
    form-action 'self'; \
    object-src 'none'";

const ROBOTS: HeaderName = HeaderName::from_static("x-robots-tag");

/// It looks at the host and not at the route, because a refusal has no route.
pub struct SiteHeaders {
    pub sites: Sites,
    /// Whether browsers reach us over HTTPS. They are then never to try without it.
    pub is_secure: bool,
}

impl Middleware for SiteHeaders {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let site = self.sites.at(&request.host());
        let mut response = next.run(request).await;
        let headers = response.headers_mut();
        let policy = if site == Site::Retail { FOR_AGENTS } else { FOR_STAFF };
        headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
        headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        let referrer = HeaderValue::from_static("strict-origin-when-cross-origin");
        headers.insert(REFERRER_POLICY, referrer);
        if self.is_secure {
            let always = HeaderValue::from_static("max-age=31536000; includeSubDomains");
            headers.insert(STRICT_TRANSPORT_SECURITY, always);
        }
        if site == Site::SessionLog {
            headers.insert(ROBOTS, HeaderValue::from_static("noindex, nofollow"));
        }
        Ok(response)
    }
}
