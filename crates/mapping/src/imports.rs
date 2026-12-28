//! Pairs that somebody has decided in a spreadsheet, uploaded as one list.
//!
//! ```text
//! upload     every line is checked and nothing is merged; the operator reads what would happen
//! commit     the lines that can be merged are, all of them or none
//! roll back  the list is marked; a merge cannot be undone as a whole
//! ```
//!
//! A line names both sides by the suppliers' own codes, and a room by the code of its hotel as well, because a supplier
//! gives rooms of many hotels the same code.

use std::collections::HashSet;

use abeds_db::Result;
use abeds_db::canonical_merges::{self, Entity};
use abeds_db::mapping_imports::{self, COMMITTED, Holder, Import, Line, ROLLED_BACK, Side, UPLOADED};
use abeds_foundation::error::{ApiError, Code};
use laravel::db::{self, Transaction};
use serde::Serialize;

use crate::csv::{self, Record};
use crate::decisions::why_not;
use crate::{invalid, no_such, refused};

const COLUMNS: [&str; 9] = [
    "entity_type",
    "supplier_a",
    "code_a",
    "supplier_b",
    "code_b",
    "hotel_code_a",
    "hotel_code_b",
    "action",
    "note",
];
/// How many characters the table keeps of a supplier and of a code.
const LONGEST_SUPPLIER: usize = 32;
const LONGEST_CODE: usize = 128;
/// The only thing a line can ask for.
const LINK: &str = "link";
/// Every line is a merge of its own, and all of them wait for the last one.
const MOST_LINES: usize = 1_000;

/// What would become of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Ok,
    AlreadyLinked,
    /// Both sides have several members already. A mistake would be a large one, so this has to be asked for.
    Conflict,
    NotFoundA,
    NotFoundB,
    Duplicate,
}

impl Verdict {
    fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::AlreadyLinked => "already_linked",
            Self::Conflict => "conflict",
            Self::NotFoundA => "not_found_a",
            Self::NotFoundB => "not_found_b",
            Self::Duplicate => "duplicate_in_file",
        }
    }
}

/// A list that was checked and stored.
#[derive(Debug, Serialize)]
pub struct Upload {
    import_id: i64,
    filename: String,
    uploaded_by: String,
    status: &'static str,
    force: bool,
    total_rows: usize,
    summary: Summary,
    rows: Vec<CheckedLine>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct Summary {
    total: usize,
    ok: usize,
    already_linked: usize,
    conflict: usize,
    not_found: usize,
    duplicate: usize,
}

#[derive(Debug, Serialize)]
struct CheckedLine {
    line_no: i32,
    entity_type: String,
    side_a: String,
    side_b: String,
    action: String,
    verdict: String,
    detail: String,
}

#[derive(Debug, Serialize)]
pub struct Commit {
    import_id: i64,
    status: &'static str,
    committed_by: String,
    force: bool,
    applied_merges: i32,
    total_rows: i32,
}

#[derive(Debug, Serialize)]
pub struct Rollback {
    import_id: i64,
    status: &'static str,
    rolled_back_by: String,
    /// Always none, for whoever reads the numbers and not the message.
    merges_undone: i32,
    message: &'static str,
}

/// An empty list to fill in.
pub fn template() -> String {
    COLUMNS.join(",") + "\n"
}

/// Checks a list and stores it with what was found. `force` asks for the merges of [`Verdict::Conflict`], too.
pub async fn upload(filename: &str, csv: &str, force: bool, by: &str) -> Result<Upload> {
    if csv.trim().is_empty() {
        return Err(invalid("csv", "csv is required and must be the spreadsheet's contents"));
    }
    let mut lines = read(csv).map_err(|reason| invalid("csv", reason))?;
    if lines.is_empty() {
        let message = "the spreadsheet has a valid header but no data rows";
        return Err(invalid("csv", message));
    }
    if lines.len() > MOST_LINES {
        let message = "this import has more rows than one upload may carry; split the file and upload it in parts";
        return Err(invalid("csv", message));
    }
    let summary = check(&mut lines).await?;
    let filename = match filename.trim() {
        "" => "upload.csv",
        filename => filename,
    };
    Ok(Upload {
        import_id: mapping_imports::create(filename, by, force, &lines).await?,
        filename: filename.to_owned(),
        uploaded_by: by.to_owned(),
        status: UPLOADED,
        force,
        total_rows: lines.len(),
        summary,
        rows: lines.into_iter().map(CheckedLine::of).collect(),
    })
}

/// Merges what the operator has read about, on behalf of `by`. `force` replaces what the upload said about it.
///
/// The lines go by what the upload found, and not by what a new check would say: nothing may be merged that nobody has
/// read.
pub async fn commit(id: i64, force: Option<bool>, by: &str) -> Result<Commit> {
    db::transaction(async |tx| {
        let import = lock(tx, id).await?;
        if import.status != UPLOADED {
            let status = import.status;
            let message = format!("this import has already been {status} and cannot be committed again");
            return Err(refused(ApiError::invalid(message)));
        }
        let force = force.unwrap_or(import.force);
        let mut merges = 0;
        for line in mapping_imports::lines(id).await? {
            let is_wanted = line.verdict == Verdict::Ok.name() || (force && line.verdict == Verdict::Conflict.name());
            if is_wanted && merge(tx, &line, by).await? {
                merges += 1;
            }
        }
        mapping_imports::commit(tx, id, merges).await?;
        Ok(Commit {
            import_id: id,
            status: COMMITTED,
            committed_by: by.to_owned(),
            force,
            applied_merges: merges,
            total_rows: import.total_rows,
        })
    })
    .await
}

/// Marks a list as one that was a mistake.
pub async fn roll_back(id: i64, by: &str) -> Result<Rollback> {
    db::transaction(async |tx| {
        if lock(tx, id).await?.status == ROLLED_BACK {
            let message = "this import has already been rolled back";
            return Err(refused(ApiError::invalid(message)));
        }
        mapping_imports::roll_back(tx, id).await?;
        Ok(Rollback {
            import_id: id,
            status: ROLLED_BACK,
            rolled_back_by: by.to_owned(),
            merges_undone: 0,
            message: "The import is marked rolled back. Merges already applied are NOT reversed: a merge deletes the \
                      absorbed canonical id and the previous membership is not recorded. Undo one by deciding which \
                      properties should form which canonical hotel and applying that as a new import.",
        })
    })
    .await
}

async fn lock(tx: &mut Transaction<'_>, id: i64) -> Result<Import> {
    let import = mapping_imports::lock(tx, id).await?;
    import.ok_or_else(|| no_such("mapping import"))
}

/// Merges the two sides of a line and says whether there was something to merge. A line before it can have done that, or
/// can have put one of the two into a third row, so both are looked up again.
async fn merge(tx: &mut Transaction<'_>, line: &Line, by: &str) -> Result<bool> {
    let sides = sides(line)?;
    let entity = sides[0].entity;
    let refuse = |(code, reason): (Code, &str)| {
        let message = format!("line {}: {reason}; nothing was applied", line.line_no);
        refused(ApiError::new(code, message))
    };
    let holders = mapping_imports::holders(&sides).await?;
    let [Some(a), Some(b)] = holders.as_slice() else {
        let reason = "one of the two is not there any more; upload the list again";
        return Err(refuse((Code::Conflict, reason)));
    };
    if a.id == b.id {
        return Ok(false);
    }
    let merge = canonical_merges::merge(tx, entity, &a.id, &b.id, by).await?;
    merge.map_err(|refusal| refuse(why_not(entity, refusal)))?;
    Ok(true)
}

/// Writes down for every line what would become of it.
async fn check(lines: &mut [Line]) -> Result<Summary> {
    let sides = lines.iter().map(sides).collect::<Result<Vec<_>>>()?;
    let holders = mapping_imports::holders(sides.as_flattened()).await?;
    let mut seen = HashSet::new();
    let found = sides.iter().zip(holders.chunks(2)).map(|(sides, holders)| {
        let mut pair = *sides;
        pair.sort_unstable();
        if seen.insert(pair) {
            verdict(sides, holders)
        } else {
            let [a, b] = sides.map(shown);
            let detail = format!("pair {a} and {b} appears more than once in the import");
            (Verdict::Duplicate, detail)
        }
    });
    let found: Vec<(Verdict, String)> = found.collect();

    let mut summary = Summary {
        total: lines.len(),
        ..Summary::default()
    };
    for (line, (verdict, detail)) in lines.iter_mut().zip(found) {
        *match verdict {
            Verdict::Ok => &mut summary.ok,
            Verdict::AlreadyLinked => &mut summary.already_linked,
            Verdict::Conflict => &mut summary.conflict,
            Verdict::NotFoundA | Verdict::NotFoundB => &mut summary.not_found,
            Verdict::Duplicate => &mut summary.duplicate,
        } += 1;
        line.verdict = verdict.name().to_owned();
        line.detail = detail;
    }
    Ok(summary)
}

fn verdict([a, b]: &[Side<'_>; 2], holders: &[Option<Holder>]) -> (Verdict, String) {
    let not_found = |side: &Side| {
        let text = format!("supplier entity not found: {} {}", side.supplier, side.code);
        text.trim_end().to_owned()
    };
    match holders {
        [None, _] => (Verdict::NotFoundA, not_found(a)),
        [_, None] => (Verdict::NotFoundB, not_found(b)),
        [Some(a), Some(b)] if a.id == b.id => (
            Verdict::AlreadyLinked,
            format!("already linked under canonical entity {}", a.id),
        ),
        [Some(a), Some(b)] if a.members > 1 && b.members > 1 => (
            Verdict::Conflict,
            format!(
                "both sides belong to multi-member groups ({} has {}, {} has {}); requires force flag",
                a.id, a.members, b.id, b.members
            ),
        ),
        [Some(a), Some(b)] => (Verdict::Ok, format!("ready to merge {} with {}", a.id, b.id)),
        _ => unreachable!("every line has two sides"),
    }
}

/// The lines of a file, or what is wrong with it.
fn read(csv: &str) -> Result<Vec<Line>, String> {
    let records = csv::records(csv).map_err(|mistake| format!("read spreadsheet: {mistake}"))?;
    // A spreadsheet likes to end with lines that hold nothing but their commas.
    let has_value = |record: &Record| record.values.iter().any(|value| !value.trim().is_empty());
    let mut records = records.into_iter().filter(has_value);
    let header = records.next().ok_or("spreadsheet is empty")?;
    let (expected, got) = (COLUMNS.len(), header.values.len());
    if got < expected {
        return Err(format!("missing columns in header: expected {expected}, got {got}"));
    }
    for (at, (expected, got)) in COLUMNS.iter().zip(&header.values).enumerate() {
        let got = got.trim().to_lowercase();
        if got != *expected {
            let column = at + 1;
            return Err(format!(
                "invalid header column {column}: expected {expected:?}, got {got:?}"
            ));
        }
    }
    records.map(|record| read_line(&record)).collect()
}

fn read_line(record: &Record) -> Result<Line, String> {
    let at = record.line;
    let value = |column: usize| record.values.get(column).map_or("", |value| value.trim());
    let entity_type = value(0).to_lowercase();
    let Some(entity) = entity(&entity_type) else {
        return Err(format!("line {at}: unknown entity_type {entity_type:?}"));
    };
    for (column, name) in COLUMNS.iter().enumerate().take(7) {
        let longest = if name.starts_with("supplier") {
            LONGEST_SUPPLIER
        } else {
            LONGEST_CODE
        };
        if value(column).chars().count() > longest {
            return Err(format!("line {at}: {name} must be at most {longest} characters"));
        }
    }
    if entity == Entity::Room && (value(5).is_empty() || value(6).is_empty()) {
        return Err(format!(
            "line {at}: room rows require both hotel_code_a and hotel_code_b"
        ));
    }
    let action = value(7).to_lowercase();
    if !["", LINK].contains(&action.as_str()) {
        return Err(format!(
            "line {at}: unknown action {action:?}; the only one is {LINK:?}"
        ));
    }
    Ok(Line {
        line_no: i32::try_from(at).map_err(|_| "the file has too many lines")?,
        entity_type,
        supplier_a: value(1).to_lowercase(),
        code_a: value(2).to_owned(),
        supplier_b: value(3).to_lowercase(),
        code_b: value(4).to_owned(),
        hotel_code_a: value(5).to_owned(),
        hotel_code_b: value(6).to_owned(),
        action: LINK.to_owned(),
        note: value(8).to_owned(),
        ..Line::default()
    })
}

/// A supplier calls its places regions, and so may a list.
fn entity(text: &str) -> Option<Entity> {
    if text == "region" {
        Some(Entity::Destination)
    } else {
        Entity::parse(text)
    }
}

fn sides(line: &Line) -> Result<[Side<'_>; 2]> {
    let entity = entity(&line.entity_type).ok_or_else(|| {
        let message = format!("line {}: unknown entity_type", line.line_no);
        refused(ApiError::invalid(message))
    })?;
    let sides = [
        (&line.supplier_a, &line.code_a, &line.hotel_code_a),
        (&line.supplier_b, &line.code_b, &line.hotel_code_b),
    ];
    Ok(sides.map(|(supplier, code, hotel_code)| Side {
        entity,
        supplier,
        code,
        hotel_code: if entity == Entity::Room { hotel_code } else { "" },
    }))
}

fn shown(side: Side<'_>) -> String {
    format!("{}:{}", side.supplier, side.code)
}

impl CheckedLine {
    fn of(line: Line) -> Self {
        Self {
            side_a: format!("{}:{}", line.supplier_a, line.code_a),
            side_b: format!("{}:{}", line.supplier_b, line.code_b),
            line_no: line.line_no,
            entity_type: line.entity_type,
            action: line.action,
            verdict: line.verdict,
            detail: line.detail,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(lines: &str) -> String {
        template() + lines
    }

    #[test]
    fn a_line_is_read_with_the_number_it_has_in_the_file() {
        let lines = read(&list(
            "\n,,,,,,,,\n Hotel ,Expedia, 1 ,IOL,2,,,,\"why,\nnot\"\nroom,a,1,b,2,h1,h2,LINK,\n",
        ))
        .unwrap();
        let first = Line {
            line_no: 4,
            entity_type: "hotel".into(),
            supplier_a: "expedia".into(),
            code_a: "1".into(),
            supplier_b: "iol".into(),
            code_b: "2".into(),
            action: "link".into(),
            note: "why,\nnot".into(),
            ..Line::default()
        };
        assert_eq!(lines[0], first);
        assert_eq!((lines[1].line_no, lines[1].hotel_code_b.as_str()), (6, "h2"));
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn a_mistake_in_a_file_is_named() {
        let long = "x".repeat(33);
        for (file, reason) in [
            (" , ,".to_owned(), "spreadsheet is empty".to_owned()),
            (
                "a,b".to_owned(),
                "missing columns in header: expected 9, got 2".to_owned(),
            ),
            (
                template().replace("code_a,s", "code,s"),
                "invalid header column 3: expected \"code_a\", got \"code\"".to_owned(),
            ),
            (
                list("hotel,\"a\"b"),
                "read spreadsheet: parse error on line 2, column 9: extraneous or missing \" in quoted-field"
                    .to_owned(),
            ),
            (list("villa"), "line 2: unknown entity_type \"villa\"".to_owned()),
            (
                list("room,a,1,b,2,h1"),
                "line 2: room rows require both hotel_code_a and hotel_code_b".to_owned(),
            ),
            (
                list("hotel,a,1,b,2,,,unlink"),
                "line 2: unknown action \"unlink\"; the only one is \"link\"".to_owned(),
            ),
            (
                list(&format!("hotel,a,1,b,2\nhotel,a,1,{long},2")),
                "line 3: supplier_b must be at most 32 characters".to_owned(),
            ),
        ] {
            assert_eq!(read(&file), Err(reason), "{file}");
        }
    }

    #[test]
    fn a_line_needs_two_different_rows_and_a_reason_for_two_groups() {
        let line = Line {
            entity_type: "region".into(),
            code_b: "2".into(),
            supplier_b: "b".into(),
            hotel_code_a: "ignored".into(),
            ..Line::default()
        };
        let sides = sides(&line).unwrap();
        assert_eq!((sides[0].entity, sides[0].hotel_code), (Entity::Destination, ""));
        let holder = |id: &str, members| {
            Some(Holder {
                id: id.to_owned(),
                members,
            })
        };
        let of = |a, b| verdict(&sides, &[a, b]);
        assert_eq!(of(None, None).0, Verdict::NotFoundA);
        assert_eq!(
            of(holder("D1", 1), None),
            (Verdict::NotFoundB, "supplier entity not found: b 2".to_owned())
        );
        assert_eq!(of(holder("D1", 2), holder("D1", 2)).0, Verdict::AlreadyLinked);
        assert_eq!(of(holder("D1", 2), holder("D2", 2)).0, Verdict::Conflict);
        assert_eq!(of(holder("D1", 2), holder("D2", 1)).0, Verdict::Ok);
    }
}
