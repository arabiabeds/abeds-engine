//! Signing in and out.

use abeds_auth::retail::{BAD_CREDENTIALS, Retail};
use abeds_auth::throttle::SignInRefused;
use jiff::Timestamp;
use laravel::http::header::{RETRY_AFTER, SET_COOKIE};
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::caller;
use crate::http::retail::{done, read, refused};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Credentials {
    email: String,
    password: String,
}

/// Counts failures by the network of the caller.
pub async fn store(retail: Inject<Retail>, request: Request) -> laravel::Result<Response> {
    let Credentials { email, password } = read(&request)?;
    let (caller, now) = (caller::network(&request), Timestamp::now());
    match retail.sign_in(&caller, &email, &password, now).await? {
        Ok(user_id) => {
            let cookie = retail.session_cookie(request.headers(), user_id, now);
            Ok(done()?.with_header(SET_COOKIE, cookie))
        }
        Err(refusal) => {
            let error = refused(refusal.to_error(BAD_CREDENTIALS));
            Err(match refusal {
                SignInRefused::Throttled { retry_after } => error.with_header(RETRY_AFTER, retry_after),
                SignInRefused::Credentials => error,
            })
        }
    }
}

pub async fn destroy(retail: Inject<Retail>, request: Request) -> laravel::Result<Response> {
    let cookie = retail.sign_out_cookie(request.headers());
    Ok(done()?.with_header(SET_COOKIE, cookie))
}
