//! The recorder of one client request: decides which session it belongs to and queues what happens.
//!
//! ```text
//! new -> record, note, ... (kept) -> resolve(id): the next step of that session
//!                                 -> id(): a new session   (whichever comes first)
//!     -> record, note, link, ... (queued) -> finish
//! ```

use std::mem;
use std::sync::Arc;

use jiff::Timestamp;
use tokio::sync::Mutex;

use crate::store::{Op, Write};
use crate::{Entry, EntryKind, Kind, Meta, NewSession, Relation, SessionId, Store};

/// Records one request into its session. Clones write to the same place.
///
/// A new recorder does not know its session yet: a quote belongs to the search it came from, which
/// is known only once the offer is read. Until [`resolve`](Self::resolve) or [`id`](Self::id)
/// decides, it keeps what it is given.
///
/// So every request has to reach one of the two, at the latest when its answer names the session. A
/// recorder dropped before that leaves nothing behind.
#[derive(Clone)]
pub struct Recorder(Arc<Shared>);

struct Shared {
    store: Store,
    principal: String,
    state: Mutex<State>,
}

/// `kept` holds the writes made before the decision, in order. `step` is this request's place among
/// the steps of the session and is on every entry it makes.
enum State {
    Undecided {
        session: NewSession,
        kept: Vec<Write>,
    },
    Decided {
        id: SessionId,
        step: i64,
        is_finished: bool,
    },
}

impl Recorder {
    #[must_use]
    pub fn new(store: Store, session: NewSession) -> Self {
        Self(Arc::new(Shared {
            store,
            principal: session.principal.clone(),
            state: Mutex::new(State::Undecided {
                session,
                kept: Vec::new(),
            }),
        }))
    }

    /// Continues a session for work no request carries, such as the follow-up of a booking. `None`
    /// when the session is gone. No principal is compared, because the caller is the service
    /// itself.
    pub async fn resume(store: Store, id: &SessionId) -> laravel::Result<Option<Self>> {
        let Some(found) = store.find(id).await? else {
            return Ok(None);
        };
        Ok(Some(Self(Arc::new(Shared {
            store,
            principal: found.principal,
            state: Mutex::new(State::Decided {
                id: id.clone(),
                step: found.steps + 1,
                is_finished: false,
            }),
        }))))
    }

    /// Makes this request the next step of an earlier session. Refused when there is no such
    /// session, when it is another principal's, and once the session is decided: the one the client
    /// named wins over the one its offer leads to.
    ///
    /// A refusal is no error for the client. The request gets a session of its own instead.
    pub async fn resolve(&self, id: &SessionId) -> bool {
        let mut state = self.0.state.lock().await;
        let State::Undecided { kept, .. } = &mut *state else {
            return false;
        };
        let found = self.0.store.find(id).await.unwrap_or_else(|error| {
            tracing::error!(%error, "session lookup failed");
            None
        });
        let Some(found) = found.filter(|session| session.principal == self.0.principal) else {
            return false;
        };

        let kept = mem::take(kept);
        self.decide(&mut state, id.clone(), found.steps + 1, kept).await;
        true
    }

    /// The session's id. Starts a new session when none was decided, and from then on
    /// [`resolve`](Self::resolve) refuses.
    pub async fn id(&self) -> SessionId {
        let mut state = self.0.state.lock().await;
        self.decided(&mut state).await.0
    }

    /// Adds an entry. A body over the limit keeps its start; `size` still says how long it was.
    pub async fn record(&self, mut entry: Entry) {
        let limit = self.0.store.max_body();
        if entry.body.len() > limit {
            entry.body.truncate(limit);
            entry.is_truncated = true;
        }
        self.write(Write::Entry(entry)).await;
    }

    pub async fn note(&self, name: &str, meta: Meta) {
        self.record(Entry::new(EntryKind::Note, name, meta)).await;
    }

    /// Ties the session to a booking, which also keeps it past the retention period. The first
    /// booking is the one the list shows; every one is recorded.
    pub async fn link(&self, itinerary_id: &str, relation: Relation) {
        if itinerary_id.is_empty() {
            return;
        }
        self.write(Write::Link {
            itinerary_id: itinerary_id.to_owned(),
            relation,
            at: Timestamp::now(),
        })
        .await;
    }

    pub async fn set_kind(&self, kind: Kind) {
        self.write(Write::Kind(kind)).await;
    }

    /// Adds to what the list of sessions shows about this one.
    pub async fn summarize(&self, fields: Meta) {
        if !fields.is_empty() {
            self.write(Write::Summary(fields)).await;
        }
    }

    /// Ends the step. The session takes its status; a second call does nothing.
    ///
    /// A new session whose request never gets here stays `in_progress`, which is how a crash shows.
    pub async fn finish(&self, succeeded: bool) {
        let mut state = self.0.state.lock().await;
        let (id, step) = self.decided(&mut state).await;
        let State::Decided { is_finished, .. } = &mut *state else {
            unreachable!("the session was just decided");
        };
        if mem::replace(is_finished, true) {
            return;
        }
        let write = Write::Finish {
            succeeded,
            at: Timestamp::now(),
        };
        self.0.store.send(Op::Write { id, step, write }).await;
    }

    // The lock is held while the write is queued, so entries keep the order they were made in.
    async fn write(&self, write: Write) {
        match &mut *self.0.state.lock().await {
            State::Undecided { kept, .. } => kept.push(write),
            State::Decided { id, step, .. } => {
                let (id, step) = (id.clone(), *step);
                self.0.store.send(Op::Write { id, step, write }).await;
            }
        }
    }

    /// The session and the step, minting a session when none is decided. The start is queued before
    /// the kept writes, so the writer meets the session before its entries.
    async fn decided(&self, state: &mut State) -> (SessionId, i64) {
        let (session, kept) = match state {
            State::Decided { id, step, .. } => return (id.clone(), *step),
            State::Undecided { session, kept } => (session.clone(), mem::take(kept)),
        };
        let at = Timestamp::now();
        let id = SessionId::mint(at);
        self.0
            .store
            .send(Op::Start {
                id: id.clone(),
                session,
                at,
            })
            .await;
        self.decide(state, id.clone(), 1, kept).await;
        (id, 1)
    }

    async fn decide(&self, state: &mut State, id: SessionId, step: i64, kept: Vec<Write>) {
        *state = State::Decided {
            id: id.clone(),
            step,
            is_finished: false,
        };
        for write in kept {
            let id = id.clone();
            self.0.store.send(Op::Write { id, step, write }).await;
        }
    }
}
