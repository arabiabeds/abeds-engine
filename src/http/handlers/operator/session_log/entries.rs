//! One entry of a session with its body, as it was sent or received.

use abeds_foundation::error::ApiError;
use abeds_sessionlog::store::LoggedEntry;
use laravel::prelude::*;
use serde::Serialize;

use super::{reach, store};
use crate::http::answers::{ok, refused};
use crate::services::session_log::SessionLog;

#[derive(Serialize)]
struct Shown {
    entry: LoggedEntry,
    body: String,
}

pub async fn show(
    log: Inject<SessionLog>,
    Params((session, number)): Params<(String, String)>,
) -> laravel::Result<Response> {
    let store = store(&log)?;
    let no_such_entry = || refused(ApiError::not_found("no such session entry"));
    let number: i64 = number.trim().parse().map_err(|_| no_such_entry())?;
    let session = reach(store, &session).await.map_err(|_| no_such_entry())?;
    let mut entries = store.entries(&session).await?.into_iter();
    let entry = entries.find(|entry| entry.seq == number).ok_or_else(no_such_entry)?;
    let body = store.body(&session, number).await?.unwrap_or_default();
    ok(&Shown {
        entry,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}
