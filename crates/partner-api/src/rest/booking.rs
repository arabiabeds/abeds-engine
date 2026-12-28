//! The booking endpoints. A quote has two names of the same meaning, `quote` and `prebook`.
//!
//! A create goes on in the session of its quote, and turns it into the session of a booking. A change of
//! a booking has a session of its own that is found by the itinerary, and so has the question what a
//! cancellation would cost. Reading leaves none.

use std::sync::Arc;

use abeds_auth::Module;
use abeds_booking::{CreateRequest, QuoteRequest, UpdateRequest, listed_rooms, to_the_end};
use abeds_db::bookings::Filter;
use abeds_sessionlog::Kind;
use axum::Router;
use axum::extract::{Path, RawQuery, Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::{MethodRouter, delete, get, post, put};

use super::guard::{Caller, Guard};
use super::input::{Query, read_body, read_json};
use super::output::{Failure, answer};
use super::session::{Session, Sessions, recorded};
use crate::agencies::{Action, OperatorAction, Told, tell};
use crate::booking::{Bookings, Listing, buyer, cancel_quote, cancelled, created, itinerary, list, notices, updated};
use crate::v1;
use crate::v1::booking::BookingCancelled;

/// The rooms a cancellation is about.
const ROOMS: &str = "room_indexes";

/// Says that the booking in the answer was made by an earlier create.
const IDEMPOTENT_REPLAY: HeaderName = HeaderName::from_static("idempotent-replay");

pub fn routes(bookings: Bookings, guard: &Arc<Guard>, sessions: &Sessions) -> Router {
    let open = |route: MethodRouter<Bookings>| guard.protect(Some(Module::Booking), route);
    let logged = |kind, route| recorded(sessions, kind, route);
    let mut router = Router::new();
    for path in [
        "/client/v1/bookings/quote",
        "/client/v1/bookings/prebook",
        "/api/v1/bookings/quote",
        "/api/v1/bookings/prebook",
        "/api/v1/expedia/hold",
    ] {
        router = router.route(path, open(logged(Kind::Shopping, post(quote))));
    }
    for path in ["/client/v1/bookings", "/api/v1/bookings", "/api/v1/expedia/booking"] {
        router = router.route(path, open(logged(Kind::Shopping, post(create))));
    }
    for path in ["/client/v1/bookings", "/api/v1/bookings", "/api/v1/expedia/bookings"] {
        let one = format!("{path}/{{itinerary_id}}");
        router = router
            .route(path, open(get(index)))
            .route(&one, open(get(show)))
            .route(&one, open(logged(Kind::Update, put(update))))
            .route(&one, open(logged(Kind::Cancellation, delete(cancel))))
            .route(
                &format!("{one}/cancel-penalties"),
                open(logged(Kind::CancelQuote, get(cancel_penalties))),
            )
            .route(&format!("{one}/notifications"), open(get(notifications)));
    }
    router.with_state(bookings)
}

async fn quote(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let request: QuoteRequest = read_json(&read_body(request.into_body()).await?)?;
    let quote = bookings.quote(&buyer(&caller, session.0), request).await?;
    Ok(answer(StatusCode::OK, &v1::booking::Quote::from(quote)))
}

async fn create(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let request: CreateRequest = read_json(&read_body(request.into_body()).await?)?;
    let booked = bookings.create(&buyer(&caller, session.0), request).await?;
    let is_replay = booked.is_replay;
    let mut response = answer(StatusCode::CREATED, &created(booked, &caller));
    if is_replay {
        let headers = response.headers_mut();
        headers.insert(IDEMPOTENT_REPLAY, HeaderValue::from_static("true"));
    }
    Ok(response)
}

async fn index(Caller { 0: caller, .. }: Caller, RawQuery(query): RawQuery) -> Result<Response, Failure> {
    let query = Query::parse(query.as_deref());
    let text = |name| query.text(name).trim();
    let listing = Listing {
        filter: Filter {
            client_id: None,
            status: text("status"),
            property_id: text("property_id"),
            itinerary_id: text("itinerary_id"),
            client_reference: text("client_reference"),
            email: text("email"),
            checkin_from: text("checkin_from"),
            checkin_to: text("checkin_to"),
            ..Filter::default()
        },
        sort: text("sort"),
        limit: query.number("limit", 0),
        offset: query.number("offset", 0),
    };
    Ok(answer(StatusCode::OK, &list(listing, &caller).await?))
}

async fn show(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
) -> Result<Response, Failure> {
    let booking = bookings.get(&buyer(&caller, None), &itinerary_id).await?;
    Ok(answer(StatusCode::OK, &itinerary(booking, &caller)))
}

async fn update(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let request: UpdateRequest = read_json(&read_body(request.into_body()).await?)?;
    let buyer = buyer(&caller, session.0);
    let answered = bookings.update(&buyer, &itinerary_id, request).await?;
    Ok(answer(StatusCode::OK, &updated(answered, &caller)))
}

/// An agency gets its money back for what an operator cancels. Both belong together, also when the operator closes the
/// page after the first.
async fn cancel(
    State(bookings): State<Bookings>,
    agencies: Told,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
    RawQuery(query): RawQuery,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let query = Query::parse(query.as_deref());
    let rooms = listed_rooms(query.all(ROOMS))?;
    let reason = query.text("reason").trim().to_owned();
    let buyer = buyer(&caller, session.0);
    let work = async move {
        let answered = bookings.cancel(&buyer, &itinerary_id, &rooms, &reason).await?;
        let by = |operator| OperatorAction {
            action: Action::Cancel,
            itinerary_id,
            operator,
            rooms,
        };
        Ok(BookingCancelled {
            retail_settlement: tell(agencies, &caller, by).await,
            ..cancelled(answered)
        })
    };
    Ok(answer(StatusCode::OK, &to_the_end(work).await?))
}

async fn cancel_penalties(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
    RawQuery(query): RawQuery,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let rooms = listed_rooms(Query::parse(query.as_deref()).all(ROOMS))?;
    let buyer = buyer(&caller, session.0);
    let terms = bookings.cancel_terms(&buyer, &itinerary_id, &rooms).await?;
    Ok(answer(StatusCode::OK, &cancel_quote(terms)))
}

async fn notifications(
    State(bookings): State<Bookings>,
    Caller { 0: caller, .. }: Caller,
    Path(itinerary_id): Path<String>,
) -> Result<Response, Failure> {
    let answered = bookings.notices(&buyer(&caller, None), &itinerary_id).await?;
    Ok(answer(StatusCode::OK, &notices(answered, itinerary_id)))
}
