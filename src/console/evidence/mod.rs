//! The jobs that find out what else tells that two properties are one hotel. What they do is told in `abeds_mapping`; here is
//! how they are started.
//!
//! The buildings and the places of the open map come out of a file: `scripts/overture` exports them for a country.

mod buildings;
mod photos;
mod places;

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use abeds_mapping::{Properties, Survey};
use laravel::console::{Commands, Console, clap};
use serde::Serialize;

pub fn register(commands: &mut Commands) {
    commands.add::<buildings::ImportBuildings>();
    commands.add::<buildings::FindBuildings>();
    commands.add::<places::ImportPlaces>();
    commands.add::<places::FindPlaces>();
    commands.add::<photos::HashPhotos>();
}

/// Which properties a job looks at. Without any of these options it takes those that wait for an operator in a pair.
#[derive(clap::Args)]
struct Which {
    /// Only the properties in this country, such as SA.
    #[arg(long, value_name = "CODE")]
    country: Option<String>,

    /// Take everything in the country, and not only what waits for an operator.
    #[arg(long, requires = "country")]
    all: bool,

    /// Take only what these suppliers sell in the country, by their codes.
    #[arg(long, value_name = "SUPPLIER", value_delimiter = ',', requires = "all")]
    suppliers: Vec<String>,

    /// Leave out the pairs with a lower score.
    #[arg(long, value_name = "SCORE", default_value_t = 0.75, conflicts_with = "all")]
    from: f64,

    /// Take the properties in this file, one id in a line.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["country", "from"])]
    only: Option<PathBuf>,

    /// Stop after this many properties. Those that it has looked at before do not count.
    #[arg(long, value_name = "COUNT")]
    limit: Option<usize>,

    /// Look again at those that it has looked at before. A photo is downloaded again only when it did not come.
    #[arg(long)]
    again: bool,
}

impl Which {
    fn survey(self) -> laravel::Result<Survey> {
        let country = self.country.map(|code| code.to_uppercase());
        let among = match (self.only, country) {
            (Some(file), _) => {
                let ids = fs::read_to_string(&file).map_err(|error| unreadable(&file, &error))?;
                Properties::Named(ids.split_whitespace().map(str::to_owned).collect())
            }
            (None, Some(code)) if self.all => Properties::Country {
                code,
                suppliers: self.suppliers,
            },
            (None, country_code) => Properties::Waiting {
                from: self.from,
                country_code,
            },
        };
        Ok(Survey {
            among,
            limit: self.limit,
            again: self.again,
        })
    }
}

fn open(file: &Path) -> laravel::Result<BufReader<File>> {
    let opened = File::open(file).map_err(|error| unreadable(file, &error))?;
    Ok(BufReader::new(opened))
}

fn unreadable(file: &Path, error: &std::io::Error) -> laravel::Error {
    laravel::Error::msg(format!("{} cannot be read: {error}", file.display()))
}

/// Tells what a job has done, or that it was stopped.
fn tell(console: &mut Console, done: Option<impl Serialize>) -> laravel::Result<u8> {
    let Some(done) = done else {
        console.warn("Stopped. What was found is kept. Run the command again for the rest.");
        return Ok(130);
    };
    console.line(serde_json::to_string_pretty(&done)?);
    Ok(0)
}
