//! `match:destinations`

use abeds_mapping::{DestinationRun, Leg};
use laravel::config::Section;
use laravel::console::{Console, clap};

use super::{Merging, purpose, tell};
use crate::config::mapping::Host;
use crate::console::batch::Batch;

/// The kind of the job among the batch runs, which the Go service has given it.
const MODE: &str = "match-destinations";

/// Find the regions of a supplier that are the zones of another one, and merge them where nothing speaks against it.
#[derive(clap::Parser)]
#[command(name = "match:destinations")]
pub struct MatchDestinations {
    /// From the supplier with the zones to the one with the regions, by their codes.
    #[arg(long, value_name = "ZONES/REGIONS", default_value = "juniper/expedia")]
    pair: Leg,

    #[command(flatten)]
    merging: Merging,
}

#[laravel::console::command]
impl MatchDestinations {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let run = DestinationRun {
            merge_from: self.merging.lowest_score(),
            leg: self.pair,
        };
        let mut file = self.merging.file.create()?;
        let batch = Batch::start(MODE, file.is_some(), &host).await;
        let done = batch.watch(console, run.run(purpose(&mut file, &batch))).await?;
        tell(console, done)
    }
}
