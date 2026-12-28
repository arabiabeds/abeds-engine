//! What a user asks the assistant.

use abeds_retail::RetailService;
use laravel::prelude::*;
use serde::Deserialize;

use crate::http::retail::{Agent, ok, read};

#[derive(Default, Deserialize)]
#[serde(default)]
struct NewMessage {
    /// 0 begins a conversation.
    conversation_id: i64,
    message: String,
}

/// Answers with the reply of the assistant.
pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    request: Request,
) -> laravel::Result<Response> {
    let NewMessage {
        conversation_id,
        message,
    } = read(&request)?;
    ok(&service.chat(&who, conversation_id, &message).await?)
}
