//! Answers: JSON as Go writes it, and refusals in the error envelope.

use abeds_auth::Refusal;
use abeds_foundation::error::ApiError;
use abeds_foundation::json;
use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, LOCATION, RETRY_AFTER};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

const JSON: HeaderValue = HeaderValue::from_static("application/json");

/// A refused request.
#[derive(Debug)]
pub struct Failure {
    status: StatusCode,
    error: ApiError,
}

impl Failure {
    /// Answers 503, whatever the code stands for: trying again later can help.
    pub fn unavailable(error: ApiError) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error,
        }
    }
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        let status = StatusCode::from_u16(error.code.status()).expect("every code has a valid status");
        Self { status, error }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut response = body(self.status, self.error.to_body());
        if let Some(seconds) = self.error.retry_after() {
            response.headers_mut().insert(RETRY_AFTER, seconds.into());
        }
        response
    }
}

/// What a guard refused, with the status its kind asks for.
pub fn refusal(refusal: Refusal) -> Response {
    match refusal {
        Refusal::Denied(error) => Failure::from(error).into_response(),
        Refusal::Disabled(error) => Failure::unavailable(error).into_response(),
        Refusal::Redirect(path) => {
            let mut response = StatusCode::SEE_OTHER.into_response();
            if let Ok(path) = HeaderValue::from_str(&path) {
                response.headers_mut().insert(LOCATION, path);
            }
            response
        }
    }
}

/// An answer. A value that cannot be written as JSON, a price that is not a number for example, is
/// a fault on our side: the caller gets a 500 and never half an answer.
pub fn answer(status: StatusCode, value: &impl Serialize) -> Response {
    match json::to_body(value) {
        Ok(bytes) => body(status, bytes),
        Err(error) => {
            tracing::error!(%error, "an answer could not be written as JSON");
            Failure::from(ApiError::internal()).into_response()
        }
    }
}

/// A document that is JSON already, as it is stored.
pub fn stored(document: String) -> Response {
    body(StatusCode::OK, document.into_bytes())
}

fn body(status: StatusCode, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    response.headers_mut().insert(CONTENT_TYPE, JSON);
    response
}
