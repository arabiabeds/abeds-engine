//! A session as one plain text, for reading it outside the portal.
//!
//! ```text
//! head     who, when, which suppliers and bookings, the summary
//! entry    #7  step 2  <moment>  SUPPLIER REQUEST  <name>  [<supplier>]  HTTP 200  310 ms
//!          the request line, the headers, whatever else was noted, the body
//! ```

use std::collections::BTreeSet;
use std::io::Write as _;

use abeds_foundation::json::rfc3339;
use laravel::Result;
use serde_json::Value;

use super::Store;
use super::read::{Link, LoggedEntry, LoggedSession};
use crate::{Meta, SessionId};

const RULE: &str = "================================================================================";
const THIN_RULE: &str = "--------------------------------------------------------------------------------";

/// What stands in the request line and in the blocks of headers, and is not repeated below them.
const SHOWN: [&str; 8] = [
    "method",
    "url",
    "path",
    "query",
    "host",
    "error",
    "request_headers",
    "response_headers",
];

impl Store {
    /// Writes the entries with these numbers, or all of them when `only` is empty. A body that cannot be read is named as
    /// such, because the rest of the session is worth reading without it.
    pub async fn transcript(&self, session: &LoggedSession, only: &BTreeSet<i64>) -> Result<Vec<u8>> {
        let links = self.links(&SessionId(session.id.clone())).await?;
        let mut text = Vec::new();
        write_head(&mut text, session, &links)?;
        for entry in self.entries(session).await? {
            if !only.is_empty() && !only.contains(&entry.seq) {
                continue;
            }
            let body = match entry.size {
                0 => Vec::new(),
                _ => self.body(session, entry.seq).await.map_or_else(
                    |error| {
                        tracing::error!(%error, session = session.id, entry = entry.seq, "a body cannot be read");
                        b"<body unavailable: storage error>".to_vec()
                    },
                    Option::unwrap_or_default,
                ),
            };
            write_entry(&mut text, &entry, &body)?;
        }
        Ok(text)
    }
}

fn write_head(text: &mut Vec<u8>, session: &LoggedSession, links: &[Link]) -> Result<()> {
    let LoggedSession {
        id,
        kind,
        status,
        principal,
        client_id,
        itinerary_id,
        started_at,
        last_at,
        steps,
        ..
    } = session;
    writeln!(text, "ArabiaBeds session log\n{RULE}")?;
    writeln!(text, "Session:    {id}")?;
    writeln!(
        text,
        "Kind:       {kind}\nStatus:     {status}\nPrincipal:  {principal}"
    )?;
    if !client_id.is_empty() {
        writeln!(text, "Client id:  {client_id}")?;
    }
    writeln!(
        text,
        "Started:    {started_at}\nLast:       {last_at}\nSteps:      {steps}"
    )?;
    if !session.supplier_codes.is_empty() {
        writeln!(text, "Suppliers:  {}", session.supplier_codes.0.join(", "))?;
    }
    if !itinerary_id.is_empty() {
        writeln!(text, "Itinerary:  {itinerary_id}")?;
    }
    for link in links {
        writeln!(
            text,
            "Booking:    {} ({}, {})",
            link.itinerary_id,
            link.relation,
            rfc3339(link.at)
        )?;
    }
    write_fields(text, "Summary", session.summary.iter())?;
    writeln!(text)?;
    Ok(())
}

fn write_entry(text: &mut Vec<u8>, entry: &LoggedEntry, body: &[u8]) -> Result<()> {
    let kind = entry.kind.replace('_', " ").to_uppercase();
    write!(
        text,
        "{RULE}\n#{}  step {}  {}  {kind}  {}",
        entry.seq, entry.step, entry.at, entry.name
    )?;
    if !entry.supplier.is_empty() {
        write!(text, "  [{}]", entry.supplier)?;
    }
    if entry.status != 0 {
        write!(text, "  HTTP {}", entry.status)?;
    }
    if entry.duration_ms > 0 {
        write!(text, "  {} ms", entry.duration_ms)?;
    }
    writeln!(text)?;

    let meta = &entry.meta;
    if let Some(line) = request_line(meta) {
        writeln!(text, "{line}")?;
    }
    let error = noted(meta, "error");
    if !error.is_empty() {
        writeln!(text, "Error: {error}")?;
    }
    for (title, name) in [
        ("Request headers", "request_headers"),
        ("Response headers", "response_headers"),
    ] {
        if let Some(headers) = meta.get(name).and_then(Value::as_object) {
            write_fields(text, title, headers.iter())?;
        }
    }
    let others = meta.iter().filter(|(name, _)| !SHOWN.contains(&name.as_str()));
    write_fields(text, "Meta", others)?;

    if !body.is_empty() || entry.size > 0 {
        let content_type = match entry.content_type.trim() {
            "" => "unknown content type",
            _ => &entry.content_type,
        };
        let cut = if entry.is_truncated {
            ", truncated at the storage limit"
        } else {
            ""
        };
        writeln!(text, "{THIN_RULE}\nBody ({content_type}, {} B{cut}):", entry.size)?;
        text.extend_from_slice(body);
        if body.last().is_some_and(|last| *last != b'\n') {
            writeln!(text)?;
        }
    }
    writeln!(text)?;
    Ok(())
}

/// A call to a supplier has the whole address, and a request to us has its parts.
fn request_line(meta: &Meta) -> Option<String> {
    let method = noted(meta, "method");
    if method.is_empty() {
        return None;
    }
    if let Some(url) = meta.get("url") {
        return Some(format!("{method} {}", plain(url)));
    }
    let path = plain(meta.get("path")?);
    let host = match noted(meta, "host") {
        "" => String::new(),
        host => format!("https://{host}"),
    };
    let query = match noted(meta, "query") {
        "" => String::new(),
        query => format!("?{query}"),
    };
    Some(format!("{method} {host}{path}{query}"))
}

/// A block of names and values in the order of their names, or nothing when there are none.
fn write_fields<'a>(
    text: &mut Vec<u8>,
    title: &str,
    fields: impl Iterator<Item = (&'a String, &'a Value)>,
) -> Result<()> {
    let mut fields: Vec<(&String, &Value)> = fields.collect();
    if fields.is_empty() {
        return Ok(());
    }
    fields.sort_unstable_by_key(|(name, _)| *name);
    writeln!(text, "{title}:")?;
    for (name, value) in fields {
        writeln!(text, "  {name}: {}", plain(value))?;
    }
    Ok(())
}

fn noted<'a>(meta: &'a Meta, name: &str) -> &'a str {
    meta.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// A text without its quotes, and everything else as JSON.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}
