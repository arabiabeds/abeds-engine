//! One request in the session log: which session it belongs to, what came in and what went out.
//!
//! A request can name an earlier session of the same caller and becomes its next step. Any other
//! name is no reason to refuse it: it gets a session of its own, and a note says why. Every answer
//! names the session it was recorded in.

use std::time::Instant;

use http::header::{HOST, USER_AGENT};
use http::{HeaderMap, HeaderName};
use jiff::Timestamp;
use serde_json::json;

use crate::{Entry, EntryKind, Meta, Recorder, SessionId, redact};

/// The id an answer names. Without a log it is a new one that leads nowhere, so that a client can
/// always send it back.
pub async fn id_of(recorder: Option<&Recorder>) -> SessionId {
    match recorder {
        Some(recorder) => recorder.id().await,
        None => SessionId::mint(Timestamp::now()),
    }
}

/// Makes the request the next step of the session it names, or notes why it cannot be.
pub async fn continue_named(recorder: &Recorder, named: &str) {
    if named.is_empty() {
        return;
    }
    let refused = |reason: &str, header: String| {
        Meta::from_iter([
            ("reason".to_owned(), json!(reason)),
            ("header".to_owned(), json!(header)),
        ])
    };
    let note = match SessionId::parse(named) {
        None => refused("malformed", shortened(named, 80)),
        Some(id) if recorder.resolve(&id).await => return,
        Some(id) => refused("unknown, expired or not this principal's", id.as_str().to_owned()),
    };
    recorder.note("session_header_refused", note).await;
}

#[must_use]
pub fn shortened(text: &str, length: usize) -> String {
    if text.len() <= length {
        return text.to_owned();
    }
    format!("{}…", &text[..text.floor_char_boundary(length)])
}

/// One request in the log: an entry for what was asked and one for what was answered.
#[derive(Clone)]
pub struct Step {
    recorder: Recorder,
    /// What was called.
    name: String,
    /// On both entries.
    meta: Meta,
    started: Instant,
}

/// What was answered, as the log keeps it.
#[derive(Clone, Debug, Default)]
pub struct Answered {
    /// In HTTP's numbers, also for gRPC. 0 when the client got none.
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub meta: Meta,
}

impl Step {
    pub fn new(recorder: Recorder, name: String, meta: Meta) -> Self {
        Self {
            recorder,
            name,
            meta,
            started: Instant::now(),
        }
    }

    pub async fn asked(&self, content_type: &str, body: &[u8], more: Meta) {
        let entry = self.entry(EntryKind::ClientRequest, content_type, body, more);
        self.recorder.record(entry).await;
    }

    /// Records the answer and ends the step.
    pub async fn answered(&self, answered: Answered) {
        let Answered {
            status,
            content_type,
            body,
            meta,
        } = answered;
        let mut entry = self.entry(EntryKind::ClientResponse, &content_type, &body, meta);
        entry.status = status;
        entry.duration_ms = self.started.elapsed().as_millis().try_into().unwrap_or(i64::MAX);
        self.recorder.record(entry).await;
        self.recorder.finish((1..400).contains(&status)).await;
    }

    fn entry(&self, kind: EntryKind, content_type: &str, body: &[u8], more: Meta) -> Entry {
        let mut meta = self.meta.clone();
        meta.extend(more);
        let kept = redact::body(body, content_type).into_owned();
        let mut entry = Entry::new(kind, &self.name, meta).with_body(kept, content_type);
        entry.size = body.len();
        entry
    }
}

/// What the log says when the client closed its connection before it had its answer.
pub fn client_gone() -> Meta {
    Meta::from_iter([("client_gone".to_owned(), json!(true))])
}

/// A step whose answer is still being made. The transport drops it when the client leaves, and only
/// then does the log hear of it. After a panic the session is written too, but it stays in progress,
/// which is how a crash shows.
pub struct Waiting(Option<Step>);

impl Waiting {
    pub fn new(step: &Step) -> Self {
        Self(Some(step.clone()))
    }

    pub fn end(mut self) {
        self.0 = None;
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(step) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            if std::thread::panicking() {
                runtime.spawn(async move { step.recorder.id().await });
                return;
            }
            let left = Answered {
                meta: client_gone(),
                ..Default::default()
            };
            runtime.spawn(async move { step.answered(left).await });
        }
    }
}

/// What the log keeps of a request besides its body.
pub fn described(headers: &HeaderMap, url: &str) -> Meta {
    let mut meta = Meta::new();
    let mut add = |name: &str, value| meta.insert(name.to_owned(), value);
    if let Some((_, query)) = redact::url(url).split_once('?')
        && !query.is_empty()
    {
        add("query", json!(query));
    }
    let agent = text(headers, USER_AGENT);
    if !agent.is_empty() {
        add("user_agent", json!(shortened(agent, 200)));
    }
    let host = text(headers, HOST);
    if !host.is_empty() {
        add("host", json!(host));
    }
    let mut others = headers.clone();
    others.remove(HOST);
    add("request_headers", redact::headers(&others));
    meta
}

fn text(headers: &HeaderMap, name: HeaderName) -> &str {
    let value = headers.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default()
}
