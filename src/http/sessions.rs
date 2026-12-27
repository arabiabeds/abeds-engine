//! A request of our own pages as one step of a session in the log.
//!
//! ```text
//! signed in -> recorded(kind) -> handler
//!              │ request, answer   │ Session: summary, supplier calls
//!              └───> one step of the session <┘
//! ```
//!
//! The retail site and the portal have a middleware of their own, which says whose session it is.

use abeds_sessionlog::step::{Answered, Step, Waiting, continue_named, described, id_of};
use abeds_sessionlog::{HEADER, Kind, Meta, NewSession, Recorder, Relation, redact};
use axum::body::{Body, to_bytes};
use laravel::http::Next;
use laravel::http::header::CONTENT_TYPE;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::services::session_log::SessionLog;

/// The session of a request, for its handler. `None` when nothing is logged.
#[derive(Clone)]
pub struct Session(pub Option<Recorder>);

impl Session {
    /// # Panics
    ///
    /// If the route is not recorded.
    pub fn of(request: &Request) -> Self {
        let session = request.extension::<Self>();
        session.expect("the session layer comes first").clone()
    }

    /// Adds to what the list of sessions shows.
    pub async fn summarize<const N: usize>(&self, fields: [(&str, Value); N]) {
        self.add(Meta::from_iter(fields.map(|(name, value)| (name.to_owned(), value))))
            .await;
    }

    pub async fn add(&self, fields: Meta) {
        if let Some(recorder) = &self.0 {
            recorder.summarize(fields).await;
        }
    }
}

/// What is known about a request before its handler runs.
pub struct Opening {
    pub session: NewSession,
    pub summary: Meta,
    /// The booking that the address names, when the handler does not tie the session to one.
    pub itinerary_id: Option<String>,
}

/// Lets the handler answer, and writes down what it was asked and what it said.
pub async fn as_step(
    log: &SessionLog,
    opening: Opening,
    mut request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let Some(store) = log.0.clone() else {
        request.extensions_mut().insert(Session(None));
        let response = next.run(request).await;
        return Ok(response.with_header(HEADER, id_of(None).await.as_str()));
    };
    let Opening {
        session,
        summary,
        itinerary_id,
    } = opening;
    let kind = session.kind;
    let recorder = Recorder::new(store, session);
    continue_named(&recorder, request.header(HEADER).unwrap_or_default().trim()).await;
    recorder.summarize(summary).await;
    request.extensions_mut().insert(Session(Some(recorder.clone())));
    // What is done with a booking has a session of its own, even when it goes on from a quote.
    if kind != Kind::Shopping {
        recorder.id().await;
    }

    request.load_input().await?;
    let (method, path) = (request.method().to_string(), request.path().to_owned());
    let meta = Meta::from_iter([("method".to_owned(), json!(method)), ("path".to_owned(), json!(path))]);
    let step = Step::new(recorder.clone(), format!("{method} {path}"), meta);
    let waiting = Waiting::new(&step);
    let content_type = request.header(CONTENT_TYPE).unwrap_or_default();
    let sent = request.content().map(|body| &**body).unwrap_or_default();
    let mut about = described(request.headers(), &request.uri().to_string());
    if let Some(itinerary_id) = itinerary_id {
        recorder.link(&itinerary_id, Relation::Touched).await;
        about.insert("itinerary_id".to_owned(), json!(itinerary_id));
    }
    step.asked(content_type, sent, about).await;

    let response = next.run(request).await;
    waiting.end();
    // Only now: a quote goes on in the session of its search, which its handler finds.
    let response = response.with_header(HEADER, id_of(Some(&recorder)).await.as_str());
    let content_type = response.headers().get(CONTENT_TYPE);
    let content_type = content_type.and_then(|value| value.to_str().ok()).unwrap_or_default();
    let mut answered = Answered {
        status: response.status().as_u16(),
        content_type: content_type.to_owned(),
        body: Vec::new(),
        meta: Meta::from_iter([("response_headers".to_owned(), redact::headers(response.headers()))]),
    };
    let (head, body) = response.into_http().into_parts();
    // An answer is made in memory, so reading it cannot fail.
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    answered.body = body.to_vec();
    step.answered(answered).await;
    let response = axum::response::Response::from_parts(head, Body::from(body));
    Ok(laravel::http::Response::new(response))
}
