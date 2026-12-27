//! What the Go service has decided and left behind, and what ours is compared with.

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};

use abeds_mapping::Purpose;
use flate2::read::GzDecoder;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe};
use serde_json::Value;

/// How many differences a failed comparison shows.
const SHOWN: usize = 12;

pub struct Recording {
    /// With the statements that the recording was made with.
    job: PathBuf,
    written_to: PathBuf,
}

impl Recording {
    pub fn of(job: &str) -> Self {
        let jobs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/matching_runs");
        Self {
            job: jobs.join(job),
            written_to: jobs.join(job),
        }
    }

    pub fn written_to(self, directory: &Path) -> Self {
        Self {
            written_to: directory.to_owned(),
            ..self
        }
    }

    pub fn text(&self, file: &str) -> Result<String> {
        Ok(fs::read_to_string(self.job.join(file))?)
    }

    fn lines(&self, file: &str) -> Result<Vec<Value>> {
        let lines = BufReader::new(GzDecoder::new(File::open(self.written_to.join(file))?)).lines();
        lines.map(|line| Ok(serde_json::from_str(&line?)?)).collect()
    }
}

/// Runs a job on paper and for real. `run` tells what it has done.
pub async fn compare(recording: &Recording, run: impl AsyncFn(Purpose<'_>) -> Result<String>) -> Result<()> {
    let (decisions, rows) = in_the_state_of(recording, async || {
        let mut decisions = Vec::new();
        eprintln!("{}", run(Purpose::DryRun(&mut decisions)).await?);
        eprintln!("{}", run(Purpose::Merge { run_id: None }).await?);
        let rows = AssertSqlSafe(recording.text("rows.sql")?);
        let rows: Vec<Value> = db::default_connection()?.query(rows).select_as().await?;
        Ok((decisions, rows))
    })
    .await?;
    let mut all = differences(
        "decision",
        &recording.lines("decisions.jsonl.gz")?,
        &parsed(&decisions)?,
    );
    all.extend(differences("row", &recording.lines("rows.jsonl.gz")?, &rows));
    assert_none(&all);
    Ok(())
}

/// Runs a job only on paper, and compares what it writes with one file of the recording. The lines are about pairs of hotels
/// and have no order.
pub async fn compare_on_paper(
    recording: &Recording,
    file: &str,
    run: impl AsyncFnOnce(Purpose<'_>) -> Result<String>,
) -> Result<()> {
    let lines = in_the_state_of(recording, async || {
        let mut lines = Vec::new();
        eprintln!("{}", run(Purpose::DryRun(&mut lines)).await?);
        Ok(lines)
    })
    .await?;
    let by_pair = |mut lines: Vec<Value>| {
        lines.sort_by_key(|line| [line["source_id"].to_string(), line["target_id"].to_string()]);
        lines
    };
    assert_none(&differences(
        "pair",
        &by_pair(recording.lines(file)?),
        &by_pair(parsed(&lines)?),
    ));
    Ok(())
}

/// Works on the catalogue as it was when the recording was made, and takes everything back.
async fn in_the_state_of<T>(recording: &Recording, work: impl AsyncFnOnce() -> Result<T>) -> Result<T> {
    let mut transaction = db::begin().await?;
    let done = transaction
        .scope(async |_| {
            let setup = recording.text("setup.sql")?;
            for statement in setup.split(";\n").filter(|sql| !sql.trim().is_empty()) {
                let statement = AssertSqlSafe(statement.to_owned());
                db::default_connection()?.query(statement).statement().await?;
            }
            work().await
        })
        .await?;
    transaction.rollback().await?;
    Ok(done)
}

fn parsed(lines: &[u8]) -> Result<Vec<Value>> {
    lines.lines().map(|line| Ok(serde_json::from_str(&line?)?)).collect()
}

fn assert_none(all: &[String]) {
    let shown: Vec<&str> = all.iter().take(SHOWN).map(String::as_str).collect();
    assert!(all.is_empty(), "{} differences:\n{}", all.len(), shown.join("\n"));
}

/// Both sides come in the same order.
fn differences(what: &str, theirs: &[Value], ours: &[Value]) -> Vec<String> {
    let mut differences = Vec::new();
    if theirs.len() != ours.len() {
        differences.push(format!("{} lines ({what}) of Go, {} of ours", theirs.len(), ours.len()));
    }
    for (place, (theirs, ours)) in theirs.iter().zip(ours).enumerate() {
        compare_values(&format!("{what} {place}"), theirs, ours, &mut differences);
    }
    differences
}

fn compare_values(at: &str, theirs: &Value, ours: &Value, differences: &mut Vec<String>) {
    match (theirs, ours) {
        (Value::Object(theirs), Value::Object(ours)) => {
            let names = theirs
                .keys()
                .chain(ours.keys().filter(|name| !theirs.contains_key(*name)));
            for name in names {
                let side = |fields: &serde_json::Map<String, Value>| fields.get(name).cloned().unwrap_or_default();
                compare_values(&format!("{at}.{name}"), &side(theirs), &side(ours), differences);
            }
        }
        (Value::Array(theirs), Value::Array(ours)) if theirs.len() == ours.len() => {
            for (place, (theirs, ours)) in theirs.iter().zip(ours).enumerate() {
                compare_values(&format!("{at}[{place}]"), theirs, ours, differences);
            }
        }
        (Value::Number(a), Value::Number(b)) if is_close(a.as_f64(), b.as_f64()) => {}
        _ if theirs == ours => {}
        _ => differences.push(format!("{at}: {theirs} of Go, {ours} of ours")),
    }
}

/// Sums of the same numbers in another order differ in their last digits.
fn is_close(a: Option<f64>, b: Option<f64>) -> bool {
    a.zip(b).is_some_and(|(a, b)| (a - b).abs() <= 1e-9 * a.abs().max(1.0))
}
