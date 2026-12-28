//! What changes in a search while a page shows it.

use abeds_retail::RetailService;
use laravel::http::sse::{Event, EventStream};
use laravel::prelude::*;

use crate::http::retail::Agent;

/// A browser that lost the connection comes back by itself and names the last event it got. When that was the end of
/// the search it is told that there is no content, which is the only answer that stops it.
pub async fn index(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(search): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let last_seen = request.header("last-event-id").and_then(|id| id.parse().ok());
    let Some(mut updates) = service.updates(&who, &search, last_seen)? else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let events = EventStream::channel(async move |sender| {
        while let Some(event) = updates.next().await {
            let id = event.revision.to_string();
            sender.send(Event::new(event.name, event.data).id(id)).await?;
        }
        Ok(())
    });
    Ok(events.without_end_event().into_response())
}
