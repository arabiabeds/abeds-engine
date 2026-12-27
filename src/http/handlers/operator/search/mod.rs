//! The search of the Internal Control API: like a partner's, and with everything a member of our staff may know.
//!
//! It is the caller's own search. Searching as somebody else is for the portal alone, on an address of its own (see
//! `abeds_partner_api::rest::search`). An answer names the suppliers for an operator who asks for every rate, and for
//! nobody else.

pub mod by_location;
pub mod by_property;

use abeds_auth::Principal;
use abeds_partner_api::search::{Places, Searches, summary, took_too_long};
use abeds_search::Audience;
use abeds_search::request::Draft;
use jiff::tz::TimeZone;
use laravel::prelude::*;
use tokio::time::timeout;

use crate::http::answers::{ok, refused};
use crate::http::sessions::Session;

async fn answer(
    searches: &Searches,
    places: Places,
    caller: &Principal,
    request: &Request,
) -> laravel::Result<Response> {
    let session = Session::of(request);
    let body = request.content().map(|body| &**body).unwrap_or_default();
    let now = (searches.clock)();
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    let search = Draft::from_json(body).and_then(|draft| draft.check(today));
    let search = search.map_err(refused)?;
    session.add(summary(&search)).await;
    places.check(&search).map_err(refused)?;

    let mut seeker = searches.seeker(caller, session.0);
    seeker.audience = Audience::of_portal_user(seeker.sees_suppliers, &search);
    let found = timeout(searches.ceiling, searches.service.search(seeker, search, now)).await;
    let Ok(found) = found else {
        return Err(laravel::Error::new(StatusCode::SERVICE_UNAVAILABLE, took_too_long()));
    };
    ok(&found.map_err(refused)?.answer().await)
}
