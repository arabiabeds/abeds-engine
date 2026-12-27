//! The workbook that all of it is for.
//!
//! ```text
//! Summary      how many hotels were found, and how sure that is
//! Mapping      a row for each hotel in the list: the result, and everything that has led to it
//! Candidates   what each hotel can be, so that whoever looks at one picks from a list and does not have to search
//! Method       what ran, and with which settings. The file outlives the run, and nobody can defend a number without it
//! ```
//!
//! A hotel is named by our own id, and `final_members` lists the codes that the suppliers have for it.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;

use abeds_db::{Error, Result};
use rust_xlsxwriter::{Format, Workbook, Worksheet, XlsxError};
use serde::Serialize;

use super::decision::{Decided, Decision};
use super::settings::Thresholds;
use super::shortlist::Choice;
use super::web::Finding;
use super::{Stats, Word};

enum Cell {
    Nothing,
    Text(String),
    Number(f64),
}

/// The header of a column, its width, and what a row says in it.
type Column<Row> = (&'static str, f64, fn(&Row) -> Cell);

/// A row of the sheets that have no columns of their own.
type Line = [Cell; 3];

pub(super) fn write(file: &Path, decided: &[Decided], thresholds: &Thresholds, stats: &Stats) -> Result<()> {
    let write = || {
        let mut workbook = Workbook::new();
        let summary = workbook.add_worksheet().set_name("Summary")?;
        lines(
            summary,
            [("metric", 42.0), ("count", 12.0), ("share", 10.0)],
            summary_of(decided, thresholds),
        )?;
        mapping(workbook.add_worksheet().set_name("Mapping")?, decided)?;
        candidates(workbook.add_worksheet().set_name("Candidates")?, decided)?;
        let method = workbook.add_worksheet().set_name("Method")?;
        lines(
            method,
            [("stage", 26.0), ("what ran", 46.0), ("detail", 62.0)],
            method_of(thresholds, stats),
        )?;
        workbook.save(file)
    };
    write().map_err(|error: XlsxError| Error::msg(format!("{}: {error}", file.display())))
}

fn mapping(sheet: &mut Worksheet, decided: &[Decided]) -> Result<(), XlsxError> {
    fn of(choice: &Option<Choice>, value: fn(&Choice) -> Cell) -> Cell {
        choice.as_ref().map_or(Cell::Nothing, value)
    }
    fn found(row: &Decided, value: fn(&Finding) -> &Option<String>) -> Cell {
        row.web.as_ref().and_then(|finding| value(finding).clone()).into()
    }
    let columns: [Column<&Decided>; 30] = [
        ("external_id", 13.0, |row| (&row.matched.listed.external_id).into()),
        ("supplier_name", 38.0, |row| (&row.matched.listed.name).into()),
        ("lat", 11.0, |row| row.matched.listed.lat.into()),
        ("lon", 11.0, |row| row.matched.listed.lon.into()),
        ("anchor", 15.0, |row| Cell::word(row.matched.listed.anchor)),
        ("algo_hotel_id", 15.0, |row| of(&row.decision.algo, hotel_id)),
        ("algo_name", 34.0, |row| of(&row.decision.algo, hotel_name)),
        ("algo_city", 16.0, |row| {
            of(&row.decision.algo, |algo| (&algo.hotel.city).into())
        }),
        ("algo_type", 12.0, |row| {
            of(&row.decision.algo, |algo| (&algo.hotel.category).into())
        }),
        ("algo_distance_m", 12.0, |row| {
            of(&row.decision.algo, |algo| algo.distance_m.into())
        }),
        ("algo_name_score", 12.0, |row| {
            of(&row.decision.algo, |algo| algo.name_score.into())
        }),
        ("algo_confidence", 12.0, |row| row.decision.algo_confidence.into()),
        ("llm_hotel_id", 15.0, |row| of(&row.decision.llm, hotel_id)),
        ("llm_name", 34.0, |row| of(&row.decision.llm, hotel_name)),
        ("llm_confidence", 12.0, |row| row.decision.llm_confidence.into()),
        ("llm_reason", 44.0, |row| (&row.decision.llm_reason).into()),
        ("final_hotel_id", 15.0, |row| of(&row.decision.chosen, hotel_id)),
        ("final_name", 34.0, |row| of(&row.decision.chosen, hotel_name)),
        ("final_members", 36.0, |row| of(&row.decision.chosen, members)),
        ("final_confidence", 12.0, |row| row.decision.confidence.into()),
        ("agreement", 13.0, |row| Cell::word(row.decision.agreement)),
        ("verdict", 12.0, |row| Cell::word(row.decision.verdict)),
        ("enrichment", 26.0, |row| row.decision.enrichment.join("; ").into()),
        ("notes", 34.0, |row| row.decision.notes.join("; ").into()),
        ("web_verdict", 12.0, |row| {
            row.web.as_ref().map(|finding| Cell::word(finding.verdict)).into()
        }),
        ("web_phone", 14.0, |row| found(row, |finding| &finding.phone)),
        ("web_district", 16.0, |row| found(row, |finding| &finding.district)),
        ("web_address", 38.0, |row| found(row, |finding| &finding.address)),
        ("web_source", 40.0, |row| found(row, |finding| &finding.source)),
        ("web_note", 44.0, |row| found(row, |finding| &finding.note)),
    ];
    table(sheet, &columns, decided.iter())
}

/// One of the hotels that a hotel in the list can be.
struct Candidate<'a> {
    of: &'a Decided,
    rank: usize,
    choice: &'a Choice,
}

fn candidates(sheet: &mut Worksheet, decided: &[Decided]) -> Result<(), XlsxError> {
    let columns: [Column<Candidate<'_>>; 15] = [
        ("external_id", 13.0, |row| (&row.of.matched.listed.external_id).into()),
        ("supplier_name", 34.0, |row| (&row.of.matched.listed.name).into()),
        ("rank", 6.0, |row| Cell::count(row.rank)),
        ("hotel_id", 15.0, |row| hotel_id(row.choice)),
        ("hotel_name", 36.0, |row| hotel_name(row.choice)),
        ("members", 36.0, |row| members(row.choice)),
        ("city", 18.0, |row| (&row.choice.hotel.city).into()),
        ("country", 8.0, |row| (&row.choice.hotel.country_code).into()),
        ("type", 12.0, |row| (&row.choice.hotel.category).into()),
        ("distance_m", 11.0, |row| row.choice.distance_m.into()),
        ("name_score", 11.0, |row| row.choice.name_score.into()),
        ("algo_score", 11.0, |row| row.choice.score.into()),
        ("signals", 30.0, |row| row.choice.signals.join(",").into()),
        ("phone_match", 12.0, |row| {
            row.choice.has_number.then(|| Cell::from("exact")).into()
        }),
        ("picked_by", 10.0, picked_by),
    ];
    let rows = decided.iter().flat_map(|of| {
        let choices = of.matched.choices.iter().zip(1..);
        choices.map(move |(choice, rank)| Candidate { of, rank, choice })
    });
    table(sheet, &columns, rows)
}

fn hotel_id(choice: &Choice) -> Cell {
    (&choice.hotel.hotel_id).into()
}

fn hotel_name(choice: &Choice) -> Cell {
    (&choice.hotel.name).into()
}

fn members(choice: &Choice) -> Cell {
    choice.hotel.members.join("; ").into()
}

fn picked_by(row: &Candidate<'_>) -> Cell {
    let Decision { algo, llm, .. } = &row.of.decision;
    let has_picked = |by: &Option<Choice>| {
        by.as_ref()
            .is_some_and(|by| by.hotel.hotel_id == row.choice.hotel.hotel_id)
    };
    let who = [("algo", algo), ("llm", llm)]
        .into_iter()
        .filter(|(_, by)| has_picked(by));
    Vec::from_iter(who.map(|(who, _)| who)).join("+").into()
}

fn summary_of(decided: &[Decided], thresholds: &Thresholds) -> Vec<Line> {
    let share = |count: usize| {
        let share = 100.0 * count as f64 / decided.len() as f64;
        (!decided.is_empty()).then(|| Cell::from(format!("{share:.1}%"))).into()
    };
    let found = decided.iter().filter(|row| row.decision.chosen.is_some()).count();
    let mut lines = vec![
        ["supplier rows".into(), Cell::count(decided.len()), Cell::Nothing],
        ["matched (a final hotel id)".into(), Cell::count(found), share(found)],
    ];
    let mut levels = [95, 90, 85, thresholds.accept, thresholds.review].to_vec();
    levels.sort_unstable_by_key(|level| Reverse(*level));
    levels.dedup();
    for level in levels {
        let count = decided.iter().filter(|row| row.decision.confidence >= level).count();
        lines.push([
            format!("confidence >= {level}").into(),
            Cell::count(count),
            share(count),
        ]);
    }
    lines.push(blank());
    let verdicts = decided.iter().map(|row| Word(row.decision.verdict).to_string());
    lines.extend(
        by_count(verdicts).map(|(word, count)| [format!("verdict: {word}").into(), Cell::count(count), share(count)]),
    );
    lines.push(blank());
    let agreements = decided.iter().map(|row| Word(row.decision.agreement).to_string());
    lines.extend(
        by_count(agreements)
            .map(|(word, count)| [format!("agreement: {word}").into(), Cell::count(count), share(count)]),
    );
    let findings = decided
        .iter()
        .filter_map(|row| Some(Word(row.web.as_ref()?.verdict).to_string()));
    let mut findings = by_count(findings).peekable();
    if findings.peek().is_some() {
        lines.push(blank());
        lines.extend(findings.map(|(word, count)| {
            [
                format!("web evidence: {word}").into(),
                Cell::count(count),
                Cell::Nothing,
            ]
        }));
    }
    lines
}

/// How often each word is there, the most frequent one first.
fn by_count(words: impl Iterator<Item = String>) -> impl Iterator<Item = (String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    words.for_each(|word| *counts.entry(word).or_default() += 1);
    let mut counts = Vec::from_iter(counts);
    counts.sort_by_key(|(_, count)| Reverse(*count));
    counts.into_iter()
}

fn method_of(thresholds: &Thresholds, stats: &Stats) -> Vec<Line> {
    let ran = stats.stages.iter();
    let mut lines =
        Vec::from_iter(ran.map(|note| [Cell::word(note.stage), (&note.what).into(), (&note.detail).into()]));
    lines.push(blank());
    lines.push(["threshold".into(), "value".into(), "meaning".into()]);
    for (name, value, meaning) in [
        (
            "algo_min",
            thresholds.algo_min,
            "below this the algorithm's best is not offered as a pick",
        ),
        ("accept", thresholds.accept, "auto_accept at or above"),
        ("review", thresholds.review, "review band floor; below is no_match"),
        (
            "web_review_ceiling",
            thresholds.web_review_ceiling,
            "rows at or above this are not sent to web arbitration",
        ),
    ] {
        lines.push([name.into(), value.into(), meaning.into()]);
    }
    lines.push(blank());
    lines.push([
        "identifier".into(),
        "hotel_id".into(),
        "our canonical hotel id (own_portal.hotels); final_members lists each supplier's own code".into(),
    ]);
    lines.push([
        "confidence".into(),
        "calibration".into(),
        "how much two or three agreeing layers are worth: an ordering, not a measured hit rate".into(),
    ]);
    if stats.code_namespaces.is_empty() {
        return lines;
    }
    lines.push(blank());
    let header = [
        "supplier code namespace",
        "hits / within radius / accepted",
        "mean deviation (m)",
    ];
    lines.push(header.map(Cell::from));
    for of in &stats.code_namespaces {
        let counts = format!("{} / {} / {}", of.hits, of.within_radius, of.accepted);
        lines.push([(&of.namespace).into(), counts.into(), of.mean_deviation_m.into()]);
    }
    let warning = "A namespace with many hits and a huge mean deviation is numeric coincidence, not identity.";
    lines.push([Cell::Nothing, Cell::Nothing, warning.into()]);
    lines
}

fn blank() -> Line {
    [Cell::Nothing, Cell::Nothing, Cell::Nothing]
}

fn table<Row>(
    sheet: &mut Worksheet,
    columns: &[Column<Row>],
    rows: impl Iterator<Item = Row>,
) -> Result<(), XlsxError> {
    header(sheet, columns.iter().map(|(name, width, _)| (*name, *width)))?;
    sheet.set_freeze_panes(1, 0)?;
    for (at, row) in (1..).zip(rows) {
        write_row(sheet, at, columns.iter().map(|(_, _, value)| value(&row)))?;
    }
    Ok(())
}

fn lines(sheet: &mut Worksheet, columns: [(&str, f64); 3], lines: Vec<Line>) -> Result<(), XlsxError> {
    header(sheet, columns.into_iter())?;
    (1..)
        .zip(lines)
        .try_for_each(|(at, line)| write_row(sheet, at, line.into_iter()))
}

fn header<'a>(sheet: &mut Worksheet, columns: impl Iterator<Item = (&'a str, f64)>) -> Result<(), XlsxError> {
    let bold = Format::new().set_bold();
    for (at, (name, width)) in (0..).zip(columns) {
        sheet.write_string_with_format(0, at, name, &bold)?;
        sheet.set_column_width(at, width)?;
    }
    Ok(())
}

fn write_row(sheet: &mut Worksheet, row: u32, cells: impl Iterator<Item = Cell>) -> Result<(), XlsxError> {
    for (at, cell) in (0..).zip(cells) {
        match cell {
            Cell::Nothing => {}
            Cell::Text(text) => drop(sheet.write_string(row, at, text)?),
            Cell::Number(number) => drop(sheet.write_number(row, at, number)?),
        }
    }
    Ok(())
}

impl Cell {
    fn word(value: impl Serialize) -> Self {
        Self::Text(Word(value).to_string())
    }

    fn count(count: usize) -> Self {
        Self::Number(count as f64)
    }
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<&String> for Cell {
    fn from(text: &String) -> Self {
        Self::Text(text.clone())
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<f64> for Cell {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<u8> for Cell {
    fn from(number: u8) -> Self {
        Self::Number(number.into())
    }
}

impl From<i64> for Cell {
    fn from(number: i64) -> Self {
        Self::Number(number as f64)
    }
}

impl<T: Into<Self>> From<Option<T>> for Cell {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Nothing, Into::into)
    }
}
