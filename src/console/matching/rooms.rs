//! `match:rooms`

use abeds_mapping::{Folds, RoomClass, RoomRun, RoomStep};
use laravel::config::Section;
use laravel::console::{Console, clap};

use super::{Merging, purpose, tell};
use crate::config::mapping::Host;
use crate::console::batch::Batch;

/// The kind of the job among the batch runs, which the Go service has given it.
const MODE: &str = "match-rooms";

/// Find the rooms that are the same one inside every hotel, and merge them where nothing speaks against it.
#[derive(clap::Parser)]
#[command(name = "match:rooms")]
pub struct MatchRooms {
    #[command(flatten)]
    merging: Merging,

    /// Leave these pairs to an operator, whatever they score: exact_name, room_code, base_name or similar_name.
    #[arg(long, value_name = "CLASS", value_delimiter = ',', value_parser = class)]
    hold: Vec<RoomClass>,

    /// Compare the suppliers in this many hotels, and not in all of them.
    #[arg(long, value_name = "HOTELS", value_parser = clap::value_parser!(i64).range(1..))]
    limit: Option<i64>,

    /// How many hotels are merged at once.
    #[arg(long, value_name = "COUNT", default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=16))]
    workers: u8,

    #[command(flatten)]
    folds: FoldArguments,
}

/// Which suppliers list one room several times, by their codes. An empty list leaves a fold out.
#[derive(clap::Args)]
#[command(next_help_heading = "Rooms that one supplier lists several times")]
struct FoldArguments {
    /// Suppliers that list a room once for every rate plan, with the plan in the code of the room.
    #[arg(long, value_name = "SUPPLIERS", value_delimiter = ',', default_value = "hyperguest")]
    by_rate_code: Vec<String>,

    /// Suppliers that list a room several times with nothing to tell them apart.
    #[arg(long, value_name = "SUPPLIERS", value_delimiter = ',', default_value = "expedia")]
    identical: Vec<String>,

    /// Suppliers that list a room several times by one name, or nearly so.
    #[arg(long, value_name = "SUPPLIERS", value_delimiter = ',', default_value = "juniper")]
    by_name: Vec<String>,

    /// The score from which on two names of one supplier are nearly one.
    #[arg(long, value_name = "SCORE", default_value_t = 0.9)]
    similar_from: f64,

    /// Suppliers that list a room once for every board, with the board at the end of its name.
    #[arg(long, value_name = "SUPPLIERS", value_delimiter = ',', default_value = "hyperguest")]
    by_board: Vec<String>,

    /// Look at this many hotels of every supplier, and not at all of them.
    #[arg(long, value_name = "HOTELS", value_parser = clap::value_parser!(i64).range(1..))]
    fold_limit: Option<i64>,
}

#[laravel::console::command]
impl MatchRooms {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let run = RoomRun {
            folds: self.folds.into(),
            merge_from: self.merging.lowest_score(),
            hold: self.hold,
            limit: self.limit,
            workers: self.workers.into(),
        };
        let mut file = self.merging.file.create()?;
        let batch = Batch::start(MODE, file.is_some(), &host).await;
        let progress = |step: &'static str, done: RoomStep<'_>| batch.report(step, &done);
        let work = run.run(purpose(&mut file, &batch), &progress);
        let done = batch.watch(console, work).await?;
        tell(console, done)
    }
}

impl From<FoldArguments> for Folds {
    fn from(arguments: FoldArguments) -> Self {
        let named = |suppliers: Vec<String>| suppliers.into_iter().filter(|code| !code.is_empty()).collect();
        Self {
            by_rate_code: named(arguments.by_rate_code),
            identical: named(arguments.identical),
            by_name: named(arguments.by_name),
            similar_from: arguments.similar_from,
            by_board: named(arguments.by_board),
            limit: arguments.fold_limit,
        }
    }
}

fn class(label: &str) -> Result<RoomClass, String> {
    RoomClass::parse(label).ok_or_else(|| format!("no pair of rooms is called \"{label}\""))
}
