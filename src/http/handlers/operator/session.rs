//! Signing in to the portal and out of it.
//!
//! The sign-in page sends JSON and gets JSON. A plain form works too, and is sent on to a page.

use abeds_auth::Refusal;
use abeds_auth::portal::{BAD_CREDENTIALS, Portal, login_path, wants_json};
use abeds_auth::throttle::SignInRefused;
use abeds_foundation::decode::decode;
use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use laravel::http::header::{CONTENT_TYPE, RETRY_AFTER, SET_COOKIE};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::http::answers::{done, ok, refused};
use crate::http::caller;
use crate::http::operator::{disabled, see_other};

const MAX_BODY: usize = 8 << 10;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Credentials {
    username: String,
    password: String,
}

/// Where the user wanted to go before they had to sign in.
#[laravel::query]
pub struct Destination {
    #[default]
    next: String,
}

#[derive(Serialize)]
struct SignedIn {
    ok: bool,
    username: String,
    can_switch_organization: bool,
}

/// Counts failures by the network of the caller, like the sign-in of the agencies.
pub async fn store(
    portal: Inject<Portal>,
    Query(Destination { next }): Query<Destination>,
    request: Request,
) -> laravel::Result<Response> {
    is_enabled(&portal).await?;
    let (credentials, answers_json) = credentials(&request)?;
    let Credentials { username, password } = credentials;
    let (caller, now) = (caller::network(&request), Timestamp::now());
    let user = match portal.sign_in(&caller, &username, &password, now).await? {
        Ok(user) => user,
        Err(SignInRefused::Credentials) if !answers_json => {
            let page = login_path(&next).replacen('?', "?error=1&", 1);
            return Ok(see_other(&page));
        }
        Err(refusal) => {
            let error = refused(refusal.to_error(BAD_CREDENTIALS));
            return Err(match refusal {
                SignInRefused::Throttled { retry_after } => error.with_header(RETRY_AFTER, retry_after),
                SignInRefused::Credentials => error,
            });
        }
    };
    let response = if answers_json {
        ok(&SignedIn {
            ok: true,
            username: user.username.clone(),
            can_switch_organization: user.can_switch_organization(),
        })?
    } else {
        see_other(&user.landing(&next))
    };
    Ok(response.with_header(SET_COOKIE, portal.session_cookie(request.headers(), &user)))
}

pub async fn destroy(portal: Inject<Portal>, request: Request) -> laravel::Result<Response> {
    is_enabled(&portal).await?;
    let headers = request.headers();
    let response = if wants_json(headers) {
        done()?
    } else {
        see_other("/login")
    };
    Ok(response.with_header(SET_COOKIE, portal.sign_out_cookie(headers)))
}

pub(super) async fn is_enabled(portal: &Portal) -> laravel::Result<()> {
    portal.require_enabled().await.map_err(|refusal| match refusal {
        Refusal::Disabled(error) | Refusal::Denied(error) => disabled(error),
        Refusal::Redirect(_) => laravel::abort(503),
    })
}

/// What was filled in, and whether the caller reads JSON.
fn credentials(request: &Request) -> laravel::Result<(Credentials, bool)> {
    let body = request.content().map(|body| &**body).unwrap_or_default();
    let content_type = request.header(CONTENT_TYPE).unwrap_or_default().to_ascii_lowercase();
    if content_type.contains("application/json") {
        let read = (body.len() <= MAX_BODY).then(|| decode(body).ok()).flatten();
        let message = "login body must be JSON {username,password}";
        return Ok((read.ok_or_else(|| refused(ApiError::invalid(message)))?, true));
    }
    let field = |name: &str| {
        let mut fields = url::form_urlencoded::parse(body);
        fields
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.into_owned())
            .unwrap_or_default()
    };
    let credentials = Credentials {
        username: field("username"),
        password: field("password"),
    };
    Ok((credentials, wants_json(request.headers())))
}
