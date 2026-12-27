//! What tells that two records are one hotel, beside the records themselves: the building that each stands in, the place that
//! it is on a map, and its photos.
//!
//! ```text
//! export of the open map ──> its buildings ──> the one around a property, or the nearest one
//!                        └─> its lodging   ──> the place with the name or the number of a property
//! a search at Google     ──> the ids of the best answers
//! the photos of a supplier ──> a number for each
//! ```
//!
//! Every job keeps what it finds, and the next matching run reads it. None of them changes a hotel. A job that was stopped
//! goes on where it was, because it leaves out what it has looked at already.

mod buildings;
mod google;
mod pace;
mod photo;
mod photos;
mod places;

use std::io::BufRead;

use abeds_db::{Error, Result, hotel_proposals, properties};
use serde::Serialize;

use crate::csv::{Row, Table};

pub use buildings::{BuildingTally, find_buildings, import_buildings};
pub use google::Google;
pub use photos::{PhotoTally, hash_photos};
pub use places::{PlaceTally, find_places, import_places};

/// Which properties a job looks at.
#[derive(Clone, Debug)]
pub struct Survey {
    pub among: Properties,
    /// It ends after so many of them. Those that it has looked at before do not count.
    pub limit: Option<usize>,
    /// Look at those again that it has looked at before.
    pub again: bool,
}

#[derive(Clone, Debug)]
pub enum Properties {
    /// Those of the hotels in the pairs that wait for an operator with at least the score `from`. The evidence matters most
    /// there.
    Waiting { from: f64, country_code: Option<String> },
    /// All that some suppliers sell in a country. Without suppliers those of every one.
    Country { code: String, suppliers: Vec<String> },
    /// These, by their ids.
    Named(Vec<String>),
}

impl Properties {
    async fn ids(&self) -> Result<Vec<String>> {
        match self {
            Self::Waiting { from, country_code } => {
                hotel_proposals::waiting_properties(*from, country_code.as_deref()).await
            }
            Self::Country { code, suppliers } => properties::in_country(code, suppliers).await,
            Self::Named(ids) => Ok(ids.clone()),
        }
    }
}

impl Survey {
    /// How many more a job may look at after `done`.
    fn left(&self, done: usize) -> Option<usize> {
        self.limit.map(|limit| limit.saturating_sub(done))
    }
}

/// What an import has done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Imported {
    pub imported: usize,
    /// Records that say too little to be of use.
    pub skipped: usize,
}

/// How many records of an export one statement writes.
const RECORDS: usize = 1_000;

/// Writes an export into its table. `read` makes nothing of a record that says too little.
async fn import<T>(
    file: impl BufRead,
    needed: &[&str],
    read: impl Fn(&Row<'_>) -> Option<T>,
    write: impl AsyncFn(&[T]) -> Result<()>,
    progress: &(dyn Fn(&Imported) + Sync),
) -> Result<Imported> {
    let mut table = Table::open(file, needed)?;
    let mut done = Imported::default();
    loop {
        let first = table.lines() + 1;
        let mut records = Vec::with_capacity(RECORDS);
        while records.len() < RECORDS {
            let Some(row) = table.next()? else {
                break;
            };
            match read(&row) {
                Some(record) => records.push(record),
                None => done.skipped += 1,
            }
        }
        if records.is_empty() {
            return Ok(done);
        }
        let written = write(&records).await;
        written.map_err(|error| Error::msg(format!("lines {first} to {}: {error}", table.lines())))?;
        done.imported += records.len();
        progress(&done);
    }
}
