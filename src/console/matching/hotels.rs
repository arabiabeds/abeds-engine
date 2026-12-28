//! `match:hotels`

use std::fs;
use std::path::PathBuf;

use abeds_mapping::{EvidenceClass, HotelPolicy, HotelRun, Leg, Legs, Queue, Tally};
use laravel::config::Section;
use laravel::console::{Console, clap};

use super::{Merging, legs, purpose, tell};
use crate::config::mapping::Host;
use crate::console::batch::Batch;

/// The kind of the job among the batch runs, which the Go service has given it.
const MODE: &str = "match";

/// Find the hotels that two suppliers both sell, and merge them where nothing speaks against it.
#[derive(clap::Parser)]
#[command(name = "match:hotels")]
pub struct MatchHotels {
    /// From which supplier to which one it looks, by their codes. It takes as long as the first one has hotels. Without it,
    /// every supplier that has hotels is held against every other one.
    #[arg(long, value_name = "SOURCE/TARGET", value_delimiter = ',')]
    pairs: Vec<Leg>,

    /// Hold only the hotels of this supplier against those of all others, by its code.
    #[arg(long, value_name = "SUPPLIER", conflicts_with = "pairs")]
    supplier: Option<String>,

    /// The score from which on a pair is proposed to an operator.
    #[arg(long, value_name = "SCORE", default_value_t = 0.75)]
    propose_from: f64,

    #[command(flatten)]
    merging: Merging,

    /// Merge only the pairs that one of these has decided, such as giata.
    #[arg(long, value_name = "CLASS", value_delimiter = ',', value_parser = class)]
    classes: Vec<EvidenceClass>,

    /// Look at this many hotels of every pair of suppliers, and not at all of them.
    #[arg(long, value_name = "HOTELS", value_parser = clap::value_parser!(i64).range(1..))]
    limit: Option<i64>,

    /// Look only at the hotels in this file, one id in a line.
    #[arg(long, value_name = "FILE", requires = "dry_run")]
    only: Option<PathBuf>,

    /// How many lookups the database works on at once.
    #[arg(long, value_name = "COUNT", default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=16))]
    lookups: u8,

    /// Leave the pairs alone that wait already.
    #[arg(long)]
    skip_queue: bool,

    /// Decide about the pairs that wait already, and look for no others.
    #[arg(long, conflicts_with_all = ["skip_queue", "dry_run"])]
    only_queue: bool,

    /// Take the pairs out of the queue that it does not find again.
    #[arg(long, conflicts_with_all = ["limit", "only_queue"])]
    retire: bool,
}

#[laravel::console::command]
impl MatchHotels {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let run = self.run()?;
        let mut file = self.merging.file.create()?;
        let batch = Batch::start(MODE, file.is_some(), &host).await;
        let progress = |leg: &Leg, tally: &Tally| batch.report(&leg.to_string(), &tally.sweep);
        let work = run.run(purpose(&mut file, &batch), &progress);
        let done = batch.watch(console, work).await?;
        tell(console, done)
    }
}

impl MatchHotels {
    fn run(&self) -> laravel::Result<HotelRun> {
        let among = self.only.as_ref().map(fs::read_to_string).transpose()?;
        let ids = |text: String| text.split_whitespace().map(str::to_owned).collect();
        Ok(HotelRun {
            legs: self.supplier.clone().map_or_else(|| legs(self.pairs.clone()), Legs::Of),
            propose_from: self.propose_from,
            policy: HotelPolicy {
                merge_from: self.merging.lowest_score(),
                classes: self.classes.clone(),
            },
            limit: self.limit,
            among: among.map(ids),
            lookups: self.lookups.into(),
            queue: match (self.skip_queue, self.only_queue) {
                (true, _) => Queue::Skip,
                (_, true) => Queue::Only,
                _ => Queue::First,
            },
            retires: self.retire,
        })
    }
}

fn class(label: &str) -> Result<EvidenceClass, String> {
    EvidenceClass::parse(label).ok_or_else(|| format!("nothing called \"{label}\" decides about a pair"))
}
