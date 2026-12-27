//! Which suppliers have hotels that no run has held against those of the others since they came in.
//!
//! Whoever fetches the content of a supplier starts `match:all` for it. Should that not happen, or not come to its end, one
//! hotel stands twice in a search and nobody knows. It shows in the rows of the batch runs: what has come in, and which
//! legs were gone over since. The rows of the Go service are read as well, which writes into the same table and fetches the
//! content for now.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use abeds_db::batch_runs::{self, Past};
use abeds_db::{Result, suppliers};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::legs::{Leg, between};
use crate::runs::{MATCH, Rerun};

/// The jobs that fetch the hotels of a supplier, each with the one whose hotels they are unless the job tells another.
const FETCHES: [(&str, &str); 5] = [
    ("sync-content", "expedia"),
    ("sync-all", "expedia"),
    ("sync-juniper-content", "juniper"),
    ("sync-hyperguest-content", "hyperguest"),
    ("sync-iol-content", "iol"),
];
/// Whose hotels the runs have seen that did not tell their legs yet, until December 2026. One of those says nothing about
/// a supplier that has come later.
const BEFORE_LEGS: [&str; 5] = ["expedia", "juniper", "hyperguest", "iol", "iolx3"];
/// What only a run that does not look at all hotels is started with: here, and in the Go service.
const PARTIAL: [&str; 3] = ["match:annotate", "--only-queue", "-match-annotate-pending"];

/// Which legs a run has gone over from the first hotel to the last one.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Complete {
    /// Written `juniper/expedia,hyperguest/expedia`. Empty for a run that has not looked at all hotels.
    legs: String,
}

impl Complete {
    pub(crate) fn of(legs: &[Leg]) -> Self {
        let legs = Vec::from_iter(legs.iter().map(Leg::to_string));
        Self { legs: legs.join(",") }
    }
}

/// A supplier that waits for a run.
#[derive(Debug, Serialize)]
pub struct Unswept {
    supplier: String,
    /// When its hotels last came in, all of them.
    #[serde(rename = "last_sync_at", skip_serializing_if = "Option::is_none")]
    fetched_at: Option<Timestamp>,
    /// When the last run has started that held them against those of all others.
    #[serde(rename = "last_sweep_at", skip_serializing_if = "Option::is_none")]
    swept_at: Option<Timestamp>,
    #[serde(rename = "sweep_command")]
    command: String,
}

/// What the rows tell about the past.
#[derive(Default)]
struct History {
    /// When the hotels of a supplier last came in.
    fetched: HashMap<String, Timestamp>,
    /// When the last run over a leg has started, by its two suppliers. The direction makes no difference.
    swept: HashMap<[String; 2], Timestamp>,
}

/// The suppliers that wait. A run that is at work counts, unless its last stamp is older than `broken_after`.
pub(crate) async fn unswept(broken_after: SignedDuration, rerun: &Rerun<'_>) -> Result<Vec<Unswept>> {
    let codes = suppliers::with_hotels().await?;
    let modes = Vec::from_iter(FETCHES.iter().map(|(mode, _)| *mode).chain([MATCH]));
    let runs = batch_runs::done_or_alive(&modes, broken_after).await?;
    let history = History::of(&runs, &codes);
    let now = laravel::now().into();
    let unswept = history.unswept(&codes).into_iter().map(|(supplier, swept_at)| {
        let args = ["match:all", "--supplier", &supplier].map(str::to_owned);
        Unswept {
            command: rerun.command("match-all", &args, now),
            fetched_at: history.fetched.get(&supplier).copied(),
            swept_at,
            supplier,
        }
    });
    Ok(unswept.collect())
}

impl History {
    /// `codes` are the suppliers that have hotels today.
    fn of(runs: &[Past], codes: &[String]) -> Self {
        let mut history = Self::default();
        for run in runs {
            if run.mode == MATCH {
                for leg in legs(run, codes) {
                    keep_latest(&mut history.swept, ends(leg), run.started_at);
                }
            } else if let (Some(supplier), Some(at)) = (fetched_by(run), run.finished_at) {
                keep_latest(&mut history.fetched, supplier, at);
            }
        }
        history
    }

    /// Who waits, with the start of the oldest run that is out of date for it. `None` when a leg was never gone over: that
    /// is counted against the source, because the source is the one that has come later.
    fn unswept(&self, codes: &[String]) -> BTreeMap<String, Option<Timestamp>> {
        let mut unswept = BTreeMap::new();
        let mut wait = |supplier: String, since: Option<Timestamp>| {
            let oldest = unswept.entry(supplier).or_insert(since);
            *oldest = since.min(*oldest);
        };
        for leg in between(codes) {
            let Some(swept) = self.swept.get(&ends(leg.clone())) else {
                wait(leg.source, None);
                continue;
            };
            for supplier in [leg.source, leg.target] {
                if self.fetched.get(&supplier).is_some_and(|fetched| fetched > swept) {
                    wait(supplier, Some(*swept));
                }
            }
        }
        unswept
    }
}

fn keep_latest<K: Eq + Hash>(times: &mut HashMap<K, Timestamp>, key: K, at: Timestamp) {
    let latest = times.entry(key).or_insert(at);
    *latest = at.max(*latest);
}

fn ends(leg: Leg) -> [String; 2] {
    let mut ends = [leg.source, leg.target];
    ends.sort_unstable();
    ends
}

/// The legs that a run over the hotels has gone over: those that it tells, or else those that it was asked for, because it
/// is still at work or older than what tells them.
fn legs(run: &Past, codes: &[String]) -> Vec<Leg> {
    let told = run
        .summary
        .as_ref()
        .and_then(|summary| summary["Matching run complete"]["legs"].as_str());
    if let Some(told) = told {
        return parse(told);
    }
    let asked = |of_go, ours| option(&run.args, of_go).or_else(|| option(&run.args, ours));
    let pinned = asked("match-pairs", "--pairs").map(parse).unwrap_or_default();
    if !pinned.is_empty() {
        return pinned;
    }
    if let Some(supplier) = asked("match-supplier", "--supplier") {
        let mut legs = between(codes);
        legs.retain(|leg| leg.involves(supplier));
        return legs;
    }
    let is_partial = asked("match-limit", "--limit").is_some()
        || option(&run.args, "match-sweep") == Some("false")
        || run
            .args
            .iter()
            .any(|arg| PARTIAL.iter().any(|partial| arg.contains(partial)));
    if is_partial {
        Vec::new()
    } else if run.finished_at.is_some() {
        between(&BEFORE_LEGS)
    } else {
        between(codes)
    }
}

fn parse(legs: &str) -> Vec<Leg> {
    let legs: Result<Vec<Leg>, String> = legs.split(',').map(str::parse).collect();
    legs.unwrap_or_default()
}

/// Whose hotels a job has fetched. `None` for one that did not get to the last hotel or was sent for a few only.
fn fetched_by(run: &Past) -> Option<String> {
    let (_, usual) = FETCHES.iter().find(|(mode, _)| *mode == run.mode)?;
    if run.finished_at.is_none() || option(&run.args, "juniper-codes").is_some() {
        return None;
    }
    let lines = run.summary.as_ref().and_then(Value::as_object);
    let mut supplier = *usual;
    for line in lines.into_iter().flat_map(Map::values) {
        if line["reached_end"] == false {
            return None;
        }
        supplier = line["supplier"]
            .as_str()
            .filter(|code| !code.is_empty())
            .unwrap_or(supplier);
    }
    Some(supplier.to_owned())
}

/// What a job was given for an option, as `-name value` or as `--name=value`. One of ours is asked for with its dashes:
/// the Go service takes one dash as well as two, and its `-supplier` is not our `--supplier`.
fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let given = args.iter().enumerate().find_map(|(at, arg)| {
        let rest = if name.starts_with("--") {
            arg.strip_prefix(name)?
        } else {
            arg.strip_prefix('-')?.trim_start_matches('-').strip_prefix(name)?
        };
        match rest {
            "" => args.get(at + 1).map(String::as_str),
            _ => rest.strip_prefix('='),
        }
    });
    given.filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const THREE: [&str; 3] = ["expedia", "juniper", "iol"];

    fn at(day: i8, hour: i8) -> Timestamp {
        format!("2026-12-{day:02}T{hour:02}:00:00Z").parse().unwrap()
    }

    /// A job that has ended an hour after its start.
    fn run(mode: &str, args: &[&str], started_at: Timestamp, summary: Value) -> Past {
        Past {
            mode: mode.to_owned(),
            args: args.iter().map(ToString::to_string).collect(),
            started_at,
            finished_at: Some(started_at + SignedDuration::from_hours(1)),
            summary: Some(summary),
        }
    }

    fn sweep(legs: &str, started_at: Timestamp) -> Past {
        run(
            "match",
            &["match:hotels"],
            started_at,
            json!({"Matching run complete": {"legs": legs}}),
        )
    }

    fn fetch(supplier: &str, started_at: Timestamp, reached_end: bool) -> Past {
        let summary = json!({"iOL content sync completed": {"supplier": supplier, "reached_end": reached_end}});
        run("sync-iol-content", &["-mode", "sync-iol-content"], started_at, summary)
    }

    fn still_at_work(args: &[&str], started_at: Timestamp) -> Past {
        Past {
            finished_at: None,
            summary: None,
            ..run("match", args, started_at, Value::Null)
        }
    }

    fn waiting(codes: &[&str], runs: &[Past]) -> Vec<(String, Option<Timestamp>)> {
        let codes = Vec::from_iter(codes.iter().map(ToString::to_string));
        Vec::from_iter(History::of(runs, &codes).unswept(&codes))
    }

    fn all_of(codes: &[&str]) -> String {
        Complete::of(&between(codes)).legs
    }

    #[test]
    fn a_supplier_waits_when_a_leg_was_not_gone_over_since_its_hotels_came_in() {
        let waits = |supplier: &str, since| vec![(supplier.to_owned(), since)];
        let full = || sweep(&all_of(&THREE), at(21, 0));
        assert!(waiting(&THREE, &[full(), fetch("iol", at(17, 0), true)]).is_empty());
        // The list of the legs was fixed once, and a new supplier was not on it.
        let old = sweep("juniper/expedia", at(21, 0));
        assert_eq!(
            waiting(&THREE, &[old, fetch("iol", at(17, 0), true)]),
            waits("iol", None)
        );
        assert_eq!(
            waiting(&THREE, &[full(), fetch("expedia", at(22, 0), true)]),
            waits("expedia", Some(at(21, 0)))
        );
        let again = || fetch("iol", at(22, 0), true);
        assert!(waiting(&THREE, &[full(), again(), sweep("iol/expedia,iol/juniper", at(23, 0))]).is_empty());
        // The other way round it is the same leg, but it is only one of the two.
        let half = sweep("expedia/iol", at(23, 0));
        assert_eq!(waiting(&THREE, &[full(), again(), half]), waits("iol", Some(at(21, 0))));
    }

    #[test]
    fn hotels_that_did_not_all_come_in_are_not_waited_for() {
        let full = || sweep(&all_of(&THREE), at(21, 0));
        assert!(waiting(&THREE, &[full(), fetch("iol", at(22, 0), false)]).is_empty());
        let a_few = run("sync-juniper-content", &["-juniper-codes=1,2"], at(22, 0), Value::Null);
        assert!(waiting(&THREE, &[full(), a_few]).is_empty());
        let all = run("sync-juniper-content", &["-juniper-codes="], at(22, 0), Value::Null);
        assert_eq!(
            waiting(&THREE, &[full(), all]),
            [("juniper".to_owned(), Some(at(21, 0)))]
        );
    }

    #[test]
    fn a_run_at_work_counts_for_what_it_was_asked_for() {
        let before = || [sweep(&all_of(&THREE), at(21, 0)), fetch("iol", at(22, 0), true)];
        let is_enough = |args: &[&str]| {
            let runs = Vec::from_iter(before().into_iter().chain([still_at_work(args, at(23, 0))]));
            waiting(&THREE, &runs).is_empty()
        };
        assert!(is_enough(&["-mode", "match"]) && is_enough(&["match:hotels", "--lookups", "4"]));
        assert!(is_enough(&["-mode", "match", "-match-supplier=iol"]));
        assert!(is_enough(&["match:hotels", "--supplier", "iol"]));
        assert!(is_enough(&["match:hotels", "--pairs=iol/expedia,iol/juniper"]));
        assert!(!is_enough(&["match:hotels", "--supplier", "juniper"]));
        // Not an option that says which hotels are looked at.
        assert!(is_enough(&["-mode", "match", "-supplier", "juniper"]));
        assert!(!is_enough(&["match:hotels", "--limit=5"]) && !is_enough(&["-mode", "match", "-match-limit", "5"]));
        assert!(!is_enough(&["match:hotels", "--only-queue"]) && !is_enough(&["match:annotate"]));
        assert!(!is_enough(&["-match-sweep=false"]) && !is_enough(&["-match-annotate-pending"]));
    }

    #[test]
    fn a_run_from_before_the_legs_were_told_says_nothing_about_a_later_supplier() {
        let old = || {
            run(
                "match",
                &["-mode", "match"],
                at(21, 0),
                json!({"Matching run complete": {"proposed": 1}}),
            )
        };
        assert!(waiting(&BEFORE_LEGS, &[old()]).is_empty());
        let codes = [&BEFORE_LEGS[..], &["newcomer"]].concat();
        assert_eq!(waiting(&codes, &[old()]), [("newcomer".to_owned(), None)]);
    }

    #[test]
    fn what_a_run_tells_is_read_again() {
        let tally = crate::Tally {
            complete: Complete::of(&between(&THREE)),
            ..crate::Tally::default()
        };
        let told = run(
            "match",
            &["match:hotels"],
            at(21, 0),
            serde_json::to_value(tally).unwrap(),
        );
        assert!(waiting(&THREE, &[told]).is_empty());
        let partial = run(
            "match",
            &["match:hotels"],
            at(21, 0),
            serde_json::to_value(crate::Tally::default()).unwrap(),
        );
        assert_eq!(waiting(&THREE, &[partial]).len(), 2);
    }
}
