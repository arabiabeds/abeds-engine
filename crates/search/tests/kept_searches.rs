//! Which kept search may answer a request, compared with the Go service: see
//! `parity/goldens/search`.

mod golden;

use std::sync::Arc;

use abeds_search::request::Draft;
use abeds_search::run::{Caller, Identity, Narrowing, Run};
use abeds_search::{Request, Runs};
use jiff::civil::date;
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Pair(Box<Pair>),
    Sequence(Vec<Step>),
}

#[derive(Deserialize)]
struct Pair {
    first: Search,
    second: Search,
    same_search: bool,
    same_narrowing: bool,
}

#[derive(Deserialize)]
struct Search {
    request: String,
    caller: GoCaller,
    candidate_cap: usize,
}

#[derive(Deserialize)]
struct GoCaller {
    tenant: String,
    organization_id: i64,
    sees_suppliers: bool,
    point_of_sale: String,
    allowed_suppliers: Option<Vec<String>>,
}

/// One access to the runs, `at` seconds after the start: a run is held or an earlier one is looked
/// for.
#[derive(Deserialize)]
struct Step {
    at: i64,
    owner: String,
    hold: Option<usize>,
    find: Option<usize>,
    run: Value,
}

impl Search {
    fn read(&self) -> (Request, Identity) {
        let draft = Draft::from_json(self.request.as_bytes()).unwrap();
        let request = draft.check(date(2026, 12, 24)).unwrap();
        let caller = Caller {
            tenant: self.caller.tenant.clone(),
            organization_id: self.caller.organization_id,
            sees_suppliers: self.caller.sees_suppliers,
            point_of_sale: self.caller.point_of_sale.clone(),
            candidate_cap: self.candidate_cap,
            allowed_suppliers: self.caller.allowed_suppliers.clone(),
        };
        let identity = Identity::new(caller, &request);
        (request, identity)
    }
}

fn pairs() -> impl Iterator<Item = Pair> {
    golden::lines("runs.jsonl.gz")
        .into_iter()
        .filter_map(|line| match line {
            Line::Pair(pair) => Some(*pair),
            Line::Sequence(_) => None,
        })
}

#[test]
fn a_run_answers_only_the_same_search() {
    let now = Timestamp::UNIX_EPOCH;
    let is_found = |pair: &Pair, is_narrowed: bool| {
        let (first, identity) = pair.first.read();
        let narrowing = is_narrowed.then(|| Narrowing::of(&first.filters));
        let runs = Runs::new(1000);
        let run = runs.hold("portal:1", identity, narrowing, Arc::new(()), 1, now);
        let (second, identity) = pair.second.read();
        runs.find(&run.id, "portal:1", &identity, &second.filters, now)
            .is_some()
    };
    for pair in pairs() {
        let label = format!("{} and {}", pair.first.request, pair.second.request);
        assert_eq!(is_found(&pair, false), pair.same_search, "{label}");
        assert_eq!(
            is_found(&pair, true),
            pair.same_search && pair.same_narrowing,
            "narrowed, {label}"
        );
    }
}

#[test]
fn runs_expire_and_make_room_like_in_go() {
    let (request, identity) = pairs().next().unwrap().first.read();
    let mut found = Vec::new();
    for line in golden::lines("runs.jsonl.gz") {
        let Line::Sequence(steps) = line else { continue };
        let runs = Runs::new(1000);
        let mut ids: Vec<String> = Vec::new();
        for step in steps {
            let now = "2027-01-01T12:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_secs(step.at);
            let run = match step.find {
                None => {
                    let number = ids.len();
                    assert_eq!(step.hold, Some(number));
                    let run = runs.hold(&step.owner, identity.clone(), None, Arc::new(number), 1, now);
                    ids.push(run.id.clone());
                    Some(run)
                }
                Some(number) => {
                    let run = runs.find(&ids[number], &step.owner, &identity, &request.filters, now);
                    run.map(|(run, held)| {
                        assert_eq!((*held, &run.id), (number, &ids[number]));
                        run
                    })
                }
            };
            // Every run draws an id, so the recorded ones are empty.
            let run = run.map(|run| {
                assert!(run.id.len() == 32 && run.id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
                Run {
                    id: String::new(),
                    ..run
                }
            });
            let label = |difference| format!("{} at {}: {difference}", step.owner, step.at);
            let differences = golden::differences(&step.run, &json!(run));
            found.extend(differences.into_iter().map(label));
        }
    }
    golden::assert_none(&found);
}

#[test]
fn a_run_is_its_owner_s_alone() {
    let (request, identity) = pairs().next().unwrap().first.read();
    let now = Timestamp::UNIX_EPOCH;
    let runs = Runs::new(1000);
    let run = runs.hold("portal:1", identity.clone(), None, Arc::new(()), 1, now);
    let find = |id: &str, owner: &str| runs.find(id, owner, &identity, &request.filters, now).is_some();
    assert!(find(&run.id, "portal:1"));
    assert!(!find(&run.id, "portal:2"));
    assert!(!find("", "portal:1"));
}

#[test]
fn the_oldest_runs_make_room_for_the_offers_of_a_new_one() {
    let (request, identity) = pairs().next().unwrap().first.read();
    let now = Timestamp::UNIX_EPOCH;
    let runs = Runs::new(100);
    let hold = |owner: &str, offers| {
        let run = runs.hold(owner, identity.clone(), None, Arc::new(()), offers, now);
        (run.id, owner.to_owned())
    };
    let is_there = |(id, owner): &(String, String)| runs.find(id, owner, &identity, &request.filters, now).is_some();

    let (first, second) = (hold("portal:1", 60), hold("portal:2", 40));
    assert!(is_there(&first) && is_there(&second));
    let third = hold("portal:3", 50);
    assert!(!is_there(&first) && is_there(&second) && is_there(&third));
    let huge = hold("portal:4", 1000);
    assert!(!is_there(&second) && !is_there(&third) && is_there(&huge));
}

#[test]
fn a_run_that_is_over_is_freed_without_another_search() {
    let (_, identity) = pairs().next().unwrap().first.read();
    let now = Timestamp::UNIX_EPOCH;
    let (runs, found) = (Runs::new(100), Arc::new(()));
    runs.hold("portal:1", identity, None, found.clone(), 1, now);
    runs.forget_old(now + SignedDuration::from_mins(9));
    assert_eq!(Arc::strong_count(&found), 2);
    runs.forget_old(now + SignedDuration::from_mins(10));
    assert_eq!(Arc::strong_count(&found), 1);
}
