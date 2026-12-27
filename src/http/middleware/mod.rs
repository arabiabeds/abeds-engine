//! Middleware of our own.

mod handle_inertia_requests;
mod measurements;
mod one_host;
mod partner_api;
mod site_headers;
mod unread_bodies;

pub use handle_inertia_requests::HandleInertiaRequests;
pub use measurements::measured;
pub use one_host::check_host;
pub use partner_api::PartnerApi;
pub use site_headers::SiteHeaders;
pub use unread_bodies::read_to_the_end;
