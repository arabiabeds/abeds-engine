//! How an answer and a refusal look on the surfaces our own pages use: the retail site and the operator portal.
//!
//! The pages read one form of refusal, `{"error":{"code","message","field","details"}}`. So every failure is put into
//! it, also those of the framework (see [`refusal`]).

use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json;
use laravel::http::header::{CACHE_CONTROL, CONTENT_TYPE, RETRY_AFTER};
use laravel::prelude::*;
use serde::Serialize;

pub const JSON: &str = "application/json";
const NOT_KEPT: &str = "no-store";

pub fn refused(error: ApiError) -> laravel::Error {
    let retry_after = error.retry_after();
    let refusal = laravel::Error::new(error.code.status(), error);
    match retry_after {
        Some(seconds) => refusal.with_header(RETRY_AFTER, seconds),
        None => refusal,
    }
}

/// The id in an address. A text that is none is a mistake of the caller, not something that does not exist.
pub fn id(name: &str, text: &str) -> laravel::Result<i64> {
    let id = text.parse().ok().filter(|id| *id > 0);
    id.ok_or_else(|| refused(ApiError::invalid(format!("{name} must be a positive integer")).with_field(name)))
}

/// An answer nobody may keep: it is about money and people.
pub fn answer(status: StatusCode, value: &impl Serialize) -> laravel::Result<Response> {
    let body = json::to_body(value)?;
    let headers = [(CONTENT_TYPE, JSON), (CACHE_CONTROL, NOT_KEPT)];
    Ok((status, headers, body).into_response())
}

pub fn ok(value: &impl Serialize) -> laravel::Result<Response> {
    answer(StatusCode::OK, value)
}

/// The answer to something that only had to be done.
pub fn done() -> laravel::Result<Response> {
    #[derive(Serialize)]
    struct Done {
        ok: bool,
    }
    ok(&Done { ok: true })
}

/// Puts any failure into the form the pages read. The status and the headers stay.
pub fn refusal(response: Response, error: &laravel::Error, request: &Request) -> Response {
    let status = response.status();
    let refusal = match error.downcast_ref::<ApiError>() {
        Some(refusal) => refusal.clone(),
        // The framework tells a wrong method from an address that does not exist. The pages do not.
        None if matches!(status, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) => {
            ApiError::not_found(format!("no such endpoint: {} {}", request.method(), request.path()))
        }
        None if status.is_client_error() => ApiError::new(Code::InvalidRequest, laravel::errors::public_message(error)),
        None => ApiError::internal(),
    };
    let status = if status == StatusCode::METHOD_NOT_ALLOWED {
        StatusCode::NOT_FOUND
    } else {
        status
    };
    let mut response = response
        .with_body(refusal.to_body())
        .with_header(CONTENT_TYPE, JSON)
        .with_header(CACHE_CONTROL, NOT_KEPT);
    *response.status_mut() = status;
    response
}
