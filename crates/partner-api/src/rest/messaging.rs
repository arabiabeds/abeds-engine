//! The endpoints of the conversation about a booking. A message that is sent has a session that is found by
//! the itinerary. Reading leaves none.

use std::sync::Arc;

use abeds_auth::Module;
use abeds_booking::NewMessage;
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
use crate::messaging::conversation;
use crate::v1::messaging::MessageSent;

pub fn routes(bookings: Bookings, guard: &Arc<Guard>, sessions: &Sessions) -> Router {
    let open = |route: MethodRouter<Bookings>| guard.protect(Some(Module::Messaging), route);
    let mut router = Router::new();
    for path in ["/client/v1/bookings", "/api/v1/bookings", "/api/v1/expedia/bookings"] {
        let path = format!("{path}/{{itinerary_id}}/messages");
        router = router
            .route(&path, open(get(index)))
            .route(&path, open(recorded(sessions, Kind::Messaging, post(store))));
    }
    router.with_state(bookings)
}

async fn index(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
) -> Result<Response, Failure> {
    let messages = bookings.messages(&buyer(&caller, None), &itinerary_id).await?;
    Ok(answer(StatusCode::OK, &conversation(messages, itinerary_id)))
}

async fn store(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let message: NewMessage = read_json(&read_body(request.into_body()).await?)?;
    let buyer = buyer(&caller, session.0);
    let sent = bookings.send_message(&buyer, &itinerary_id, &message).await?;
    Ok(answer(StatusCode::CREATED, &MessageSent::from(sent)))
}
