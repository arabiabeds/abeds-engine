//! How large the session log is, and whether it keeps up.

use laravel::prelude::*;

use super::store;
use crate::http::answers::ok;
use crate::services::session_log::SessionLog;

pub async fn show(log: Inject<SessionLog>) -> laravel::Result<Response> {
    ok(&store(&log)?.stats().await?)
}
