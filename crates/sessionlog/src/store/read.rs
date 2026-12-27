//! Reading the log: for the recorder that continues a session, and for whoever looks one up.
//!
//! Everything starts at the catalog. A session's row can outlive its entries, so a missing file is
//! an answer (no entries, no body) and not an error.
//!
//! Times are compared as text. All of them are in UTC, so the order is right to the second. Inside
//! one second it need not be, because the text leaves trailing zeros out.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::sync::atomic::Ordering;

use flate2::read::GzDecoder;
use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, Decode, Row, col};
use serde::Serialize;

use super::files::{ARCHIVE, DAYS};
use super::{ENCODING, Store, time_text};
use crate::{Kind, Meta, SessionId};

/// A session as it is stored. Kind and status are text, because the other service may write values
/// this one does not know.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct LoggedSession {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub principal: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    pub organization_id: i64,
    /// The first booking tied to the session.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub itinerary_id: String,
    #[serde(skip_serializing_if = "Codes::is_empty")]
    pub supplier_codes: Codes,
    #[db(json)]
    #[serde(skip_serializing_if = "Meta::is_empty")]
    pub summary: Meta,
    pub started_at: Timestamp,
    pub last_at: Timestamp,
    pub steps: i64,
    pub bytes: i64,
    /// Where its entries are, relative to the log's directory.
    pub file: String,
}

/// Supplier codes, stored with commas between them.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct Codes(pub Vec<String>);

impl Codes {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Decode for Codes {
    fn decode(row: &Row, index: usize) -> Result<Self> {
        let codes: String = row.try_get(index)?;
        let codes = codes.split(',').filter(|code| !code.is_empty());
        Ok(Self(codes.map(str::to_owned).collect()))
    }
}

/// An entry without its body, which [`Store::body`] reads one at a time.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct LoggedEntry {
    pub session_id: String,
    pub seq: i64,
    pub step: i64,
    pub at: Timestamp,
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub supplier: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub status: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub duration_ms: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content_type: String,
    pub size: i64,
    #[serde(rename = "truncated", skip_serializing_if = "std::ops::Not::not")]
    #[db(rename = "truncated")]
    pub is_truncated: bool,
    #[db(json)]
    #[serde(skip_serializing_if = "Meta::is_empty")]
    pub meta: Meta,
}

/// A booking a session is tied to.
#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct Link {
    pub itinerary_id: String,
    pub session_id: String,
    pub relation: String,
    pub at: Timestamp,
}

/// Which sessions to list. An empty filter lists them all.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// Sessions that made or touched this booking.
    pub itinerary_id: Option<String>,
    pub kind: Option<Kind>,
    pub status: Option<String>,
    pub principal: Option<String>,
    pub client_id: Option<String>,
    pub started_from: Option<Timestamp>,
    pub started_before: Option<Timestamp>,
    /// Part of the id, the booking, the principal or the summary.
    pub text: Option<String>,
    /// 50 when missing, and 500 at most.
    pub limit: Option<u64>,
    pub offset: u64,
}

/// How large the log is, and whether it keeps up: `dropped` counts since this process started.
#[derive(Debug, Serialize)]
pub struct Stats {
    pub sessions: u64,
    /// Sessions that led to a booking.
    pub linked: u64,
    pub by_kind: BTreeMap<String, i64>,
    pub day_files: usize,
    pub archive_files: usize,
    pub bytes_on_disk: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oldest_day: Option<String>,
    pub retention_days: i64,
    #[serde(rename = "dropped_writes")]
    pub dropped: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileSize>,
}

#[derive(Debug, Serialize)]
pub struct FileSize {
    pub path: String,
    pub bytes: u64,
}

#[derive(db::FromRow)]
struct Body {
    encoding: String,
    body: Option<Vec<u8>>,
}

impl Store {
    pub async fn find(&self, id: &SessionId) -> Result<Option<LoggedSession>> {
        let sessions = self.0.catalog.table("sessions");
        sessions.filter(col("id").eq(id.as_str())).first().await
    }

    /// One page, the newest session first, and how many sessions match.
    pub async fn list(&self, filter: Filter) -> Result<(Vec<LoggedSession>, u64)> {
        let text = filter.text.as_deref().map(str::trim).filter(|text| !text.is_empty());
        let sessions = self
            .0
            .catalog
            .table("sessions")
            .when_some(filter.itinerary_id, |sessions, itinerary| {
                let linked = self.0.catalog.table("booking_links").select(["session_id"]);
                let linked = linked.filter(col("itinerary_id").eq(itinerary.clone()));
                sessions.filter(col("itinerary_id").eq(itinerary) | col("id").is_in(linked))
            })
            .filter(col("kind").eq_if_some(filter.kind.map(Kind::as_str)))
            .filter(col("status").eq_if_some(filter.status))
            .filter(col("principal").eq_if_some(filter.principal))
            .filter(col("client_id").eq_if_some(filter.client_id))
            .when_some(filter.started_from, |sessions, from| {
                sessions.filter(col("started_at").ge(time_text(from)))
            })
            .when_some(filter.started_before, |sessions, end| {
                sessions.filter(col("started_at").lt(time_text(end)))
            })
            .when_some(text, |sessions, text| {
                let columns = ["id", "itinerary_id", "principal", "summary"];
                sessions.filter(db::any(columns.map(|column| col(column).contains(text))))
            });

        let total = sessions.count().await?;
        let page = sessions
            .order_by(col("started_at").desc())
            .order_by(col("id").desc())
            .limit(filter.limit.unwrap_or(50).min(500))
            .offset(filter.offset)
            .get()
            .await?;
        Ok((page, total))
    }

    /// The session's entries in order, without their bodies. Empty when their day is deleted.
    pub async fn entries(&self, session: &LoggedSession) -> Result<Vec<LoggedEntry>> {
        let Some(file) = self.0.files.open_existing(&session.file).await? else {
            return Ok(Vec::new());
        };
        file.table("entries")
            .select([
                "session_id",
                "seq",
                "step",
                "at",
                "kind",
                "name",
                "supplier",
                "status",
                "duration_ms",
                "content_type",
                "size",
                "truncated",
                "meta",
            ])
            .filter(col("session_id").eq(session.id.as_str()))
            .order_by("seq")
            .get()
            .await
    }

    /// One entry's body as it was recorded. An entry without a body answers an empty one, `None` is
    /// no such entry. A body stored in a way this version does not know is an error, so that nobody
    /// takes encrypted bytes for the answer.
    pub async fn body(&self, session: &LoggedSession, seq: i64) -> Result<Option<Vec<u8>>> {
        let Some(file) = self.0.files.open_existing(&session.file).await? else {
            return Ok(None);
        };
        let stored: Option<Body> = file
            .table("entries")
            .filter(col("session_id").eq(session.id.as_str()))
            .filter(col("seq").eq(seq))
            .first()
            .await?;
        let Some(Body { encoding, body }) = stored else {
            return Ok(None);
        };
        let sealed = body.unwrap_or_default();
        if sealed.is_empty() {
            return Ok(Some(sealed));
        }
        if encoding != ENCODING {
            return Err(laravel::Error::msg(format!("a body is stored as {encoding:?}")));
        }

        let mut body = Vec::new();
        GzDecoder::new(self.0.sealer.open(&sealed)?.as_slice()).read_to_end(&mut body)?;
        Ok(Some(body))
    }

    /// The bookings a session is tied to, in the order they were tied. That is the order of the rows:
    /// the time's text cannot tell two links of one second apart.
    pub async fn links(&self, id: &SessionId) -> Result<Vec<Link>> {
        let links = self.0.catalog.table("booking_links");
        links
            .filter(col("session_id").eq(id.as_str()))
            .order_by("rowid")
            .get()
            .await
    }

    pub async fn stats(&self) -> Result<Stats> {
        let sessions = self.0.catalog.table("sessions");
        let by_kind: Vec<(String, i64)> =
            db::query!(self.0.catalog, "SELECT kind, count(*) FROM sessions GROUP BY kind")
                .select_as()
                .await?;

        let mut files = Vec::new();
        for path in self.0.files.list().await? {
            // Retention may delete a day while its size is read...
            if let Ok(file) = tokio::fs::metadata(self.0.files.path(&path)).await {
                files.push(FileSize {
                    path,
                    bytes: file.len(),
                });
            }
        }
        let in_directory = |directory: &'static str| {
            let paths = files.iter().map(|file| file.path.as_str());
            paths.filter_map(move |path| path.strip_prefix(directory)?.strip_prefix('/'))
        };

        Ok(Stats {
            sessions: sessions.count().await?,
            linked: sessions.filter(col("itinerary_id").ne("")).count().await?,
            by_kind: by_kind.into_iter().collect(),
            day_files: in_directory(DAYS).count(),
            archive_files: in_directory(ARCHIVE).count(),
            bytes_on_disk: files.iter().map(|file| file.bytes).sum(),
            oldest_day: in_directory(DAYS)
                .min()
                .map(|file| file.trim_end_matches(".sqlite").to_owned()),
            retention_days: self.0.settings.retention_days,
            dropped: self.0.dropped.load(Ordering::Relaxed),
            files,
        })
    }
}

fn is_zero(number: &i64) -> bool {
    *number == 0
}
