//! Route definitions, one module per site or surface.
//!
//! ```text
//! host             modules                            what is there
//! the portal's     portal, operator, web              the screens of our staff, what they call, the developer pages,
//!                                                     and the photos that partners show
//! RETAIL_HOST      retail                             the agencies' site and its API
//! SESSION_LOG_HOST session_log                        the session log alone
//! ```
//!
//! The partner API is at the portal's address too, but in a router of its own that comes before these.

pub mod operator;
pub mod portal;
pub mod retail;
pub mod session_log;
pub mod web;

use std::time::Duration;

use abeds_auth::client::{Module, Modules};
use laravel::config::Config;
use laravel::prelude::*;

use crate::config::partner_api::PartnerApi;
use crate::config::sites::Sites;
use crate::http::middleware::measured;

/// A supplier can take more than a minute to book. What it does is written down even when nobody waits for it any more.
const SUPPLIER: Duration = Duration::from_secs(120);

/// One request can be about four cards.
const CARD_PROVIDER: Duration = Duration::from_secs(120);

/// The addresses of every site, all of them measured.
pub fn sites(route: &mut Router, config: &Config) {
    // A name that is no module stops the server when the partner API reads the same setting.
    let modules = Modules::parse(&config.section::<PartnerApi>().modules);
    let has_mapping = modules.is_ok_and(|modules| modules.allow(Module::SupplierMapping));
    let sites = config.section::<Sites>();
    route.middleware(measured).group(|route| {
        operator::routes(route, has_mapping);
        portal::routes(route, &config.app.resource_path("web"));
        for host in sites.retail_hosts() {
            retail::routes(route, &host);
        }
        for host in sites.session_log_hosts() {
            session_log::routes(route, &host);
        }
    });
}

/// Whether a program asks for an address and not a person, also for one that does not exist.
pub fn is_for_scripts(path: &str) -> bool {
    ["/portal/", "/internal/", "/dev/api/", "/cdn/"]
        .iter()
        .any(|surface| path.starts_with(surface))
}

/// Ends the addresses of a site. Without it those of the portal, which name no host, would answer on every other one.
async fn nothing_else() -> laravel::Error {
    laravel::abort(404)
}
