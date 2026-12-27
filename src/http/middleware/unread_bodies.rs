//! Reads what nobody has read of a request before its answer goes out, as the Go service does.
//!
//! Traefik sends the requests of everybody over the same few connections. The HTTP library closes a connection whose last
//! request was not read to its end, and tells nobody. The next request on it can be anybody's, and fails with a 502 that
//! this service never hears of: whoever sends long bodies with a wrong key would take the searches of others with them.

use std::future::poll_fn;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use http_body::{Frame, SizeHint};
use laravel::http::header::{CONNECTION, HeaderValue};
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::task;

/// Stands around everything else, because anything may answer without having read the request.
#[middleware]
pub async fn read_to_the_end(request: Request, next: Next) -> laravel::Result<Response> {
    let (head, body) = request.into_http().into_parts();
    let with = |body| Request::from_http(axum::extract::Request::from_parts(head, body));
    if body.is_end_stream() {
        return Ok(next.run(with(body)).await);
    }
    let body = Arc::new(Mutex::new(body));
    let answer = next.run(with(Body::new(Lent(Arc::clone(&body))))).await;
    // An answer that still holds the body reads it on its way out.
    let Some(rest) = Arc::into_inner(body) else {
        return Ok(answer);
    };
    if has_ended(rest.into_inner().unwrap_or_else(PoisonError::into_inner)).await {
        return Ok(answer);
    }
    Ok(answer.with_header(CONNECTION, HeaderValue::from_static("close")))
}

/// Throws away what is left of a body. Whether its end came in time: a body can go on for ever.
async fn has_ended(mut body: Body) -> bool {
    let end = async {
        loop {
            match poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await {
                Some(Ok(_)) => {}
                end => return end.is_none(),
            }
        }
    };
    task::timeout(30.seconds(), end).await.unwrap_or(false)
}

/// The body for whoever answers. What they leave of it stays with the lender.
struct Lent(Arc<Mutex<Body>>);

impl Lent {
    fn body(&self) -> MutexGuard<'_, Body> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HttpBody for Lent {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut *self.body()).poll_frame(context)
    }

    fn is_end_stream(&self) -> bool {
        self.body().is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body().size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body of which no more comes.
    struct Stalled;

    impl HttpBody for Stalled {
        type Data = Bytes;
        type Error = axum::Error;

        fn poll_frame(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
            Poll::Pending
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_a_body_is_not_waited_for_for_ever() {
        assert!(has_ended(Body::from("a body")).await);
        assert!(!has_ended(Body::new(Stalled)).await);
    }
}
