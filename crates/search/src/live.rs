//! A search that answers while its suppliers do.
//!
//! ```text
//! task:    suppliers -> Running -> Revision ──┐ one place, the newest wins
//! caller:                       next() <──────┘ -> answer -> SentPage -> client
//! ```
//!
//! The search never waits for its client. It leaves its newest state in one place, and a client that
//! reads slowly gets fewer and larger steps. The last state is never replaced, so it always arrives.
//!
//! What stands there are offers and content, not a page: the page is priced when it is sent.

use std::sync::Arc;

use abeds_foundation::error::ApiError;
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::fanout::Budget;
use crate::service::{SearchService, Seeker};
use crate::{Outcome, Request, failed};

/// The state of a streamed search after some answers.
pub struct Revision {
    /// Always increases, but skips numbers when the client was slow.
    pub number: u64,
    /// The last one. It equals the answer of an ordinary search.
    pub is_complete: bool,
    /// These count calls and not suppliers: one supplier can be asked in several. A failed call has
    /// answered too.
    pub suppliers_total: usize,
    pub suppliers_answered: usize,
    pub outcome: Outcome,
}

impl Revision {
    /// A search that was not streamed: it has this one state.
    #[must_use]
    pub fn only(outcome: Outcome) -> Self {
        let answered = outcome.supplier_timings.len();
        Self {
            number: 1,
            is_complete: true,
            suppliers_total: answered,
            suppliers_answered: answered,
            outcome,
        }
    }
}

type State = Option<Result<Arc<Revision>, ApiError>>;

/// A running streamed search. Dropping it breaks off the supplier calls.
pub struct SearchStream {
    newest: watch::Receiver<State>,
    has_ended: bool,
    search: JoinHandle<()>,
}

impl Drop for SearchStream {
    fn drop(&mut self) {
        self.search.abort();
    }
}

impl SearchStream {
    pub(crate) fn start(
        service: Arc<SearchService>,
        seeker: Seeker,
        request: Request,
        now: Timestamp,
        budget: Budget,
    ) -> Self {
        let (place, newest) = watch::channel(None);
        let search = abeds_db::spawn(async move {
            if let Err(error) = run(&service, seeker, request, now, &budget, &place).await {
                place.send_replace(Some(Err(error)));
            }
        });
        Self {
            newest,
            has_ended: false,
            search,
        }
    }

    /// The next state worth sending; `None` after the last one or after an error. An error takes the
    /// place of a state that was not read yet. When it comes first, nothing was found out at all and
    /// the caller can still answer with it alone.
    pub async fn next(&mut self) -> Option<Result<Arc<Revision>, ApiError>> {
        if self.has_ended {
            return None;
        }
        let state = match self.newest.changed().await {
            Ok(()) => self.newest.borrow_and_update().clone(),
            Err(_) => None,
        };
        let state = state.unwrap_or_else(|| Err(failed("the search ended early", &"its task has stopped")));
        self.has_ended = !matches!(&state, Ok(revision) if !revision.is_complete);
        Some(state)
    }
}

async fn run(
    service: &SearchService,
    seeker: Seeker,
    request: Request,
    now: Timestamp,
    budget: &Budget,
    place: &watch::Sender<State>,
) -> Result<(), ApiError> {
    let query = service.prepare(seeker, request, now).await?;
    let mut running = service.begin(query, budget).await?;
    let mut number = 0;
    let mut has_news = false;
    // The first offers are sent at once.
    let mut next_page = Instant::now();
    loop {
        tokio::select! {
            reply = running.next() => match reply {
                Some(reply) => has_news |= running.take(reply),
                None => break,
            },
            () = sleep_until(next_page), if has_news => {}
        }
        let (total, answered) = running.progress();
        // After the last answer the last page follows at once and says the same.
        if has_news && answered < total && Instant::now() >= next_page {
            number += 1;
            let revision = Revision {
                number,
                is_complete: false,
                suppliers_total: total,
                suppliers_answered: answered,
                outcome: running.so_far().await?,
            };
            place.send_replace(Some(Ok(Arc::new(revision))));
            has_news = false;
            next_page = Instant::now() + service.settings.stream_window;
        }
    }
    let (total, answered) = running.progress();
    let revision = Revision {
        number: number + 1,
        is_complete: true,
        suppliers_total: total,
        suppliers_answered: answered,
        outcome: running.finish().await?,
    };
    place.send_replace(Some(Ok(Arc::new(revision))));
    Ok(())
}
