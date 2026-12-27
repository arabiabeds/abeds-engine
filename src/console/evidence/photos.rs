//! `evidence:hash-photos`

use abeds_mapping::{PhotoTally, hash_photos};
use laravel::config::Section;
use laravel::console::{Console, clap};

use super::{Which, tell};
use crate::config::mapping::Host;
use crate::console::batch::Batch;

/// The kind of the job among the batch runs, which the Go service has given it.
const MODE: &str = "hash-images";

/// Download the photos of each property and give them numbers, so that the matching knows a photo again.
#[derive(clap::Parser)]
#[command(name = "evidence:hash-photos")]
pub struct HashPhotos {
    #[command(flatten)]
    which: Which,
}

#[laravel::console::command]
impl HashPhotos {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let survey = self.which.survey()?;
        let batch = Batch::start(MODE, false, &host).await;
        let progress = |tally: &PhotoTally| batch.report("properties", tally);
        let done = batch.watch(console, hash_photos(&survey, &progress)).await?;
        tell(console, done)
    }
}
