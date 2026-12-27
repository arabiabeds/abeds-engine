//! What every Inertia page gets, whichever handler answers.

use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    /// `status` is the message a handler left in the session for the next page. A request without a
    /// session has none.
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        Ok(props! {
            name => laravel::config().app.name.clone(),
            status => request.session().ok().and_then(|session| session.get::<String>("status")),
        })
    }

    /// The page component that shows an error, in place of the framework's own.
    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
