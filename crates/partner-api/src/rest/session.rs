//! The session log around an endpoint.
//!
//! ```text
//! guard -> record -> handler
//!            │ request, answer    │ Session: summary, supplier calls
//!            └────> one step of the session <┘
//! ```
//!
//! The headers in the log are those of the endpoint. What the gateway and the guard add to every
//! answer alike is not repeated there, unlike in the Go service's log.

use abeds_auth::Principal;
use abeds_sessionlog::step::{Answered, Step, Waiting, described, id_of};
use abeds_sessionlog::{HEADER, Kind, Meta, Recorder, Relation, SessionId, redact};
use axum::body::{Body, to_bytes};
use axum::extract::{RawPathParams, Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse as _, Response};
use axum::routing::MethodRouter;
use serde_json::json;
use tokio::sync::watch;

use super::gateway::ResolvedPath;
use super::input::read_body;
use super::output::Failure;
pub use crate::session::Sessions;

const NAMED: HeaderName = HeaderName::from_static(HEADER);

#[derive(Clone)]
struct Rule {
    sessions: Sessions,
    kind: Kind,
}

/// Records every request of `route`. `kind` is what a session is that such a request starts. It
/// belongs behind the guard, because the session needs an owner.
///
/// A session with an itinerary in its path is found by it later, whether or not it is the caller's.
pub fn recorded<S: Clone + Send + Sync + 'static>(
    sessions: &Sessions,
    kind: Kind,
    route: MethodRouter<S>,
) -> MethodRouter<S> {
    let sessions = sessions.clone();
    route.route_layer(from_fn_with_state(Rule { sessions, kind }, record))
}

/// The session of a request, for its handler. The recorder is `None` when nothing is logged.
#[derive(Clone)]
pub struct Session(pub Option<Recorder>);

impl Session {
    /// # Panics
    ///
    /// If the route is not [`recorded`].
    pub fn of(request: &Request) -> Self {
        let session = request.extensions().get::<Self>();
        session.expect("the session layer comes first").clone()
    }

    /// Adds to what the list of sessions shows.
    pub async fn summarize(&self, fields: Meta) {
        if let Some(recorder) = &self.0 {
            recorder.summarize(fields).await;
        }
    }
}

/// Put on the answer of a stream: it is recorded when the stream has ended, and what is recorded is
/// the final answer instead of the events. A sender that goes away without one stands for a crash.
#[derive(Clone)]
pub(super) struct EndsLater(pub watch::Receiver<Option<Answered>>);

async fn record(State(rule): State<Rule>, path: RawPathParams, mut request: Request, next: Next) -> Response {
    let itinerary_id = path.iter().find(|(name, _)| *name == "itinerary_id");
    let itinerary_id = itinerary_id.map(|(_, id)| id.trim()).filter(|id| !id.is_empty());
    let caller = request.extensions().get::<Principal>().expect("the guard comes first");
    let named = text(request.headers(), NAMED);
    let recorder = rule.sessions.begin(rule.kind, caller, named).await;
    request.extensions_mut().insert(Session(recorder.clone()));
    let Some(recorder) = recorder else {
        let mut response = next.run(request).await;
        name(response.headers_mut(), &id_of(None).await);
        return response;
    };

    // What is done with a booking is in the log before it begins, so that a crash shows.
    if rule.kind != Kind::Shopping {
        recorder.id().await;
    }

    let path = request.extensions().get::<ResolvedPath>();
    let path = path.map_or_else(|| request.uri().path().to_owned(), |path| path.0.clone());
    let method = request.method().as_str();
    let meta = Meta::from_iter([("method".to_owned(), json!(method)), ("path".to_owned(), json!(path))]);
    let step = Step::new(recorder.clone(), format!("{method} {path}"), meta);

    let waiting = Waiting::new(&step);
    let (head, body) = request.into_parts();
    let body = read_body(body).await;
    let sent = body.as_deref().unwrap_or_default();
    let content_type = text(&head.headers, CONTENT_TYPE);
    let mut about = described(&head.headers, &head.uri.to_string());
    if let Some(itinerary_id) = itinerary_id {
        recorder.link(itinerary_id, Relation::Touched).await;
        about.insert("itinerary_id".to_owned(), json!(itinerary_id));
    }
    step.asked(content_type, sent, about).await;
    let mut response = match body {
        Ok(body) => next.run(Request::from_parts(head, body.into())).await,
        Err(error) => Failure::from(error).into_response(),
    };
    waiting.end();
    // Only now: a quote goes on in the session of its search, which its handler finds.
    name(response.headers_mut(), &id_of(Some(&recorder)).await);

    let status = response.status().as_u16();
    let headers = ("response_headers".to_owned(), redact::headers(response.headers()));
    if let Some(EndsLater(mut end)) = response.extensions_mut().remove() {
        tokio::spawn(async move {
            let end = end.wait_for(Option::is_some).await.ok().and_then(|end| end.clone());
            if let Some(mut answered) = end {
                answered.status = status;
                answered.meta.extend([headers]);
                step.answered(answered).await;
            }
        });
        return response;
    }

    let (head, body) = response.into_parts();
    // An answer is made in memory, so reading it cannot fail.
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    let answered = Answered {
        status,
        content_type: text(&head.headers, CONTENT_TYPE).to_owned(),
        body: body.to_vec(),
        meta: Meta::from_iter([headers]),
    };
    step.answered(answered).await;
    Response::from_parts(head, Body::from(body))
}

fn name(headers: &mut HeaderMap, id: &SessionId) {
    let id = HeaderValue::from_str(id.as_str()).expect("an id is plain ASCII");
    headers.insert(NAMED, id);
}

fn text(headers: &HeaderMap, name: HeaderName) -> &str {
    let value = headers.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default()
}
