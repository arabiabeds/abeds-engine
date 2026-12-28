//! What a card provider tells us without being asked.
//!
//! The caller is the provider and not an agent, so its signature stands for the session.

use abeds_foundation::error::ApiError;
use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::retail::{ok, refused};

const MAX_NOTICE: usize = 256 << 10;

#[derive(Serialize)]
struct Received {
    received: bool,
}

pub async fn store(service: Inject<RetailService>, request: Request) -> laravel::Result<Response> {
    let body = request.content().map(|body| &**body).unwrap_or_default();
    if body.len() > MAX_NOTICE {
        return Err(refused(ApiError::invalid("unreadable webhook body")));
    }
    service.payment_notice(request.headers(), body).await?;
    ok(&Received { received: true })
}
