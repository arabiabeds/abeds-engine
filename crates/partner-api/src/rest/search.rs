//! The search endpoints: by location and by property, both also as an event stream, and the older
//! `/api/v1/search`.
//!
//! A stream answers with its first event. Until then nothing has been sent, so a search that fails
//! early gets the same plain answer as an ordinary one. After that a failure is the last event.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::{Module, Principal};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json;
use abeds_search::request::Draft;
use abeds_search::{Answer, Audience, Kept, Request, Revision, SentPage};
use abeds_sessionlog::step::{Answered, client_gone};
use abeds_sessionlog::{Kind, Meta};
use axum::body::Body;
use axum::extract::{Request as HttpRequest, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Router};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::json as value;
use serde_json::value::RawValue;
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;
use tokio_stream::wrappers::ReceiverStream;

use super::guard::{Caller, Guard};
use super::input::{Query, read_body};
use super::output::{Failure, answer};
use super::session::{EndsLater, Session, Sessions, recorded};
use crate::agencies::Told;
use crate::search::{Ended, Places, Revisions, Searches, Sending, Stopped, event, summary, took_too_long};
use crate::v1;
use crate::v1::search::error_frame;

/// Names the kept search from which a portal session wants its answer.
const RUN: HeaderName = HeaderName::from_static("x-abeds-search-run");
/// Names the client or agency as which an operator searches.
const ACT_AS: HeaderName = HeaderName::from_static("x-abeds-act-as");

const EVENTS: HeaderValue = HeaderValue::from_static("text/event-stream");
const NO_CACHE: HeaderValue = HeaderValue::from_static("no-cache");
/// Tells a proxy in front to pass every event on at once.
const UNBUFFERED: HeaderName = HeaderName::from_static("x-accel-buffering");

type Engine = State<Arc<Searches>>;

pub fn routes(searches: Arc<Searches>, guard: &Arc<Guard>, sessions: &Sessions) -> Router {
    let open = |route| guard.protect(Some(Module::Search), recorded(sessions, Kind::Shopping, route));
    let mut router = Router::new();
    for (path, places) in [
        ("/client/v1/search/by-location", Places::Location),
        ("/client/v1/search/by-property", Places::Properties),
    ] {
        let plain =
            post(move |engine: Engine, caller: Caller, request: HttpRequest| by_place(places, engine, caller, request));
        let events =
            post(move |engine: Engine, caller: Caller, request: HttpRequest| events(places, engine, caller, request));
        router = router
            .route(path, open(plain))
            .route(&format!("{path}/stream"), open(events));
    }
    for path in ["/api/v1/search", "/api/v1/expedia/search"] {
        router = router.route(path, open(get(legacy).post(legacy)));
    }
    router.with_state(searches)
}

async fn by_place(
    places: Places,
    State(searches): Engine,
    Caller { 0: caller, .. }: Caller,
    request: HttpRequest,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let now = (searches.clock)();
    let request = for_places(places, &session, request, now).await?;
    let search = searches
        .service
        .search(searches.seeker(&caller, session.0), request, now);
    let outcome = in_time(search, searches.ceiling).await?;
    Ok(answer(
        StatusCode::OK,
        &v1::search::Search::from(&outcome.answer().await),
    ))
}

/// The search of the older API, which the portal uses too. A portal session can have its search
/// kept and ask it again, sorted or filtered in another way.
///
/// An operator can search as somebody else. The search is then that of the client or agency, and the answer says what
/// they would see. Without a retail site nobody can tell that, and what the operator pays must not pass for it. Whoever
/// else sends that header gets the answer they would get without it.
async fn legacy(
    State(searches): Engine,
    Caller { 0: caller, .. }: Caller,
    agencies: Told,
    request: HttpRequest,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let named = request
        .headers()
        .get(ACT_AS)
        .map(|named| named.to_str().unwrap_or("?").trim().to_owned());
    let acting = match (&caller, named) {
        (Principal::Portal(operator), Some(named)) if !named.is_empty() => {
            let Some(Extension(agencies)) = agencies else {
                let message = "searching as a client or agency is not available on this server";
                return Err(Failure::unavailable(ApiError::new(Code::Internal, message)));
            };
            let subject = agencies.subject(operator, &named).await?;
            Some((operator, agencies, subject))
        }
        _ => None,
    };
    let run = named_run(request.method(), request.headers());
    let now = (searches.clock)();
    let draft = if request.method() == Method::POST {
        Draft::from_json(&read_body(request.into_body()).await?)?
    } else {
        let query = Query::parse(request.uri().query());
        Draft::from_query(|name| query.get(name))?
    };
    let mut request = checked(draft, now)?;

    let mut seeker = searches.seeker(&caller, session.0.clone());
    if matches!(caller, Principal::Portal(_)) {
        seeker.audience = Audience::of_portal_user(seeker.sees_suppliers, &request);
        seeker.kept = Some(Kept {
            owner: seeker.tenant.clone(),
            reuse: run,
        });
    }
    if let Some((_, _, subject)) = &acting {
        subject.take_over(&mut seeker, &mut request);
    }
    session.summarize(summary(&request)).await;
    let Some((operator, agencies, subject)) = acting else {
        let outcome = in_time(searches.service.search(seeker, request, now), searches.ceiling).await?;
        return Ok(answer(StatusCode::OK, &outcome.answer().await));
    };
    session.summarize(subject.summary(&operator.username)).await;
    let search = async {
        let found = Arc::new(Revision::only(searches.service.search(seeker, request, now).await?));
        let seen = found.outcome.answer().await;
        let act_as = agencies.seen_by(operator, &subject, &found, &seen).await?;
        Ok(answer(StatusCode::OK, &SearchedAs { answer: &seen, act_as }))
    };
    in_time(search, searches.ceiling).await
}

/// The operator's own answer, and what the one they searched as would see.
#[derive(Serialize)]
struct SearchedAs<'a> {
    #[serde(flatten)]
    answer: &'a Answer<'a>,
    act_as: Box<RawValue>,
}

async fn events(
    places: Places,
    State(searches): Engine,
    Caller { 0: caller, .. }: Caller,
    request: HttpRequest,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let now = (searches.clock)();
    let request = for_places(places, &session, request, now).await?;
    let mut revisions = Revisions::start(&searches, searches.seeker(&caller, session.0), request, now);
    let first = match revisions.next().await {
        Ok(first) => first,
        Err(Ended::TooLate) => return Err(Failure::unavailable(took_too_long())),
        Err(Ended::Failed(error)) => return Err(error.into()),
    };

    let (frames, body) = mpsc::channel(1);
    let (end, ends_later) = watch::channel(None);
    tokio::spawn(async move {
        let mut sending = Sending::new(frames);
        let frame = |revision: &Revision, answer: &Answer, page: &mut SentPage| {
            let frame = event(revision, answer, page).to_frame().map_err(unwritable)?;
            Ok(Ok::<_, Infallible>(frame))
        };
        let log = |answer: &Answer| json::to_vec(&v1::search::Search::from(answer)).unwrap_or_default();
        let sent = sending.send_all(first, revisions, frame, log).await;
        end.send_replace(Some(ended(&sending, sent).await));
    });

    let mut response = Response::new(Body::from_stream(ReceiverStream::new(body)));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, EVENTS);
    headers.insert(CACHE_CONTROL, NO_CACHE);
    headers.insert(UNBUFFERED, HeaderValue::from_static("no"));
    response.extensions_mut().insert(EndsLater(ends_later));
    Ok(response)
}

/// How a stream ended, for the log. A failure becomes its last event.
async fn ended(sending: &Sending<Result<Vec<u8>, Infallible>>, sent: Result<Vec<u8>, Stopped>) -> Answered {
    let mut meta = Meta::from_iter([
        ("stream".to_owned(), value!(true)),
        ("events_sent".to_owned(), value!(sending.sent)),
    ]);
    let body = match sent {
        Err(Stopped::ClientLeft) => {
            meta.extend(client_gone());
            return Answered {
                meta,
                ..Default::default()
            };
        }
        Ok(answer) => answer,
        Err(Stopped::Failed(error)) => {
            meta.insert("error_code".to_owned(), value!(error.code));
            if let Ok(frame) = error_frame(&error) {
                sending.fail(Ok(frame)).await;
            }
            error.to_body()
        }
    };
    meta.insert("first_event_ms".to_owned(), value!(sending.first_after_ms));
    Answered {
        content_type: "application/json".to_owned(),
        body,
        meta,
        ..Default::default()
    }
}

fn unwritable(error: serde_json::Error) -> ApiError {
    tracing::error!(%error, "an event could not be written as JSON");
    ApiError::new(Code::Internal, "the search answer could not be encoded")
}

/// The request of one of the two partner searches, which show the best rates only.
async fn for_places(
    places: Places,
    session: &Session,
    request: HttpRequest,
    now: Timestamp,
) -> Result<Request, ApiError> {
    let draft = Draft::from_json(&read_body(request.into_body()).await?)?;
    let mut request = checked(draft, now)?;
    session.summarize(summary(&request)).await;
    places.check(&request)?;
    request.best_rate_only = true;
    Ok(request)
}

fn checked(draft: Draft, now: Timestamp) -> Result<Request, ApiError> {
    draft.check(now.to_zoned_datetime(TimeZone::UTC).date())
}

/// Only a `POST` can name one: a link must not show a page that is about to disappear.
fn named_run(method: &Method, headers: &HeaderMap) -> String {
    let run = headers.get(RUN).filter(|_| method == Method::POST);
    let run = run.and_then(|run| run.to_str().ok());
    run.unwrap_or_default().trim().to_owned()
}

async fn in_time<T>(search: impl Future<Output = Result<T, ApiError>>, ceiling: Duration) -> Result<T, Failure> {
    match timeout(ceiling, search).await {
        Ok(found) => Ok(found?),
        Err(_) => Err(Failure::unavailable(took_too_long())),
    }
}
