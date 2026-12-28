//! `match:all`

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};

use laravel::console::{Console, Signal, clap};
use laravel::prelude::*;
use laravel::process::{OutputKind, Process};
use laravel::stream::StreamExt;
use laravel::task;
use tokio::sync::watch;

/// How long a step may take to close its row when this command is stopped, in seconds. Docker kills the whole container
/// after ten.
const GRACE: i64 = 8;

/// Find the hotels, then the rooms and then the regions that are the same at several suppliers, and merge them where
/// nothing speaks against it. The first step that fails is the last one.
///
/// Each step is a process of its own and has its own row among the batch runs, so its memory is given back when it is done.
#[derive(clap::Parser)]
#[command(name = "match:all")]
pub struct MatchAll {
    /// Hold only the hotels of this supplier against those of all others, by its code. The rooms and the regions are looked
    /// at in full all the same, because they follow from the hotels.
    #[arg(long, value_name = "SUPPLIER")]
    supplier: Option<String>,
}

#[laravel::console::command]
impl MatchAll {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let (stop, mut stopped) = watch::channel(false);
        console.trap([Signal::Interrupt, Signal::Terminate], move |_| {
            stop.send_replace(true);
        })?;
        let program = env::current_exe()?.into_os_string();
        for step in self.steps() {
            let command = [program.clone()].into_iter().chain(step.iter().map(OsString::from));
            let mut job = Process::new(command).forever().quietly().start()?;
            let mut output = job.chunks();
            while let Some(chunk) = task::select! {
                chunk = output.next() => chunk,
                _ = stopped.wait_for(|stopped| *stopped) => None,
            } {
                match chunk.kind() {
                    OutputKind::Stdout => io::stdout().write_all(chunk.bytes())?,
                    OutputKind::Stderr => io::stderr().write_all(chunk.bytes())?,
                }
            }
            if *stopped.borrow() {
                job.stop(GRACE.seconds()).await?;
                return Ok(super::stopped(console));
            }
            job.wait().await?.ensure_successful()?;
        }
        Ok(0)
    }
}

impl MatchAll {
    /// In the only order that they may run in: which rooms are the same is asked inside of one hotel, and which regions by
    /// the hotels that they share.
    fn steps(&self) -> [Vec<&str>; 3] {
        let mut hotels = vec!["match:hotels", "--lookups", "4"];
        if let Some(supplier) = &self.supplier {
            hotels.extend(["--supplier", supplier]);
        }
        [hotels, vec!["match:rooms"], vec!["match:destinations"]]
    }
}
