//! The session log, for the operator who wants to know what happened: what a client asked, what the suppliers were asked
//! for it, and what everybody answered.
//!
//! The sessions are not limited to the organization of the operator, as in the Go service.

pub mod entries;
pub mod sessions;
pub mod stats;
pub mod transcript;

use abeds_foundation::error::{ApiError, Code};
use abeds_sessionlog::SessionId;
use abeds_sessionlog::store::{LoggedSession, Store};

use crate::http::answers::refused;
use crate::services::session_log::SessionLog;

/// The log, or the reason why there is none.
fn store(log: &SessionLog) -> laravel::Result<&Store> {
    log.0.as_ref().ok_or_else(|| {
        let message = "the session log is not configured on this deployment (SESSION_LOG_DIR)";
        refused(ApiError::new(Code::Internal, message))
    })
}

async fn reach(store: &Store, id: &str) -> laravel::Result<LoggedSession> {
    let session = match SessionId::parse(id.trim()) {
        Some(id) => store.find(&id).await?,
        None => None,
    };
    session.ok_or_else(|| refused(ApiError::not_found("no such session")))
}
