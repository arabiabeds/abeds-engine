//! `evidence:import-places` and `evidence:find-places`

use std::path::PathBuf;

use abeds_mapping::{Google, Imported, PlaceTally, find_places, import_places};
use laravel::config::Section;
use laravel::console::{Console, clap};

use super::{Which, open, tell};
use crate::config::mapping::Host;
use crate::config::services::GooglePlaces;
use crate::console::batch::Batch;

// The kinds of the jobs among the batch runs, which the Go service has given them.
const IMPORT: &str = "import-overture-places";
const FIND: &str = "resolve-places";

/// How many properties Google is asked for when nobody says how many. A mistake must not use up what the key is good for.
const SEARCHES: usize = 20_000;

/// Read the hotels and the other lodging of a country out of an export of the open map.
#[derive(clap::Parser)]
#[command(name = "evidence:import-places")]
pub struct ImportPlaces {
    /// What scripts/overture/export-lodging.sh has written.
    file: PathBuf,
}

#[laravel::console::command]
impl ImportPlaces {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let file = open(&self.file)?;
        let batch = Batch::start(IMPORT, false, &host).await;
        let progress = |done: &Imported| batch.report("places", done);
        let done = batch.watch(console, import_places(file, &progress)).await?;
        tell(console, done)
    }
}

/// Find the place on a map that each property is. Two properties that are one place are one hotel.
#[derive(clap::Parser)]
#[command(name = "evidence:find-places")]
pub struct FindPlaces {
    /// Ask Google, and not the open map. It needs GOOGLE_PLACES_API_KEY, and stops after 20000 properties unless --limit
    /// says otherwise.
    #[arg(long)]
    google: bool,

    #[command(flatten)]
    which: Which,
}

#[laravel::console::command]
impl FindPlaces {
    async fn handle(
        self,
        console: &mut Console,
        host: Section<Host>,
        account: Section<GooglePlaces>,
    ) -> laravel::Result<u8> {
        let mut survey = self.which.survey()?;
        let google = self.google.then(|| Google::new(&account.key)).transpose()?;
        if google.is_some() {
            survey.limit.get_or_insert(SEARCHES);
        }
        let batch = Batch::start(FIND, false, &host).await;
        let progress = |tally: &PlaceTally| batch.report("properties", tally);
        let work = find_places(&survey, google.as_ref(), &progress);
        let done = batch.watch(console, work).await?;
        tell(console, done)
    }
}
