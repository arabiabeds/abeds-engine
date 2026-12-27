//! Finds the hotels of a supplier's list among ours, and makes a workbook of the result.
//!
//! A supplier that we do not sell yet sends a file with its hotels. This job says which of ours each of them is, so that
//! somebody can judge the offer, or start to sell it with the mapping done. It changes nothing in the database.
//!
//! ```text
//! normalize   the list, with a position for each hotel        00_normalized.json   file, positions
//! codes       ids that lead to one of our hotels              01_codes.json        codes
//! enrich      what the open map knows about each              02_enrichment.json   places
//! match       the hotels that each can be, with a score       03_candidates.json   shortlist
//! arbitrate   questions for a second opinion                  arbitration/         arbitration
//! combine     both opinions in one decision                   05_decided.json      decision
//! web         questions about what is not settled             web/                 web
//! finalize    the decisions with what the web says            07_final.json        web
//! ```
//!
//! Each step reads the files of those before it, so one can run again alone: agents answer the questions of two of them,
//! which takes hours. No answer is a state like any other. Without any the workbook holds what the algorithm alone thinks.
//!
//! What is special about a supplier is in its [`Settings`]. How a run goes is told in `scripts/hotel-list/README.md`.

mod arbitration;
mod codes;
mod decision;
mod file;
mod grid;
mod market;
mod packets;
mod places;
mod positions;
mod settings;
mod shortlist;
mod web;
mod workbook;

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use abeds_db::{Error, Result, open_places};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use self::arbitration::Answer;
use self::codes::Namespace;
use self::decision::Decided;
use self::file::Listed;
use self::market::Market;
use self::shortlist::Matched;
use self::web::Finding;

pub use settings::Settings;

const NORMALIZED: &str = "00_normalized.json";
const CODES: &str = "01_codes.json";
const ENRICHMENT: &str = "02_enrichment.json";
const CANDIDATES: &str = "03_candidates.json";
const DECIDED: &str = "05_decided.json";
const FINAL: &str = "07_final.json";
const STATS: &str = "stats.json";

/// The steps, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Normalize,
    Codes,
    Enrich,
    Match,
    Arbitrate,
    Combine,
    Web,
    Finalize,
}

/// What a step has done.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub stage: Stage,
    pub what: String,
    pub detail: String,
}

/// What the workbook says about how it was made.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Stats {
    stages: Vec<Note>,
    code_namespaces: Vec<Namespace>,
}

/// A value as the word that it is in the files.
struct Word<T>(T);

/// The hotel list of a supplier, and the folder with what the steps have made of it.
pub struct HotelList {
    settings: Settings,
    folder: PathBuf,
    market: OnceCell<Market>,
}

impl HotelList {
    pub fn new(settings: Settings) -> Result<Self> {
        let folder = settings.work_dir();
        fs::create_dir_all(&folder)?;
        Ok(Self {
            settings,
            folder,
            market: OnceCell::new(),
        })
    }

    /// Runs one step. Only the first four need the database.
    pub async fn run(&self, stage: Stage) -> Result<Note> {
        match stage {
            Stage::Normalize => self.normalize().await,
            Stage::Codes => self.codes().await,
            Stage::Enrich => self.enrich().await,
            Stage::Match => self.shortlist().await,
            Stage::Arbitrate => self.arbitrate(),
            Stage::Combine => self.combine(),
            Stage::Web => self.web(),
            Stage::Finalize => self.finalize(),
        }
    }

    async fn normalize(&self) -> Result<Note> {
        let mut listed = file::read(&self.settings.input)?;
        positions::anchor(&mut listed, self.market().await?);
        self.write(NORMALIZED, &listed)?;
        let what = format!("{} supplier rows parsed and anchored", listed.len());
        self.note(Stage::Normalize, what, counts(listed.iter().map(|hotel| hotel.anchor)))
    }

    async fn codes(&self) -> Result<Note> {
        let listed: Vec<Listed> = self.need(NORMALIZED)?;
        let Settings {
            code_namespaces: namespaces,
            code_verify_radius_m: radius,
            ..
        } = &self.settings;
        let file = self.settings.code_hits();
        let hits = if namespaces.is_empty() {
            Default::default()
        } else {
            codes::read(&file)?
        };
        let mut stats = self.stats()?;
        let mut known = BTreeMap::new();
        stats.code_namespaces.clear();
        if !hits.is_empty() {
            (known, stats.code_namespaces) = codes::verify(&listed, &hits, self.market().await?, &self.settings);
        }
        self.write(CODES, &known)?;
        self.write(STATS, &stats)?;
        let (what, detail) = if namespaces.is_empty() {
            ("skipped".to_owned(), "no code_namespaces in the settings".to_owned())
        } else if hits.is_empty() {
            ("no hits".to_owned(), format!("{} is missing or empty", file.display()))
        } else {
            let what = format!("{} rows matched by verified supplier code", known.len());
            (
                what,
                format!(
                    "within {radius} m of the supplier's position; namespaces {}",
                    namespaces.join(", ")
                ),
            )
        };
        self.note(Stage::Codes, what, detail)
    }

    async fn enrich(&self) -> Result<Note> {
        let listed: Vec<Listed> = self.need(NORMALIZED)?;
        let countries = &self.settings.countries;
        let places = open_places::in_countries(countries).await?;
        let described = places::describe(&listed, &places, self.market().await?);
        self.write(ENRICHMENT, &described)?;
        let (what, detail) = if places.is_empty() {
            let missing = format!(
                "no places of the open map in {}: evidence:import-places reads them",
                countries.join(", ")
            );
            ("skipped".to_owned(), missing)
        } else {
            let with_a_number = described.values().filter(|place| !place.phones.is_empty()).count();
            (
                format!(
                    "{} of {} supplier rows found on the open map",
                    described.len(),
                    listed.len()
                ),
                format!("{} places there; {with_a_number} rows got a phone number", places.len()),
            )
        };
        self.note(Stage::Enrich, what, detail)
    }

    async fn shortlist(&self) -> Result<Note> {
        let listed = self.need(NORMALIZED)?;
        let described = self.read(ENRICHMENT)?.unwrap_or_default();
        let known = self.read(CODES)?.unwrap_or_default();
        let (matched, tally) = shortlist::match_hotels(listed, &described, known, self.market().await?);
        self.write(CANDIDATES, &matched)?;
        let best = tally.best.iter().map(|(level, count)| format!("{count} from {level}"));
        let detail = format!(
            "best score: {}; {} by their name on the open map; {} choices have its phone number",
            Vec::from_iter(best).join(", "),
            tally.aliases,
            tally.numbers,
        );
        self.note(
            Stage::Match,
            format!("{} rows shortlisted and scored", matched.len()),
            detail,
        )
    }

    fn arbitrate(&self) -> Result<Note> {
        let matched: Vec<Matched> = self.need(CANDIDATES)?;
        let answers: BTreeMap<String, Answer> = arbitration::PACKETS.answers(&self.folder)?;
        let questions = arbitration::questions(&matched, &answers);
        let packets = arbitration::PACKETS.write(&self.folder, &questions)?;
        let what = format!("{} rows in {packets} packets for a second opinion", questions.len());
        let detail = format!(
            "{} answers so far; a packet never carries the algorithm's score",
            answers.len()
        );
        self.note(Stage::Arbitrate, what, detail)
    }

    fn combine(&self) -> Result<Note> {
        let matched: Vec<Matched> = self.need(CANDIDATES)?;
        let described: BTreeMap<String, places::Described> = self.read(ENRICHMENT)?.unwrap_or_default();
        let answers: BTreeMap<String, Answer> = arbitration::PACKETS.answers(&self.folder)?;
        let thresholds = &self.settings.thresholds;
        let decided = matched.into_iter().map(|matched| {
            let id = &matched.listed.external_id;
            Decided {
                decision: decision::decide(&matched, answers.get(id), described.get(id), thresholds),
                web: None,
                matched,
            }
        });
        let decided = Vec::from_iter(decided);
        self.write(DECIDED, &decided)?;
        let settings::Thresholds {
            algo_min,
            accept,
            review,
            ..
        } = thresholds;
        let detail = format!(
            "algo_min={algo_min} accept={accept} review={review}; {} second opinions",
            answers.len()
        );
        let note = self.note(Stage::Combine, found(&decided), detail)?;
        self.write_workbook(Stage::Combine, &decided)?;
        Ok(note)
    }

    fn web(&self) -> Result<Note> {
        let decided: Vec<Decided> = self.need(DECIDED)?;
        let findings: BTreeMap<String, Finding> = web::PACKETS.answers(&self.folder)?;
        let ceiling = self.settings.thresholds.web_review_ceiling;
        let questions = web::questions(&decided, &findings, ceiling);
        let packets = web::PACKETS.write(&self.folder, &questions)?;
        let what = format!("{} uncertain rows in {packets} packets for the web", questions.len());
        let detail = format!(
            "{} answers so far; only rows below confidence {ceiling}, conflicts first",
            findings.len()
        );
        self.note(Stage::Web, what, detail)
    }

    fn finalize(&self) -> Result<Note> {
        let mut decided: Vec<Decided> = self.need(DECIDED)?;
        let findings = web::PACKETS.answers(&self.folder)?;
        let unused = web::apply(&mut decided, &findings, self.settings.thresholds.accept);
        self.write(FINAL, &decided)?;
        let used = counts(decided.iter().filter_map(|hotel| Some(hotel.web.as_ref()?.verdict)));
        let detail = match (used.as_str(), unused) {
            ("", 0) => "nothing from the web yet".to_owned(),
            (_, 0) => format!("web evidence: {used}"),
            _ => format!("web evidence: {used}; {unused} about a hotel that the row no longer has"),
        };
        let note = self.note(Stage::Finalize, found(&decided), detail)?;
        self.write_workbook(Stage::Finalize, &decided)?;
        Ok(note)
    }

    /// Our hotels in the countries of the supplier. They are read once, by the first step that needs them.
    async fn market(&self) -> Result<&Market> {
        self.market
            .get_or_try_init(|| Market::read(&self.settings.countries))
            .await
    }

    /// The steps after this one may have run before, but what they did is not in these decisions.
    fn write_workbook(&self, stage: Stage, decided: &[Decided]) -> Result<()> {
        let mut stats = self.stats()?;
        stats.stages.retain(|note| note.stage <= stage);
        workbook::write(&self.settings.workbook(), decided, &self.settings.thresholds, &stats)
    }

    /// Keeps what a step has done for the workbook, in the place of what it had done before.
    fn note(&self, stage: Stage, what: String, detail: String) -> Result<Note> {
        let note = Note { stage, what, detail };
        let mut stats = self.stats()?;
        stats.stages.retain(|other| other.stage != stage);
        stats.stages.push(note.clone());
        stats.stages.sort_by_key(|note| note.stage);
        self.write(STATS, &stats)?;
        Ok(note)
    }

    fn stats(&self) -> Result<Stats> {
        Ok(self.read(STATS)?.unwrap_or_default())
    }

    fn write(&self, name: &str, value: &impl Serialize) -> Result<()> {
        Ok(fs::write(self.folder.join(name), serde_json::to_vec(value)?)?)
    }

    /// `None` when no step has written the file yet.
    fn read<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let file = self.folder.join(name);
        let text = match fs::read(&file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        let value = serde_json::from_slice(&text);
        value.map_err(|error| Error::msg(format!("{}: {error}", file.display())))
    }

    fn need<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        let missing = || Error::msg(format!("{name} is not there yet: run the steps before this one first"));
        self.read(name)?.ok_or_else(missing)
    }
}

fn found(decided: &[Decided]) -> String {
    let found = decided.iter().filter(|hotel| hotel.decision.chosen.is_some()).count();
    format!("{found} of {} rows carry a final hotel id", decided.len())
}

/// How often each value is there, such as `agree=3, conflict=1`.
fn counts(values: impl Iterator<Item = impl Serialize>) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    values.for_each(|value| *counts.entry(Word(value).to_string()).or_default() += 1);
    let counts = counts.iter().map(|(word, count)| format!("{word}={count}"));
    Vec::from_iter(counts).join(", ")
}

impl Stage {
    pub const ALL: [Self; 8] = [
        Self::Normalize,
        Self::Codes,
        Self::Enrich,
        Self::Match,
        Self::Arbitrate,
        Self::Combine,
        Self::Web,
        Self::Finalize,
    ];
}

impl std::str::FromStr for Stage {
    type Err = String;

    fn from_str(word: &str) -> std::result::Result<Self, String> {
        serde_json::from_value(word.into()).map_err(|error| error.to_string())
    }
}

impl Display for Note {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {} ({})", Word(self.stage), self.what, self.detail)
    }
}

impl<T: Serialize> Display for Word<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.serialize(formatter)
    }
}
