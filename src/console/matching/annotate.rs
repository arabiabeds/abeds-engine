//! `match:annotate`

use abeds_mapping::{Annotated, Annotation, Leg};
use laravel::config::Section;
use laravel::console::{Console, clap};

use super::{File, legs, purpose, tell};
use crate::config::mapping::Host;
use crate::console::batch::Batch;

/// Among the batch runs it is a job that finds pairs, as it is in the Go service.
const MODE: &str = "match";

/// Look again at the hotels that wait for an operator, and write down anew what speaks for and against each pair. Nothing is
/// merged, and no pair gets another score.
#[derive(clap::Parser)]
#[command(name = "match:annotate")]
pub struct MatchAnnotate {
    /// From which supplier to which one the pairs were found, by their codes. Without it, between any two that have hotels.
    #[arg(long, value_name = "SOURCE/TARGET", value_delimiter = ',')]
    pairs: Vec<Leg>,

    /// Look at this many pairs, and not at all of them.
    #[arg(long, value_name = "PAIRS", value_parser = clap::value_parser!(i64).range(1..))]
    limit: Option<i64>,

    /// How many lookups the database works on at once.
    #[arg(long, value_name = "COUNT", default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=16))]
    lookups: u8,

    #[command(flatten)]
    file: File,
}

#[laravel::console::command]
impl MatchAnnotate {
    async fn handle(self, console: &mut Console, host: Section<Host>) -> laravel::Result<u8> {
        let run = Annotation {
            legs: legs(self.pairs),
            limit: self.limit,
            lookups: self.lookups.into(),
        };
        let mut file = self.file.create()?;
        let batch = Batch::start(MODE, file.is_some(), &host).await;
        let progress = |annotated: &Annotated| batch.report("queue", &annotated.queue);
        let work = run.run(purpose(&mut file, &batch), &progress);
        let done = batch.watch(console, work).await?;
        tell(console, done)
    }
}
