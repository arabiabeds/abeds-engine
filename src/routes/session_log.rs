//! The host where our staff finds the session log. It has nothing else of the portal, so whoever looks after the log does
//! not have to open the portal to the same people.

use laravel::prelude::*;

use super::{nothing_else, operator};
use crate::http::handlers::operator::sign_in_page;
use crate::http::handlers::{assets, health};
use crate::http::operator::{Who, see_other, signed_in};
use crate::http::web_files::{page, served};

const LIST: &str = "/admin/sessions";

/// Where the sign-in sends people in the portal, whose script this host shares.
const ELSEWHERE: [&str; 3] = ["/", "/admin", "/admin/organizations"];

/// What the page loads: the screen of the portal and what that screen needs, below `resources/web`.
const FILES: [&str; 10] = [
    "/brand/{*file}",
    "/app.css",
    "/icons.svg",
    "/core.js",
    "/format.js",
    "/ui-overlay.js",
    "/router.js",
    "/pages-sessions.js",
    "/login.js",
    "/log/app.js",
];

pub fn routes(route: &mut Router, host: &str) {
    route.domain(host).group(|route| {
        operator::sessions(route);
        operator::logged_sessions(route);

        route.middleware(served()).group(|route| {
            route.get("/login", sign_in_page::show);
            for file in FILES {
                route.get(file, assets::show);
            }
            route.middleware(signed_in(Who::Operator)).group(|route| {
                route.get(LIST, async || page("log/index.html").await);
                route.get("/admin/sessions/{session_id}", async || page("log/index.html").await);
            });
        });
        for address in ELSEWHERE {
            route.get(address, async || see_other(LIST));
        }
        route.get("/health", health::show);
        route.any("/{*path}", nothing_else);
    });
}
