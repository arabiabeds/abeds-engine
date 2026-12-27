//! `evidence:import-buildings` and `evidence:find-buildings`

use std::path::PathBuf;

use abeds_mapping::{BuildingTally, Imported, find_buildings, import_buildings};
use laravel::config::Section;
use laravel::console::{Console, clap};

use super::{Which, open, tell};
use crate::config::mapping::Host;
use crate::console::batch::Batch;

// The kinds of the jobs among the batch runs, which the Go service has given them.
const IMPORT: &str = "import-overture-buildings";
const FIND: &str = "resolve-buildings";

/// Read the buildings around our properties out of an export of the open map.
#[derive(clap::Parser)]
#[command(name = "evidence:import-buildings")]
pub struct ImportBuildings {
    /// What scripts/overture/export-buildings.sh has written.
    file: PathBuf,
}

#[laravel::console::command]
impl ImportBuildings {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let file = open(&self.file)?;
        let batch = Batch::start(IMPORT, false, &host).await;
        let progress = |done: &Imported| batch.report("buildings", done);
        let done = batch.watch(console, import_buildings(file, &progress)).await?;
        tell(console, done)
    }
}

/// Find the building that each property stands in. A hotel is likely the same one as another in its building.
#[derive(clap::Parser)]
#[command(name = "evidence:find-buildings")]
pub struct FindBuildings {
    #[command(flatten)]
    which: Which,
}

#[laravel::console::command]
impl FindBuildings {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let survey = self.which.survey()?;
        let batch = Batch::start(FIND, false, &host).await;
        let progress = |tally: &BuildingTally| batch.report("properties", tally);
        let done = batch.watch(console, find_buildings(&survey, &progress)).await?;
        tell(console, done)
    }
}
