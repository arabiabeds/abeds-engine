//! Who is calling, and whether they may use a part of the API.
//!
//! The order is fixed: portal session, partner key, the module, then the number of requests. The
//! module check looks at the credential alone and runs before a handler reads anything. That is why
//! its 403 is harmless, while somebody else's booking has to be a 404: this answer is the same for
//! every id.

use std::sync::Arc;

use abeds_auth::portal::Portal;
use abeds_auth::{Clients, Mode, Module, Principal, Refusal, partner};
use abeds_foundation::error::{ApiError, Code};
use axum::Extension;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse as _, Response};
use axum::routing::MethodRouter;
use jiff::Timestamp;

use super::gateway::without_panic;
use super::output::{Failure, refusal};

const MODE: HeaderName = HeaderName::from_static("x-abeds-mode");
/// What a refused access token is answered with (RFC 6750, 3). A refused signature never had such a header.
const CHALLENGE: HeaderValue = HeaderValue::from_static("Bearer error=\"invalid_token\"");

/// The caller of a guarded route, for its handler.
pub type Caller = Extension<Principal>;

/// The caller's name for the request log.
#[derive(Clone, Debug)]
pub(super) struct SignedInAs(pub String);

pub struct Guard {
    pub clients: Arc<Clients>,
    pub portal: Arc<Portal>,
}

#[derive(Clone)]
struct Rule {
    guard: Arc<Guard>,
    module: Option<Module>,
    live_only: bool,
}

impl Guard {
    /// Lets signed-in callers through, and only those who bought `module` when it is given.
    ///
    /// It guards the methods the route has. Any other method stays an unknown endpoint, with or
    /// without a credential.
    pub fn protect<S: Clone + Send + Sync + 'static>(
        self: &Arc<Self>,
        module: Option<Module>,
        route: MethodRouter<S>,
    ) -> MethodRouter<S> {
        self.apply(module, false, route)
    }

    /// The same for a route that a test key may not use.
    pub fn protect_live<S: Clone + Send + Sync + 'static>(
        self: &Arc<Self>,
        module: Option<Module>,
        route: MethodRouter<S>,
    ) -> MethodRouter<S> {
        self.apply(module, true, route)
    }

    fn apply<S: Clone + Send + Sync + 'static>(
        self: &Arc<Self>,
        module: Option<Module>,
        live_only: bool,
        route: MethodRouter<S>,
    ) -> MethodRouter<S> {
        let rule = Rule {
            guard: Arc::clone(self),
            module,
            live_only,
        };
        route.route_layer(from_fn_with_state(rule, check))
    }

    /// A portal session comes first: the portal's own pages call these routes. A developer's session
    /// does not count, because it would make them an operator of the live system. They call the API
    /// with their own key, like the partner they work for.
    async fn principal(&self, headers: &HeaderMap) -> Result<Principal, Response> {
        let now = Timestamp::now();
        if let Some(user) = self.portal.principal(headers, now).await
            && !user.is_developer()
        {
            return Ok(Principal::Portal(user));
        }
        let header = headers.get(AUTHORIZATION);
        let header = header.map(|value| String::from_utf8_lossy(value.as_bytes()));
        let refused = match partner::authenticate(&self.clients, header.as_deref(), now) {
            Ok(client) => return Ok(Principal::Partner(client)),
            Err(refused) => refused,
        };
        let is_token = header.is_some_and(|header| self.clients.takes_token(&header));
        let is_denied = matches!(refused, Refusal::Denied(_));
        let mut response = refusal(refused);
        if is_token && is_denied {
            response.headers_mut().insert(WWW_AUTHENTICATE, CHALLENGE);
        }
        Err(response)
    }
}

/// Tells a caller what their writes do.
pub(super) fn mode_of(mode: Mode) -> (HeaderName, HeaderValue) {
    (MODE, HeaderValue::from_static(mode.as_str()))
}

async fn check(State(rule): State<Rule>, mut request: Request, next: Next) -> Response {
    let principal = match rule.guard.principal(request.headers()).await {
        Ok(principal) => principal,
        Err(refused) => return refused,
    };
    let mode = principal.mode();
    let name = SignedInAs(principal.log_name());

    let allowed = match rule.allows(&principal) {
        Ok(()) => rule.guard.clients.admit(&principal, rule.module).await,
        refused => refused,
    };
    let mut response = if let Err(error) = allowed {
        Failure::from(error).into_response()
    } else {
        request.extensions_mut().insert(principal);
        // Caught here and not only at the gateway, so that the mode is told even then.
        without_panic(next.run(request)).await
    };
    response.headers_mut().extend([mode_of(mode)]);
    response.extensions_mut().insert(name);
    response
}

impl Rule {
    fn allows(&self, principal: &Principal) -> Result<(), ApiError> {
        if let Some(module) = self.module
            && !principal.has_module(module)
        {
            return Err(ApiError::new(
                Code::NotEntitled,
                format!(
                    "this credential is not entitled to the {:?} module; contact ArabiaBeds to add it",
                    module.as_str()
                ),
            ));
        }
        if self.live_only && principal.mode() != Mode::Live {
            return Err(ApiError::forbidden(
                "this endpoint is not available to sandbox (mode=test) credentials; use a live partner key or the \
                 operator portal",
            ));
        }
        Ok(())
    }
}
