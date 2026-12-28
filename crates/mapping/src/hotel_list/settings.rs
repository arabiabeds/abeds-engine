//! What is special about a supplier: where its list is, what the columns mean, and where it sells.
//!
//! Nothing else in this module knows which supplier it works for. What only one of them needs becomes a key here.
//! `scripts/hotel-list/jolly-tur.json` is an example.

use std::fmt::Display;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use abeds_db::{Error, Result};
use abeds_matching::normalize_name;
use serde::Deserialize;
use serde::de::IgnoredAny;

/// All paths count from the folder that the command is started in.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// A short name, which files are called by.
    pub(super) supplier: String,
    pub(super) input: Input,
    /// Where the supplier sells, two letters each. Our hotels there are those that a hotel in the list can be, and they
    /// also say which words are rare: "Deniz" is a common one in Turkey only. A supplier that sells near a border needs the
    /// country behind it as well.
    pub(super) countries: Vec<String>,
    /// Which of the numberings in the company catalogue the ids of the supplier may belong to. None of them leaves the ids
    /// out of it.
    #[serde(default)]
    pub(super) code_namespaces: Vec<String>,
    /// How far from the hotel in the list the one may be that its id leads to. See [`codes`](super::codes) before you raise
    /// it.
    #[serde(default = "code_radius")]
    pub(super) code_verify_radius_m: u32,
    #[serde(default)]
    pub(super) thresholds: Thresholds,
    #[serde(default)]
    data: Data,
    work_dir: Option<PathBuf>,
    // The rest is for people.
    #[serde(default, rename = "display_name")]
    _display_name: IgnoredAny,
    #[serde(default, rename = "notes")]
    _notes: IgnoredAny,
    #[serde(default, rename = "last_run")]
    _last_run: IgnoredAny,
}

/// The file with the list.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    pub path: PathBuf,
    /// The ending of the file says it when this does not.
    format: Option<Format>,
    /// Which sheet of a workbook has the list, from 1.
    #[serde(default = "first")]
    pub sheet: NonZeroUsize,
    #[serde(default = "yes")]
    pub has_header: bool,
    /// What stands between the values of a text file.
    #[serde(default = "comma")]
    pub delimiter: char,
    pub columns: Columns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Format {
    Csv,
    /// An Excel file, or another one that a spreadsheet program writes.
    #[serde(rename = "xlsx")]
    Workbook,
}

/// Where our values are in the file. Only the name has to be there: it is the one thing that tells a hotel from a place.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Columns {
    pub name: Column,
    pub external_id: Option<Column>,
    pub lat: Option<Column>,
    pub lon: Option<Column>,
    pub city: Option<Column>,
    pub country: Option<Column>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, expecting = "a column is the text of its header, or its position from 0")]
pub(super) enum Column {
    Position(usize),
    Header(String),
}

/// Where a decision changes, on the scale from 0 to 100 of [`decision`](super::decision).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Thresholds {
    /// Below it the best hotel of the algorithm is no opinion.
    pub algo_min: u8,
    /// From here on a hotel is taken without anybody looking at it.
    pub accept: u8,
    /// From here on somebody has to look at it. Below it there is none.
    pub review: u8,
    /// Below it the web is asked.
    pub web_review_ceiling: u8,
}

/// Files that this job does not write itself.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    code_hits: Option<PathBuf>,
}

impl Settings {
    pub fn read(file: &Path) -> Result<Self> {
        let refuse = |error: &dyn Display| Error::msg(format!("{}: {error}", file.display()));
        let text = fs::read_to_string(file).map_err(|error| refuse(&error))?;
        text.parse().map_err(|error| refuse(&error))
    }

    /// Reads another delivery of the supplier than the one that is named here.
    pub fn with_input(mut self, file: PathBuf) -> Self {
        self.input.path = file;
        self.input.format = None;
        self
    }

    pub fn with_work_dir(self, folder: PathBuf) -> Self {
        Self {
            work_dir: Some(folder),
            ..self
        }
    }

    /// The folder that every step keeps its file in.
    pub fn work_dir(&self) -> PathBuf {
        let usual = || Path::new("work").join(&self.supplier);
        self.work_dir.clone().unwrap_or_else(usual)
    }

    /// The workbook that all of it is for.
    pub fn workbook(&self) -> PathBuf {
        self.work_dir().join(format!("{}-mapping.xlsx", self.supplier))
    }

    /// What `scripts/hotel-list/export-code-hits.sh` has written.
    pub(super) fn code_hits(&self) -> PathBuf {
        let usual = || Path::new("data").join(&self.supplier).join("code_hits.csv");
        self.data.code_hits.clone().unwrap_or_else(usual)
    }

    fn check(&self) -> std::result::Result<(), String> {
        if self.supplier.trim().is_empty() {
            return Err("supplier is empty".to_owned());
        }
        self.input.columns.check(self.input.has_header)?;
        if self.countries.is_empty() {
            return Err("countries is empty, but it says which hotels there are to choose from".to_owned());
        }
        let is_code = |code: &String| code.len() == 2 && code.bytes().all(|letter| letter.is_ascii_uppercase());
        if let Some(country) = self.countries.iter().find(|country| !is_code(country)) {
            return Err(format!("countries has {country:?}, which is no code of two letters"));
        }
        let Thresholds { review, accept, .. } = self.thresholds;
        if review > accept || accept > 100 {
            return Err(format!(
                "thresholds: review ({review}) <= accept ({accept}) <= 100 is not so"
            ));
        }
        Ok(())
    }
}

impl std::str::FromStr for Settings {
    type Err = String;

    fn from_str(text: &str) -> std::result::Result<Self, String> {
        let mut settings: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        for country in &mut settings.countries {
            *country = country.trim().to_uppercase();
        }
        settings.check()?;
        Ok(settings)
    }
}

impl Input {
    pub fn format(&self) -> Format {
        let ending = self.path.extension().map(|ending| ending.to_ascii_lowercase());
        let is_workbook =
            ending.is_some_and(|ending| ["xlsx", "xlsm", "xlsb", "xls", "ods"].iter().any(|of| ending == *of));
        let usual = if is_workbook { Format::Workbook } else { Format::Csv };
        self.format.unwrap_or(usual)
    }
}

impl Columns {
    fn check(&self, has_header: bool) -> std::result::Result<(), String> {
        let optional = [&self.external_id, &self.lat, &self.lon, &self.city, &self.country];
        for column in optional.into_iter().flatten().chain([&self.name]) {
            let Column::Header(header) = column else {
                continue;
            };
            if !has_header {
                return Err(format!(
                    "a file without a header needs a position from 0, and not {header:?}"
                ));
            }
            if normalize_name(header).is_empty() {
                return Err(format!("no column can be found by {header:?}: say its position from 0"));
            }
        }
        Ok(())
    }
}

impl Column {
    /// Where the column is in a file with this header.
    ///
    /// Suppliers rename "Latitude" to "LAT" from one delivery to the next, so case and punctuation do not count, and a part
    /// of the header is enough when no other one has it.
    pub fn find(&self, header: &[String]) -> Result<usize> {
        let wanted = match self {
            Self::Position(at) => return Ok(*at),
            Self::Header(text) => normalize_name(text),
        };
        let names = Vec::from_iter(header.iter().map(|name| normalize_name(name)));
        if let Some(at) = names.iter().position(|name| *name == wanted) {
            return Ok(at);
        }
        let mut having = names.iter().zip(0..).filter(|(name, _)| name.contains(&wanted));
        match (having.next(), having.next()) {
            (Some((_, at)), None) => Ok(at),
            _ => Err(Error::msg(format!(
                "no column, or more than one, is called {wanted:?} in {header:?}: say its position from 0"
            ))),
        }
    }
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            algo_min: 62,
            accept: 85,
            review: 55,
            web_review_ceiling: 90,
        }
    }
}

fn code_radius() -> u32 {
    500
}

fn first() -> NonZeroUsize {
    NonZeroUsize::MIN
}

fn yes() -> bool {
    true
}

fn comma() -> char {
    ','
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(text: &str) -> String {
        text.parse::<Settings>().unwrap_err()
    }

    #[test]
    fn the_example_can_be_read() -> Result<()> {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/hotel-list/jolly-tur.json");
        let settings = Settings::read(&example)?;
        assert_eq!(settings.input.format(), Format::Workbook);
        assert_eq!(settings.countries, ["TR", "CY"]);
        // Our ids of Expedia belong to this numbering, and not to the one that is called "expedia".
        assert_eq!(settings.code_namespaces, ["expedia_rapid"]);
        assert_eq!(settings.thresholds, Thresholds::default());
        Ok(())
    }

    #[test]
    fn what_is_not_said_has_a_usual_value() {
        let text = r#"{"supplier": "x", "input": {"path": "in.CSV", "columns": {"name": "Hotel Name", "lat": 2}}, "countries": [" tr"]}"#;
        let settings: Settings = text.parse().unwrap();
        let input = &settings.input;
        assert_eq!(
            (input.format(), input.sheet.get(), input.delimiter),
            (Format::Csv, 1, ',')
        );
        assert!(input.has_header);
        assert_eq!(input.columns.lat, Some(Column::Position(2)));
        assert_eq!(
            (settings.countries.as_slice(), settings.code_verify_radius_m),
            (&["TR".to_owned()][..], 500)
        );
        assert_eq!(settings.work_dir(), Path::new("work/x"));
        assert_eq!(settings.code_hits(), Path::new("data/x/code_hits.csv"));

        let other = settings.with_input("next.XLSX".into()).with_work_dir("w".into());
        assert_eq!(other.input.format(), Format::Workbook);
        assert_eq!(other.workbook(), Path::new("w/x-mapping.xlsx"));
    }

    #[test]
    fn a_mistake_is_told() {
        let with = |input: &str, rest: &str| {
            refusal(&format!(
                r#"{{"supplier": "x", "input": {{"path": "a.csv", {input}}}, "countries": {rest}}}"#
            ))
        };
        let named = r#""columns": {"name": "n"}"#;
        assert!(with(r#""columns": {"lat": "n"}"#, r#"["TR"]"#).starts_with("missing field `name`"));
        assert!(with(r#""columns": {"name": "n", "stars": "s"}"#, r#"["TR"]"#).starts_with("unknown field `stars`"));
        assert!(with(r#""columns": {"name": -1}"#, r#"["TR"]"#).starts_with("a column is the text of its header"));
        assert!(with(named, r#"["TR"], "oops": 1"#).starts_with("unknown field `oops`"));
        assert!(with(named, "[]").starts_with("countries is empty"));
        assert!(with(named, r#"["TUR"]"#).starts_with(r#"countries has "TUR""#));
        assert!(with(named, r#"["TR"], "thresholds": {"review": 90}"#).starts_with("thresholds: review (90)"));
        assert!(with(r#""has_header": false, "columns": {"name": "n"}"#, r#"["TR"]"#).contains("needs a position"));
        assert!(with(r##""columns": {"name": "#"}"##, r#"["TR"]"#).starts_with("no column can be found by"));
    }

    #[test]
    fn a_column_is_found_by_its_header_or_a_part_of_it() {
        let header = ["Hotel ID", "Name", "Hotel Latitude", "LON.", "Hotel City"].map(str::to_owned);
        let find = |text: &str| Column::Header(text.to_owned()).find(&header);
        assert_eq!(find("hotel_id").unwrap(), 0);
        assert_eq!(find("lat").unwrap(), 2);
        assert_eq!(find("lon").unwrap(), 3);
        assert_eq!(Column::Position(7).find(&header).unwrap(), 7);
        assert!(
            find("hotel")
                .unwrap_err()
                .to_string()
                .starts_with("no column, or more than one")
        );
        assert!(find("star").is_err());
    }
}
