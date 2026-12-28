//! `match:hotel-list`

use std::path::PathBuf;

use abeds_mapping::{HotelList, HotelListSettings, Stage};
use laravel::console::{Console, clap};

/// Find the hotels of a supplier's list among ours, and make a workbook of the result. The database stays as it is.
#[derive(clap::Parser)]
#[command(name = "match:hotel-list")]
pub struct MatchHotelList {
    /// The file that tells about the supplier. See scripts/hotel-list/README.md.
    settings: PathBuf,

    /// Run only these steps: normalize, codes, enrich, match, arbitrate, combine, web, finalize.
    #[arg(long, value_name = "STEP", value_delimiter = ',')]
    stage: Vec<Stage>,

    /// Read this list, and not the one that the settings name.
    #[arg(long, value_name = "FILE")]
    file: Option<PathBuf>,

    /// Keep the files of the job here, and not where the settings say.
    #[arg(long, value_name = "FOLDER")]
    work: Option<PathBuf>,
}

#[laravel::console::command]
impl MatchHotelList {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let mut settings = HotelListSettings::read(&self.settings)?;
        if let Some(file) = self.file {
            settings = settings.with_input(file);
        }
        if let Some(folder) = self.work {
            settings = settings.with_work_dir(folder);
        }
        let workbook = settings.workbook();
        let list = HotelList::new(settings)?;
        let mut stages = if self.stage.is_empty() {
            Stage::ALL.to_vec()
        } else {
            self.stage
        };
        // Each step reads what those before it have written.
        stages.sort();
        for stage in &stages {
            console.line(list.run(*stage).await?.to_string());
        }
        if stages
            .iter()
            .any(|stage| matches!(stage, Stage::Combine | Stage::Finalize))
        {
            console.line(format!("The workbook is {}.", workbook.display()));
        }
        Ok(0)
    }
}
