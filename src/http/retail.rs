//! What every request to the retail site's API has in common: who asks, and how a body is read.
//!
//! The only caller is the site's own pages. So a body with a field nobody knows is a mistake of ours and refused.

use std::ops::Deref;

use abeds_auth::retail::{Retail, RetailPrincipal};
use abeds_foundation::decode::decode_known;
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use laravel::auth::{Authenticatable, RequestGuard};
use laravel::container::singleton;
use laravel::hash::PasswordHash;
use laravel::http::header::{CONTENT_TYPE, SET_COOKIE};
use laravel::http::{Method, Next, middleware};
use laravel::prelude::*;
use serde::Deserialize;

use super::answers::JSON;
pub use super::answers::{answer, done, id, ok, refused};

/// The forms are small. Only a logo needs more.
const MAX_FORM: usize = 64 << 10;

/// Somebody of an agency who is signed in. A handler takes `Authenticated<Agent>`.
#[derive(Clone)]
pub struct Agent(RetailPrincipal);

impl Deref for Agent {
    type Target = RetailPrincipal;

    fn deref(&self) -> &RetailPrincipal {
        &self.0
    }
}

/// Only what the framework needs to pass an agent on. Signing in is not left to it: the sessions and the passwords
/// are the Go service's too.
impl Authenticatable for Agent {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.user.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// Lets only signed-in agents through.
pub struct Agents(Inject<Retail>);

#[singleton]
async fn agents(retail: Inject<Retail>) -> laravel::Result<Agents> {
    Ok(Agents(retail))
}

impl RequestGuard for Agents {
    type User = Agent;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<Agent>> {
        let headers = request.headers();
        if let Some(principal) = self.0.principal(headers, Timestamp::now()).await {
            return Ok(Some(Agent(principal)));
        }
        let refused = refused(ApiError::unauthorized("sign in to continue"));
        if self.0.has_session(headers) {
            // One that is over, or whose user is locked out, would only be sent again.
            return Err(refused.with_header(SET_COOKIE, self.0.sign_out_cookie(headers)));
        }
        Err(refused)
    }
}

/// Refuses a write that is not JSON.
///
/// The form of another site can be sent here with the agent's cookie, but not as JSON: for that the browser asks
/// first whether it may, and nobody here says yes.
#[middleware]
pub async fn only_json(request: Request, next: Next) -> laravel::Result<Response> {
    let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
    let content_type = request.header(CONTENT_TYPE).unwrap_or_default();
    let media_type = content_type.split(';').next().unwrap_or_default().trim();
    if !is_read && !media_type.eq_ignore_ascii_case(JSON) {
        return Err(refused(ApiError::invalid("request body must be application/json")));
    }
    Ok(next.run(request).await)
}

pub fn read<T: for<'de> Deserialize<'de> + Default>(request: &Request) -> laravel::Result<T> {
    read_up_to(MAX_FORM, request)
}

pub fn read_up_to<T: for<'de> Deserialize<'de> + Default>(limit: usize, request: &Request) -> laravel::Result<T> {
    let body = request.content().map(|body| &**body).unwrap_or_default();
    let malformed = |reason: &str| refused(ApiError::invalid(format!("malformed JSON body: {reason}")));
    if body.len() > limit {
        return Err(malformed("request body too large"));
    }
    decode_known(body).map_err(|unreadable| malformed(&unreadable.reason))
}
