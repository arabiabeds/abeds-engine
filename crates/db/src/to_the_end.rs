//! Work that goes on when nobody waits for it any more.

use laravel::task;
use tokio::sync::oneshot;

use crate::{Result, spawn};

/// Runs work to its end, whatever becomes of who waits for it. It starts right away, so who does not want to wait drops
/// what this returns.
///
/// The framework drops a request when its client hangs up and when its time is over, and what it was doing stops in the
/// middle. By then a supplier may have booked, or a card may be charged, and that has to be written down. A server that
/// stops waits for such work as it does for requests.
///
/// Fails when the work panics.
pub fn to_the_end<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> impl Future<Output = Result<T>> + Send {
    let (ends, ended) = oneshot::channel::<()>();
    let running = spawn(async move {
        let _ends = ends;
        work.await
    });
    // The server does not wait for what is only spawned. Once it stops it takes on nothing else to wait for, and then the
    // request that is still there keeps the work going.
    let _ = task::background(async move {
        let _ = ended.await;
        Ok(())
    });
    async move { Ok(running.await?) }
}
