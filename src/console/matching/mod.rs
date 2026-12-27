//! The jobs that find what is the same at two suppliers. What they do is told in `abeds_mapping`; here is how they are
//! started.
//!
//! They can work for hours, beside a server that goes on selling. The row of a job among the batch runs shows how far it has
//! come. `match:all` is what whoever has fetched the hotels of a supplier starts afterwards.
//!
//! `match:hotel-list` is another kind of job: it only reads, is done in minutes, and leaves a workbook.

mod all;
mod annotate;
mod destinations;
mod hotel_list;
mod hotels;
mod rooms;

use std::fs;
use std::io::BufWriter;
use std::path::PathBuf;

use abeds_mapping::{Leg, Legs, Purpose};
use laravel::console::{Commands, Console, clap};
use serde::Serialize;

use self::all::MatchAll;
use self::annotate::MatchAnnotate;
use self::destinations::MatchDestinations;
use self::hotel_list::MatchHotelList;
use self::hotels::MatchHotels;
use self::rooms::MatchRooms;
use super::batch::Batch;

pub fn register(commands: &mut Commands) {
    commands.add::<MatchAll>();
    commands.add::<MatchHotels>();
    commands.add::<MatchRooms>();
    commands.add::<MatchDestinations>();
    commands.add::<MatchAnnotate>();
    commands.add::<MatchHotelList>();
}

/// What a job may do with the pairs that it finds.
#[derive(clap::Args)]
struct Merging {
    /// The score from which on a pair is merged when nothing speaks against it. A merge cannot be undone.
    #[arg(long, value_name = "SCORE", default_value_t = 0.95)]
    merge_from: f64,

    /// Merge nothing.
    #[arg(long, conflicts_with = "merge_from")]
    no_merge: bool,

    #[command(flatten)]
    file: File,
}

/// The file of a dry run.
#[derive(clap::Args)]
struct File {
    /// Change nothing, and write into this file what it would do.
    #[arg(long, value_name = "FILE")]
    dry_run: Option<PathBuf>,
}

type Lines = BufWriter<fs::File>;

impl Merging {
    fn lowest_score(&self) -> Option<f64> {
        (!self.no_merge).then_some(self.merge_from)
    }
}

impl File {
    /// `None` when the run is for real.
    fn create(&self) -> laravel::Result<Option<Lines>> {
        let file = self.dry_run.as_ref().map(fs::File::create);
        Ok(file.transpose()?.map(BufWriter::new))
    }
}

/// Those that were named, or else all.
fn legs(named: Vec<Leg>) -> Legs {
    if named.is_empty() {
        Legs::All
    } else {
        Legs::These(named)
    }
}

fn purpose<'a>(file: &'a mut Option<Lines>, batch: &Batch) -> Purpose<'a> {
    match file {
        Some(file) => Purpose::DryRun(file),
        None => Purpose::Merge { run_id: batch.id() },
    }
}

/// Tells what a job has done, or that it was stopped.
fn tell(console: &mut Console, done: Option<impl Serialize>) -> laravel::Result<u8> {
    let Some(done) = done else {
        return Ok(stopped(console));
    };
    console.line(serde_json::to_string_pretty(&done)?);
    Ok(0)
}

/// Tells that a job was stopped, and gives the code that it ends with.
fn stopped(console: &mut Console) -> u8 {
    console.warn("Stopped. What was merged stays merged. Run the command again for the rest.");
    130
}
