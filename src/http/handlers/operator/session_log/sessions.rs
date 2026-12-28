//! The sessions of the log, and everything one of them holds but the bodies.

use abeds_foundation::error::ApiError;
use abeds_foundation::json::parse_rfc3339;
use abeds_sessionlog::store::{Filter, Link, LoggedEntry, LoggedSession};
use abeds_sessionlog::{Kind, SessionId};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use laravel::prelude::*;
use serde::Serialize;

use super::{reach, store};
use crate::http::answers::{ok, refused};
use crate::services::session_log::SessionLog;

const USUAL: i64 = 50;
const MOST: i64 = 500;
/// A page further back takes longer than anybody waits: a filter finds the session sooner.
const LAST_OFFSET: i64 = 10_000;

#[laravel::query]
pub struct Wanted {
    #[default]
    itinerary_id: String,
    #[default]
    kind: String,
    #[default]
    status: String,
    #[default]
    principal: String,
    #[default]
    client_id: String,
    #[default]
    q: String,
    /// A day or a moment. The day of `to` belongs to the period.
    #[default]
    from: String,
    #[default]
    to: String,
    #[default]
    limit: i64,
    #[default]
    offset: i64,
}

#[derive(Serialize)]
struct Sessions {
    sessions: Vec<LoggedSession>,
    total: u64,
    returned: usize,
    limit: i64,
    offset: i64,
}

#[derive(Serialize)]
struct Shown {
    session: LoggedSession,
    entries: Vec<LoggedEntry>,
    links: Vec<Link>,
}

pub async fn index(log: Inject<SessionLog>, Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let store = store(&log)?;
    let kind = match wanted.kind.trim() {
        "" => None,
        name => Some(Kind::parse(name).ok_or_else(|| invalid("kind", "unknown session kind"))?),
    };
    let offset = wanted.offset.max(0);
    if offset > LAST_OFFSET {
        return Err(invalid("offset", "offset must not exceed 10000"));
    }
    let limit = if wanted.limit <= 0 {
        USUAL
    } else {
        wanted.limit.min(MOST)
    };
    let filter = Filter {
        itinerary_id: given(&wanted.itinerary_id),
        kind,
        status: given(&wanted.status),
        principal: given(&wanted.principal),
        client_id: given(&wanted.client_id),
        started_from: moment("from", &wanted.from, 0)?,
        started_before: moment("to", &wanted.to, 1)?,
        text: given(&wanted.q),
        limit: Some(limit.unsigned_abs()),
        offset: offset.unsigned_abs(),
    };
    let (sessions, total) = store.list(filter).await?;
    ok(&Sessions {
        returned: sessions.len(),
        sessions,
        total,
        limit,
        offset,
    })
}

pub async fn show(log: Inject<SessionLog>, Params(session): Params<String>) -> laravel::Result<Response> {
    let store = store(&log)?;
    let session = reach(store, &session).await?;
    let links = match SessionId::parse(&session.id) {
        Some(id) => store.links(&id).await?,
        None => Vec::new(),
    };
    ok(&Shown {
        entries: store.entries(&session).await?,
        session,
        links,
    })
}

fn given(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The moment itself, or the start of a day that is `later` days after the one that is written.
fn moment(field: &str, text: &str, later: i64) -> laravel::Result<Option<Timestamp>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let day = || {
        let day = Date::strptime("%Y-%m-%d", text).ok().filter(|_| text.len() == 10)?;
        let start = day.checked_add(later.days()).ok()?.at(0, 0, 0, 0);
        TimeZone::UTC.to_timestamp(start).ok()
    };
    let at = parse_rfc3339(text).or_else(day);
    at.map(Some)
        .ok_or_else(|| invalid(field, "must be YYYY-MM-DD or RFC3339"))
}

fn invalid(field: &str, message: &str) -> laravel::Error {
    refused(ApiError::invalid(message).with_field(field))
}
