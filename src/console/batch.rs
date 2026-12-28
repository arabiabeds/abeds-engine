//! The row of a long job among the batch runs. An operator sees there that it is alive, how far it has come and how it
//! ended, and finds the command that starts it again.
//!
//! Of the jobs that merge what is the same only one works at a time, and the rows tell whose turn it is. Otherwise a row is
//! only looked at, and a job whose row cannot be written works all the same.

use std::fmt::Debug;
use std::sync::{Mutex, PoisonError};

use abeds_db::batch_runs::{self, End, Job};
use jiff::SignedDuration;
use laravel::console::{Console, Signal};
use laravel::prelude::*;
use laravel::task;
use serde::Serialize;
use tokio::sync::watch;

use crate::config::mapping::Host;

/// The kinds of job that merge. Two at once would judge by a catalogue that the other one is changing. The Go service has
/// the same rule for the same kinds, so its jobs and ours wait for each other too.
const MERGES: [&str; 3] = ["match", "match-rooms", "match-destinations"];
/// The job ahead is dead when it has missed this many stamps.
const ALIVE: SignedDuration = SignedDuration::from_mins(5);

pub struct Batch {
    /// `None` when there is no row.
    id: Option<i64>,
    merges: bool,
    progress: Mutex<Option<String>>,
}

/// How far a job has come, as a page of ours shows it.
#[derive(Serialize)]
struct Progress<'a, T> {
    message: &'a str,
    at: String,
    #[serde(flatten)]
    done: &'a T,
}

impl Batch {
    /// `mode` is the kind of the job. The rest of the row is how this process was started.
    pub async fn start(mode: &str, dry_run: bool, host: &Host) -> Self {
        let args = Vec::from_iter(std::env::args().skip(1));
        let job = Job {
            mode,
            args: &args,
            dry_run,
            host: &host.name,
            container: &host.container,
            image: &host.image,
            version: env!("CARGO_PKG_VERSION"),
            pid: std::process::id(),
        };
        let id = batch_runs::start(&job).await;
        Self {
            id: id
                .map_err(|error| tracing::warn!(%error, "the job has no row among the batch runs"))
                .ok(),
            merges: !dry_run && MERGES.contains(&mode),
            progress: Mutex::default(),
        }
    }

    pub fn id(&self) -> Option<i64> {
        self.id
    }

    /// Keeps what the next stamp says about how far the job has come. `message` names what it is in the middle of.
    pub fn report(&self, message: &str, done: &(impl Debug + Serialize)) {
        tracing::info!(?done, "{message}: a page is done");
        self.keep(message, done);
    }

    fn keep(&self, message: &str, done: &impl Serialize) {
        let at = laravel::now().to_string();
        let progress = json(&Progress { message, at, done });
        *self.progress.lock().unwrap_or_else(PoisonError::into_inner) = progress;
    }

    /// Lets the job work when it is its turn, and stamps its row meanwhile. Ctrl+C and `SIGTERM` end it where it waits for the database, so
    /// what it is in the middle of writing is taken back. `None` says that this has happened.
    pub async fn watch<T: Serialize>(
        &self,
        console: &mut Console,
        work: impl Future<Output = laravel::Result<T>>,
    ) -> laravel::Result<Option<T>> {
        let (stop, mut stopped) = watch::channel("");
        console.trap([Signal::Interrupt, Signal::Terminate], move |signal| {
            stop.send_replace(if matches!(signal, Signal::Terminate) {
                "SIGTERM"
            } else {
                "SIGINT"
            });
        })?;
        let work = async {
            self.wait_for_turn().await;
            work.await
        };
        let outcome = task::select! {
            outcome = work => Some(outcome),
            _ = stopped.wait_for(|signal| !signal.is_empty()) => None,
            () = self.stamp() => None,
        };
        let signal = *stopped.borrow();
        self.finish(outcome.as_ref(), signal).await;
        outcome.transpose()
    }

    /// Ends when every job that merges and has started earlier is done or dead. The ids decide who is first, so no two jobs
    /// ever wait for each other. A job without a row has no place in the queue and does not wait.
    async fn wait_for_turn(&self) {
        let Some(id) = self.id.filter(|_| self.merges) else {
            return;
        };
        loop {
            match batch_runs::ahead(id, &MERGES, ALIVE).await {
                Ok(None) => return,
                Ok(Some((ahead, mode))) => {
                    tracing::info!(ahead, mode, "waiting for a job that merges");
                    self.keep(&format!("waiting for #{ahead} {mode}"), &());
                }
                Err(error) => tracing::warn!(%error, "whose turn it is could not be read"),
            }
            task::sleep(5.seconds()).await;
        }
    }

    /// Never ends.
    async fn stamp(&self) {
        loop {
            // A job counts as dead when it was not stamped for an hour, so some of these may fail.
            task::sleep(1.minute()).await;
            let progress = self.progress();
            if let Some(id) = self.id
                && let Err(error) = batch_runs::stamp(id, progress.as_deref()).await
            {
                tracing::warn!(%error, id, "the row of the job could not be stamped");
            }
        }
    }

    async fn finish<T: Serialize>(&self, outcome: Option<&laravel::Result<T>>, signal: &str) {
        let Some(id) = self.id else {
            return;
        };
        let error = match outcome {
            Some(Ok(_)) => String::new(),
            Some(Err(error)) => error.to_string(),
            None => format!("interrupted by {signal}"),
        };
        let summary = outcome.and_then(|outcome| json(outcome.as_ref().ok()?));
        let progress = self.progress();
        let end = End {
            progress: progress.as_deref(),
            summary: summary.as_deref(),
            error: &error,
            signal: if outcome.is_none() { signal } else { "" },
        };
        if let Err(error) = batch_runs::finish(id, &end).await {
            tracing::warn!(%error, id, "the row of the job could not be closed");
        }
    }

    fn progress(&self) -> Option<String> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn json(value: &impl Serialize) -> Option<String> {
    serde_json::to_string(value).ok()
}
