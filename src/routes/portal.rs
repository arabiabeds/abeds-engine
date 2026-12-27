//! The pages of the portal: the screens of our staff, what developers of partners need, and the photos that partners
//! show.

use std::path::Path;

use laravel::http::middleware::CacheHeaders;
use laravel::prelude::*;

use crate::http::handlers::developer::{keys, openapi, postman, protos, sdk};
use crate::http::handlers::operator::sign_in_page;
use crate::http::handlers::{assets, photos};
use crate::http::operator::{Who, signed_in};
use crate::http::web_files::{at_the_root, page, served};

/// The addresses of the one document that has all screens. `web/app.js` knows the same ones and draws them.
const SCREENS: [&str; 8] = [
    "/",
    "/search",
    "/property/{*rest}",
    "/bookings",
    "/bookings/{*rest}",
    "/webhooks",
    "/admin",
    "/admin/{*rest}",
];

/// `web` is the folder of the pages. Each file in it has a route of its own: a route for any name would stand in front of
/// the files in `public/` and of the page for what does not exist.
pub fn routes(route: &mut Router, web: &Path) {
    route.middleware(served()).group(|route| {
        route.get("/login", sign_in_page::show);
        route.get("/brand/{*file}", assets::show);
        for file in at_the_root(web) {
            route.get(&format!("/{file}"), assets::show);
        }

        // Cloudflare keeps an archive for everybody unless it is told not to.
        let for_one_person = CacheHeaders::new().private().no_cache();
        route
            .middleware((signed_in(Who::Anybody), for_one_person))
            .group(|route| {
                for screen in SCREENS {
                    route.get(screen, async || page("index.html").await);
                }
                route.get("/dev", async || page("dev.html").await);
                route.get("/dev/keys", async || page("dev-keys.html").await);
                route.get("/dev/openapi.json", openapi::show);
                route.get("/dev/postman/{file}", postman::show);
                route.get("/dev/proto/abeds-protos.zip", protos::index);
                route.get("/dev/proto/{file}", protos::show);
                route.get("/dev/sdk/dotnet.zip", sdk::show);
            });
        route
            .get("/admin/organizations", async || page("index.html").await)
            .middleware(signed_in(Who::PlatformOwner));
    });
    route
        .get("/dev/api/keys", keys::index)
        .middleware(signed_in(Who::Anybody));
    // Nobody signs in for these: the address of the caller decides.
    route.get("/cdn/v1/images/{signature}/{name}", photos::show);
}
