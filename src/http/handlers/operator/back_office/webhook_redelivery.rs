//! A client's server is told something once more, after it was repaired.

use abeds_foundation::error::{ApiError, Code};
use abeds_webhooks::Webhooks;
use laravel::prelude::*;
use serde::Serialize;

use super::webhook_deliveries::Shown;
use crate::http::answers::{answer, id, refused};

#[derive(Serialize)]
struct Queued {
    success: bool,
    delivery: Shown,
}

/// Accepted and not done: it is sent with the next ones that are due.
pub async fn store(webhooks: Inject<Webhooks>, Params(delivery): Params<String>) -> laravel::Result<Response> {
    let id = id("id", &delivery)?;
    let queued = webhooks.redeliver(None, id).await.map_err(|error| match error.code {
        Code::NotFound => ApiError::not_found(format!("no such delivery, or its partner has no subscription: {id}")),
        _ => error,
    });
    let delivery = queued.map_err(refused)?.into();
    answer(
        StatusCode::ACCEPTED,
        &Queued {
            success: true,
            delivery,
        },
    )
}
