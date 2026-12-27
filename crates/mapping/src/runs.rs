//! The long jobs beside the server, as an operator sees them: which are at work, which have died, and the command that
//! starts one again.

use std::collections::BTreeMap;

use abeds_db::Result;
use abeds_db::batch_runs::{self, BatchRun};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::unswept::{Unswept, unswept};

const RUNNING: &str = "running";
/// A job that is `running` but was not stamped for a long time. Nobody writes this down: whoever killed it could not.
const BROKEN: &str = "broken";
/// The job that finds the pairs, and the option that makes it only write down what it would do.
pub(crate) const MATCH: &str = "match";
const DRY_RUN: &str = "--dry-run";
/// The same option of the Go service, whose jobs are in the list too as long as it has some.
const DRY_RUN_OF_GO: &str = "-match-dry-run";
/// What a job of ours that finds the pairs is started with.
const MATCH_COMMAND: &str = "match:";
/// The jobs that read a file of the folder they are started from, by the beginning of their kind.
const READ_A_FILE: [&str; 2] = ["map-supplier-file", "import-overture-"];
/// The option of our jobs that names a file with the properties to look at.
const ONLY: &str = "--only";

/// How a job is started by hand on the host.
#[derive(Clone, Debug)]
pub struct Rerun<'a> {
    pub image: &'a str,
    /// The file with the settings of the server. None when it is empty.
    pub env_file: &'a str,
}

#[derive(Debug, Serialize)]
pub struct Runs {
    pub runs: Vec<Run>,
    /// How many of them are in each state.
    pub counts: BTreeMap<String, usize>,
    pub broken_after_s: f64,
    /// The suppliers whose hotels no run has seen since they came in. `None` when that could not be found out.
    #[serde(rename = "unswept_suppliers")]
    pub unswept: Option<Vec<Unswept>>,
}

#[derive(Debug, Serialize)]
pub struct Run {
    #[serde(flatten)]
    run: BatchRun,
    state: String,
    /// Until it ended, or until its last stamp when it has died.
    duration_s: f64,
    heartbeat_age_s: f64,
    rerun_command: String,
    /// The same job, but it changes nothing. Only for one that would merge.
    #[serde(rename = "rerun_dry_run_command", skip_serializing_if = "Option::is_none")]
    dry_run_command: Option<String>,
}

/// The running jobs and the newest `limit` of the others. One counts as broken when its last stamp is older than
/// `broken_after`.
pub async fn newest_runs(limit: i64, broken_after: SignedDuration, rerun: &Rerun<'_>) -> Result<Runs> {
    let runs = batch_runs::newest(limit).await?.into_iter();
    let runs: Vec<Run> = runs.map(|run| Run::new(run, broken_after, rerun)).collect();
    let mut counts = BTreeMap::new();
    for run in &runs {
        *counts.entry(run.state.clone()).or_default() += 1;
    }
    // The jobs are worth showing without it.
    let unswept = unswept(broken_after, rerun)
        .await
        .inspect_err(|error| tracing::warn!(%error, "which suppliers wait for a run could not be found out"));
    Ok(Runs {
        runs,
        counts,
        broken_after_s: broken_after.as_secs_f64(),
        unswept: unswept.ok(),
    })
}

impl Run {
    fn new(run: BatchRun, broken_after: SignedDuration, rerun: &Rerun<'_>) -> Self {
        let now = run.seen_at;
        let since = |from: Timestamp, to: Timestamp| to.duration_since(from).as_secs_f64();
        let heartbeat_age_s = since(run.heartbeat_at, now);
        let is_broken = run.status == RUNNING && heartbeat_age_s > broken_after.as_secs_f64();
        let end = run
            .finished_at
            .unwrap_or(if is_broken { run.heartbeat_at } else { now });
        Self {
            state: if is_broken {
                BROKEN.to_owned()
            } else {
                run.status.clone()
            },
            duration_s: since(run.started_at, end),
            heartbeat_age_s,
            rerun_command: rerun.command(&run.mode, &run.args, now),
            dry_run_command: dry_run(&run, now).map(|args| rerun.command(&run.mode, &args, now)),
            run,
        }
    }
}

/// What a matching run has to be started with to change nothing. `None` for one that changed nothing already.
fn dry_run(run: &BatchRun, now: Timestamp) -> Option<Vec<String>> {
    if run.mode != MATCH || run.dry_run || run.args.iter().any(|arg| is_dry_run(arg)) {
        return None;
    }
    let is_ours = run
        .args
        .first()
        .is_some_and(|command| command.starts_with(MATCH_COMMAND));
    let option = if is_ours { DRY_RUN } else { DRY_RUN_OF_GO };
    let file = format!("/work/dry-run-{}.jsonl", stamp(now));
    Some([run.args.clone(), vec![option.to_owned(), file]].concat())
}

/// Go takes one hyphen before an option for as good as two.
fn is_dry_run(arg: &str) -> bool {
    let option = arg.trim_start_matches('-');
    arg.starts_with('-') && (option.starts_with(&DRY_RUN[2..]) || option.starts_with(&DRY_RUN_OF_GO[1..]))
}

impl Rerun<'_> {
    /// The job in a container of its own, which is called after the job and the minute. It gets the folder it is started
    /// from when it reads or writes a file there.
    pub(crate) fn command(&self, mode: &str, args: &[String], now: Timestamp) -> String {
        let name = format!("abeds-{mode}-{}", stamp(now));
        let mut command = format!("docker run -d --name {name} --network udp-network");
        if !self.env_file.is_empty() {
            command += &format!(" --env-file {}", self.env_file);
        }
        let reads_a_file = READ_A_FILE.iter().any(|kind| mode.starts_with(kind));
        if reads_a_file || args.iter().any(|arg| is_dry_run(arg) || arg.starts_with(ONLY)) {
            command += " -v \"$PWD\":/work -w /work";
        }
        command += " ";
        command += self.image;
        for arg in args {
            command += " ";
            command += &quoted(arg);
        }
        command
    }
}

fn stamp(at: Timestamp) -> String {
    at.strftime("%Y%m%d-%H%M").to_string()
}

/// An argument the way a shell takes it as one.
fn quoted(arg: &str) -> String {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_/.,=:".contains(&byte);
    if !arg.is_empty() && arg.bytes().all(is_plain) {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RERUN: Rerun = Rerun {
        image: "engine:latest",
        env_file: "/etc/.env",
    };

    fn run(mode: &str, args: &[&str], heartbeat_at: &str) -> Run {
        let run = BatchRun {
            id: 1,
            mode: mode.to_owned(),
            args: args.iter().map(ToString::to_string).collect(),
            dry_run: false,
            host: String::new(),
            container: String::new(),
            image: String::new(),
            version: String::new(),
            pid: None,
            status: RUNNING.to_owned(),
            started_at: "2026-12-25T08:00:00Z".parse().unwrap(),
            heartbeat_at: heartbeat_at.parse().unwrap(),
            finished_at: None,
            progress: None,
            summary: None,
            error: String::new(),
            signal: String::new(),
            seen_at: "2026-12-25T10:05:00Z".parse().unwrap(),
        };
        Run::new(run, SignedDuration::from_hours(1), &RERUN)
    }

    #[test]
    fn a_job_without_a_stamp_for_too_long_has_died_at_its_last_one() {
        let alive = run("match", &[], "2026-12-25T10:04:30Z");
        assert_eq!((alive.state.as_str(), alive.duration_s), ("running", 7_500.0));
        let dead = run("match", &[], "2026-12-25T09:00:00Z");
        assert_eq!((dead.state.as_str(), dead.duration_s), ("broken", 3_600.0));
        assert_eq!(dead.heartbeat_age_s, 3_900.0);
    }

    #[test]
    fn a_job_is_started_again_with_what_it_was_started_with() {
        let merging = run("match", &["-mode=match", "it's", ""], "2026-12-25T10:04:30Z");
        let start = "docker run -d --name abeds-match-20261225-1005 --network udp-network --env-file /etc/.env";
        assert_eq!(
            merging.rerun_command,
            format!(r"{start} engine:latest -mode=match 'it'\''s' ''")
        );
        assert_eq!(
            merging.dry_run_command.unwrap(),
            format!(
                "{start} -v \"$PWD\":/work -w /work engine:latest -mode=match 'it'\\''s' '' -match-dry-run \
                 /work/dry-run-20261225-1005.jsonl"
            )
        );
        let dry = run("match", &["--match-dry-run=/work/x"], "2026-12-25T10:04:30Z");
        assert!(dry.dry_run_command.is_none() && dry.rerun_command.contains(" -w /work "));
        let ours = run("match", &["match:hotels", "--retire"], "2026-12-25T10:04:30Z");
        let its_dry_run = ours.dry_run_command.unwrap();
        assert!(its_dry_run.ends_with(" match:hotels --retire --dry-run /work/dry-run-20261225-1005.jsonl"));
    }

    #[test]
    fn a_job_that_reads_a_file_gets_the_folder_that_it_is_started_from() {
        let gets_it = |mode, args| {
            let run = run(mode, args, "2026-12-25T10:04:30Z");
            assert!(run.dry_run_command.is_none());
            run.rerun_command.contains(" -v \"$PWD\":/work -w /work ")
        };
        assert!(gets_it("map-supplier-file", &[]));
        assert!(gets_it("import-overture-places", &["evidence:import-places", "sa.csv"]));
        assert!(gets_it("hash-images", &["evidence:hash-photos", "--only=ids.txt"]));
        assert!(!gets_it("hash-images", &["evidence:hash-photos", "--country", "SA"]));
    }
}
