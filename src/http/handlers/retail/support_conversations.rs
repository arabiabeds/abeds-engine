//! What a user and the assistant said to each other.

use abeds_retail::RetailService;
use laravel::prelude::*;

use crate::http::retail::{Agent, id, ok};

pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(conversation): Params<String>,
) -> laravel::Result<Response> {
    let id = id("conversation_id", &conversation)?;
    ok(&service.conversation(&who, id).await?)
}
