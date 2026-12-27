//! The endpoints that change a booking: the stay itself under `/changes`, small wishes for it under
//! `/change-requests`. They exist under `/client/v1` only.
//!
//! What changes something, or asks what it would cost, has a session that is found by the itinerary.
//! Reading leaves none.

use std::sync::Arc;

use abeds_auth::Module;
use abeds_booking::{NewChangeRequest, PreviewRequest, StayChange};
use abeds_sessionlog::Kind;
use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{MethodRouter, get, post};

use super::guard::{Caller, Guard};
use super::input::{read_body, read_json};
use super::output::{Failure, answer};
use super::session::{Session, Sessions, recorded};
use crate::booking::{Bookings, buyer};
use crate::change::{change_requests, changed, changes};
use crate::v1::change::{ChangePreview, ChangeRequest, ChangeRequested};

pub fn routes(bookings: Bookings, guard: &Arc<Guard>, sessions: &Sessions) -> Router {
    let open = |route: MethodRouter<Bookings>| guard.protect(Some(Module::Booking), route);
    let logged = |kind, route| recorded(sessions, kind, route);
    let of_booking = |path: &str| format!("/client/v1/bookings/{{itinerary_id}}/{path}");
    Router::new()
        .route(
            &of_booking("changes/preview"),
            open(logged(Kind::Change, post(preview))),
        )
        .route(&of_booking("changes"), open(logged(Kind::Change, post(change))))
        .route(&of_booking("changes"), open(get(index)))
        .route(
            &of_booking("change-requests"),
            open(logged(Kind::Update, post(request_change))),
        )
        .route(&of_booking("change-requests"), open(get(index_requests)))
        .route(
            &of_booking("change-requests/{change_request_id}"),
            open(get(show_request)),
        )
        .with_state(bookings)
}

async fn preview(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let request: PreviewRequest = read_json(&read_body(request.into_body()).await?)?;
    let buyer = buyer(&caller, session.0);
    let preview = bookings.preview_change(&buyer, &itinerary_id, &request).await?;
    Ok(answer(StatusCode::OK, &ChangePreview::from(preview)))
}

async fn change(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let request: StayChange = read_json(&read_body(request.into_body()).await?)?;
    let buyer = buyer(&caller, session.0);
    let answered = bookings.change(&buyer, &itinerary_id, request).await?;
    Ok(answer(StatusCode::OK, &changed(answered, &caller)))
}

async fn index(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
) -> Result<Response, Failure> {
    let answered = bookings.changes(&buyer(&caller, None), &itinerary_id).await?;
    Ok(answer(StatusCode::OK, &changes(answered, &itinerary_id)))
}

/// Accepted, whatever came of it: the answer says whether the supplier has done it or still has to.
async fn request_change(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let request: NewChangeRequest = read_json(&read_body(request.into_body()).await?)?;
    let buyer = buyer(&caller, session.0);
    let requested = bookings.request_change(&buyer, &itinerary_id, &request).await?;
    Ok(answer(StatusCode::ACCEPTED, &ChangeRequested::from(requested)))
}

async fn index_requests(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
) -> Result<Response, Failure> {
    let requests = bookings.change_requests(&buyer(&caller, None), &itinerary_id).await?;
    Ok(answer(StatusCode::OK, &change_requests(requests, &itinerary_id)))
}

async fn show_request(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path((itinerary_id, change_request_id)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let buyer = buyer(&caller, None);
    let request = bookings
        .change_request(&buyer, &itinerary_id, &change_request_id)
        .await?;
    Ok(answer(StatusCode::OK, &ChangeRequest::from(request)))
}
