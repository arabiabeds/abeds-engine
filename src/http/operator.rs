//! What the requests of our own staff have in common: who asks, and how a body is read.
//!
//! ```text
//! /portal/**        signing in and out
//! /internal/v1/**   the Internal Control API. The portal's pages call it with their session, programs with a token
//!   operator(scope)   the caller is an operator, and the handler takes Extension<Operator>
//!   viewer(scope)     the caller may only look, too, and the handler takes Extension<Principal>
//!   in_person(what)   the operator sits at the portal and is no program
//!   recorded(kind)    what the caller does is in the session log, and the handler finds its Session
//!   holder(kind)      the client or agency in the address, and the handler takes Extension<Holder>
//! the pages
//!   signed_in(who)    somebody has a session of the portal, and the handler takes Extension<PortalPrincipal>
//! ```

use abeds_auth::internal::{Operator, authorize, authorize_operator};
use abeds_auth::portal::{Portal, PortalPrincipal, operators_only};
use abeds_auth::{Principal, Refusal};
use abeds_db::supplier_access::{Holder, Kind};
use abeds_foundation::decode::read_json;
use abeds_foundation::error::ApiError;
use abeds_sessionlog::{Kind as SessionKind, Meta, NewSession};
use jiff::Timestamp;
use laravel::http::{Method, Next, Redirect, middleware};
use laravel::prelude::*;
use serde::Deserialize;

use super::answers::{id, refused};
use super::sessions::{Opening, as_step};
use crate::services::session_log::SessionLog;

const MAX_BODY: usize = 1 << 20;

/// Lets an operator through who may do what an internal token needs `scope` for.
#[middleware]
pub async fn operator(
    portal: Inject<Portal>,
    mut request: Request,
    next: Next,
    scope: &'static str,
) -> laravel::Result<Response> {
    let operator = authorize_operator(&portal, request.headers(), scope, Timestamp::now()).await;
    request.extensions_mut().insert(operator.map_err(refused)?);
    Ok(next.run(request).await)
}

/// Lets a viewer through as well. Nothing here may name a supplier.
#[middleware]
pub async fn viewer(
    portal: Inject<Portal>,
    mut request: Request,
    next: Next,
    scope: &'static str,
) -> laravel::Result<Response> {
    let caller = authorize(&portal, request.headers(), "control_api", scope, Timestamp::now()).await;
    request.extensions_mut().insert(caller.map_err(refused)?);
    Ok(next.run(request).await)
}

/// Lets an operator through who is a person at the portal. It comes after the [`operator`] and before the session log, so
/// that the log never has what somebody else sent to such an address. `what` is what they do here, for whoever may not.
#[middleware]
pub async fn in_person(request: Request, next: Next, what: &'static str) -> laravel::Result<Response> {
    if request.extension::<Operator>().is_none_or(Operator::is_program) {
        let message = format!("{what} is available to operator portal sessions only");
        return Err(refused(ApiError::forbidden(message)));
    }
    Ok(next.run(request).await)
}

/// Records what somebody does, and with which booking when the address names one. `kind` is what a session is that such a
/// request starts. The check of the [`operator`] or the [`viewer`] comes first.
#[middleware]
pub async fn recorded(
    log: Inject<SessionLog>,
    request: Request,
    next: Next,
    kind: SessionKind,
) -> laravel::Result<Response> {
    let caller = request.extension::<Operator>().map(|who| &who.caller);
    let caller = caller.or_else(|| request.extension::<Principal>());
    let caller = caller.expect("the check of the caller comes first");
    let itinerary_id = request.route("itinerary_id").map(|id| id.trim().to_owned());
    let opening = Opening {
        session: NewSession {
            kind,
            principal: caller.commerce_tenant(),
            // A program is a client of its own, and a person at the portal is none.
            client_id: match caller {
                Principal::InternalToken(token) => token.name(),
                _ => String::new(),
            },
            organization_id: caller.organization_id().unwrap_or_default(),
        },
        summary: Meta::new(),
        itinerary_id: itinerary_id.filter(|id| !id.is_empty()),
    };
    as_step(&log, opening, request, next).await
}

/// Reads whose access a page is about. The addresses for clients and for agencies share their handlers.
#[middleware]
pub async fn holder(mut request: Request, next: Next, kind: Kind) -> laravel::Result<Response> {
    let name = match kind {
        Kind::Client => "client_id",
        Kind::Agency => "agency_id",
    };
    let id = id(name, request.route(name).unwrap_or_default())?;
    request.extensions_mut().insert(Holder { kind, id });
    Ok(next.run(request).await)
}

/// Whose session of the portal opens something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// Everybody who can sign in. A developer is still kept inside `/dev`.
    Anybody,
    Operator,
    /// Only a platform owner has more than one organization to choose from.
    PlatformOwner,
}

/// Lets a person through who is signed in to the portal, and no program: a token never opens a page. Whoever opens a page
/// without a session signs in first and comes back.
#[middleware]
pub async fn signed_in(
    portal: Inject<Portal>,
    mut request: Request,
    next: Next,
    who: Who,
) -> laravel::Result<Response> {
    let user = portal
        .authorize(request.headers(), request.uri(), Timestamp::now())
        .await;
    let user: PortalPrincipal = match user {
        Ok(user) => user,
        Err(Refusal::Redirect(path)) => return Ok(see_other(&path)),
        Err(Refusal::Denied(error)) => return Err(refused(error)),
        Err(Refusal::Disabled(error)) => return Err(disabled(error)),
    };
    match who {
        Who::Operator if !user.is_operator() => return Err(refused(operators_only())),
        Who::PlatformOwner if !user.can_switch_organization() => {
            let message = "only platform owners may switch Organization context";
            return Err(refused(ApiError::forbidden(message)));
        }
        _ => {}
    }
    request.extensions_mut().insert(user);
    Ok(next.run(request).await)
}

/// Refuses a write that a page of another site sends with the cookie of our staff.
///
/// The cookie itself is not sent from most of them, but it is from any other host of our own domain. A browser says where
/// a request comes from, and a program says nothing.
#[middleware]
pub async fn only_our_pages(request: Request, next: Next) -> laravel::Result<Response> {
    let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
    let from = request.header("sec-fetch-site").unwrap_or("none");
    if !is_read && !matches!(from, "same-origin" | "none") {
        return Err(refused(ApiError::forbidden(
            "this can only be done from the portal itself",
        )));
    }
    Ok(next.run(request).await)
}

/// The answer of a deployment without portal users.
pub fn disabled(error: ApiError) -> laravel::Error {
    laravel::Error::new(StatusCode::SERVICE_UNAVAILABLE, error)
}

pub fn see_other(path: &str) -> Response {
    Redirect::to(path).status(StatusCode::SEE_OTHER).into_response()
}

/// How much of a journal somebody wants to see.
#[laravel::query]
pub struct History {
    #[default]
    limit: String,
}

impl History {
    const USUAL: i64 = 100;
    const MOST: i64 = 500;

    pub fn limit(&self) -> laravel::Result<i64> {
        if self.limit.is_empty() {
            return Ok(Self::USUAL);
        }
        let limit = self.limit.parse().ok().filter(|limit| (1..=Self::MOST).contains(limit));
        limit.ok_or_else(|| {
            let error = ApiError::invalid(format!("limit must be an integer from 1 to {}", Self::MOST));
            refused(error.with_field("limit"))
        })
    }
}

/// Reads a body. A field we do not know is no mistake here: programs send some that only the Go service has.
pub fn read<T: for<'de> Deserialize<'de> + Default>(request: &Request) -> laravel::Result<T> {
    read_up_to(MAX_BODY, request)
}

pub fn read_up_to<T: for<'de> Deserialize<'de> + Default>(limit: usize, request: &Request) -> laravel::Result<T> {
    let body = request.content().map(|body| &**body).unwrap_or_default();
    if body.len() > limit {
        return Err(refused(ApiError::invalid("could not read the request body")));
    }
    read_json(body).map_err(refused)
}
