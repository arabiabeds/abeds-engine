//! `/webhooks`: the journal of what suppliers told us, a notice made up to try things out, and the client's
//! own subscription with the log of its deliveries.

use std::sync::Arc;

use abeds_auth::Module;
use abeds_booking::{Effect, Simulation, to_the_end};
use abeds_db::{notifications, webhooks};
use abeds_foundation::error::ApiError;
use abeds_sessionlog::Kind;
use abeds_webhooks::Subscribed;
use axum::Router;
use axum::extract::{Path, RawQuery, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{MethodRouter, get, post, put};
use serde::Deserialize;

use super::guard::{Caller, Guard};
use super::input::{Query, read_body, read_json};
use super::output::{Failure, answer};
use super::session::{Session, Sessions, recorded};
use crate::agencies::{Action, OperatorAction, Told, tell};
use crate::booking::{Bookings, buyer};
use crate::v1::webhook::{Delivery, DeliveryList, NotificationList, NotificationSimulated, Subscription, Unsubscribed};
use crate::webhooks::{Hooks, Listing, journal, owner};

pub fn routes(bookings: Bookings, hooks: Hooks, guard: &Arc<Guard>, sessions: &Sessions) -> Router {
    let mut router = Router::new();
    for path in [
        "/client/v1/webhooks/notifications",
        "/api/v1/webhooks/notifications",
        "/api/v1/expedia/notifications/list",
    ] {
        router = router.route(path, guard.protect(Some(Module::Webhooks), get(notifications)));
    }
    for path in ["/client/v1/webhooks/simulate", "/api/v1/webhooks/simulate"] {
        let simulated = recorded(sessions, Kind::Webhook, post(simulate));
        router = router.route(path, guard.protect_live(Some(Module::Webhooks), simulated));
    }
    let open = |route: MethodRouter<Hooks>| guard.protect(Some(Module::Webhooks), route);
    let subscription = put(subscribe).get(show).delete(unsubscribe);
    let own = Router::new()
        .route("/client/v1/webhooks/subscription", open(subscription))
        .route(
            "/client/v1/webhooks/subscription/rotate-secret",
            open(post(change_secret)),
        )
        .route("/client/v1/webhooks/subscription/test", open(post(test)))
        .route("/client/v1/webhooks/deliveries", open(get(deliveries)))
        .route(
            "/client/v1/webhooks/deliveries/{delivery_id}/redeliver",
            open(post(redeliver)),
        );
    router.with_state(bookings).merge(own.with_state(hooks))
}

async fn notifications(Caller { 0: caller, .. }: Caller, RawQuery(query): RawQuery) -> Result<Response, Failure> {
    let query = Query::parse(query.as_deref());
    let listing = Listing {
        filter: notifications::Filter {
            client_id: None,
            event_type: query.text("event_type").trim(),
            itinerary_id: query.text("itinerary_id").trim(),
            endpoint: query.text("endpoint").trim(),
            status: query.text("status").trim(),
        },
        limit: query.number("limit", 0),
        offset: query.number("offset", 0),
    };
    let page = journal(listing, &caller).await?;
    Ok(answer(StatusCode::OK, &NotificationList::from(page)))
}

/// Like a [cancellation](super::booking) it goes on until the agency has its money back.
async fn simulate(
    State(bookings): State<Bookings>,
    agencies: Told,
    Caller { 0: caller, .. }: Caller,
    request: Request,
) -> Result<Response, Failure> {
    let session = Session::of(&request);
    let simulation: Simulation = read_json(&read_body(request.into_body()).await?)?;
    let buyer = buyer(&caller, session.0);
    let work = async move {
        let received = bookings.simulate(&buyer, &simulation).await?;
        let is_cancelled = received.effect == Effect::BookingCancelled;
        let mut simulated = NotificationSimulated::from(received);
        if is_cancelled {
            let by = |operator| OperatorAction {
                action: Action::SimulatedCancel,
                itinerary_id: simulated.itinerary_id.clone(),
                operator,
                rooms: Vec::new(),
            };
            simulated.retail_settlement = tell(agencies, &caller, by).await;
        }
        Ok(simulated)
    };
    Ok(answer(StatusCode::OK, &to_the_end(work).await?))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Wanted {
    url: String,
    events: Option<Vec<String>>,
}

async fn subscribe(
    State(hooks): State<Hooks>,
    Caller { 0: caller, .. }: Caller,
    request: Request,
) -> Result<Response, Failure> {
    let wanted: Wanted = read_json(&read_body(request.into_body()).await?)?;
    let is_test = buyer(&caller, None).is_test;
    let events = wanted.events.unwrap_or_default();
    let subscribed = hooks.subscribe(&owner(&caller)?, is_test, &wanted.url, &events).await?;
    let status = match subscribed.secret {
        Some(_) => StatusCode::CREATED,
        None => StatusCode::OK,
    };
    Ok(answer(status, &Subscription::from(subscribed)))
}

async fn show(State(hooks): State<Hooks>, Caller { 0: caller, .. }: Caller) -> Result<Response, Failure> {
    let subscription = hooks.subscription(&owner(&caller)?).await?;
    let shown = Subscribed {
        subscription,
        secret: None,
    };
    Ok(answer(StatusCode::OK, &Subscription::from(shown)))
}

async fn unsubscribe(State(hooks): State<Hooks>, Caller { 0: caller, .. }: Caller) -> Result<Response, Failure> {
    hooks.unsubscribe(&owner(&caller)?).await?;
    Ok(answer(StatusCode::OK, &Unsubscribed { deleted: true }))
}

async fn change_secret(State(hooks): State<Hooks>, Caller { 0: caller, .. }: Caller) -> Result<Response, Failure> {
    let subscribed = hooks.change_secret(&owner(&caller)?).await?;
    Ok(answer(StatusCode::OK, &Subscription::from(subscribed)))
}

async fn test(State(hooks): State<Hooks>, Caller { 0: caller, .. }: Caller) -> Result<Response, Failure> {
    let delivery = hooks.test(&owner(&caller)?).await?;
    Ok(answer(StatusCode::OK, &Delivery::from(delivery)))
}

async fn deliveries(
    State(hooks): State<Hooks>,
    Caller { 0: caller, .. }: Caller,
    RawQuery(query): RawQuery,
) -> Result<Response, Failure> {
    let query = Query::parse(query.as_deref());
    let filter = webhooks::Filter {
        client_id: Some(&owner(&caller)?),
        status: query.text("status").trim(),
        event_type: query.text("event_type").trim(),
        itinerary_id: query.text("itinerary_id").trim(),
    };
    let (offset, limit) = (query.number("offset", 0), query.number("limit", 0));
    let deliveries = hooks.deliveries(&filter, offset, limit).await?;
    Ok(answer(StatusCode::OK, &DeliveryList::from(deliveries)))
}

/// Accepted and not done: it is sent with the next ones that are due.
async fn redeliver(
    State(hooks): State<Hooks>,
    Caller { 0: caller, .. }: Caller,
    Path(delivery_id): Path<String>,
) -> Result<Response, Failure> {
    let id = delivery_id.parse().ok().filter(|&id| id > 0);
    let id = id.ok_or_else(|| ApiError::not_found("delivery was not found"))?;
    let delivery = hooks.redeliver(Some(&owner(&caller)?), id).await?;
    Ok(answer(StatusCode::ACCEPTED, &Delivery::from(delivery)))
}
