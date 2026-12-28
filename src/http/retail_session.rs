//! The session log around the retail routes that reach a supplier.
//!
//! A search starts a session, and the quote and the booking of what it found go on in it. All of an agency share
//! theirs, as they share the offers.

use abeds_retail::session_summary;
use abeds_sessionlog::{Kind, NewSession};
use laravel::http::{Next, middleware};
use laravel::prelude::*;

use super::retail::Agent;
use super::sessions::{Opening, as_step};
use crate::services::session_log::SessionLog;

/// Records every request of a route. `kind` is what a session is that such a request starts.
#[middleware]
pub async fn recorded(
    log: Inject<SessionLog>,
    agent: Authenticated<Agent>,
    request: Request,
    next: Next,
    kind: Kind,
) -> laravel::Result<Response> {
    let owner = agent.commerce_tenant();
    let opening = Opening {
        session: NewSession {
            kind,
            principal: owner.clone(),
            client_id: owner,
            organization_id: agent.user.organization_id,
        },
        summary: session_summary(&agent),
        itinerary_id: None,
    };
    as_step(&log, opening, request, next).await
}
