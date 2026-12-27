//! Room matching against the decisions the Go service recorded.

use std::collections::HashSet;
use std::path::Path;

use abeds_matching::room::{
    AmbiguousName, Fate, ProposalRow, RejectedPairs, RoomClass, RoomDecision, RoomPolicy, RoomProposal, RoomRow,
    RoomSignal, Survivors, candidates, detect_ambiguous_rooms, propose_exact_rooms, propose_similar_rooms,
};
use serde::Deserialize;

use super::page::{hex_float, read_json};

#[derive(Deserialize)]
struct RecordedPage {
    rows: Vec<RecordedRow>,
    #[serde(default)]
    rejected: Vec<(String, String)>,
    runs: Vec<Run>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RecordedRow {
    canonical_hotel_id: String,
    canonical_room_id: String,
    source_room_id: String,
    supplier_code: String,
    supplier_property_code: String,
    name: String,
    room_code: String,
}

/// One pass over the page with its own policy and its own way for the store to behave.
#[derive(Deserialize)]
struct Run {
    threshold: f64,
    #[serde(default)]
    hold: Vec<String>,
    #[serde(default)]
    rejected: bool,
    /// Whether the store reports which room a merge absorbed.
    #[serde(default)]
    survivors: bool,
}

/// Everything the room matcher decides on a page, as the Go golden test prints it: what each pass
/// finds, then for every run its tally and what it writes, in order.
pub fn lines(directory: &Path, name: &str) -> Vec<String> {
    let page: RecordedPage = read_json(directory, name);
    let rows: Vec<RoomRow> = page.rows.into_iter().map(row).collect();
    let candidates = candidates(&rows);
    let none = RejectedPairs::default();
    let exact = propose_exact_rooms(&candidates, &none);
    let similar = propose_similar_rooms(&candidates, &none);

    let mut lines: Vec<String> = exact.iter().map(|found| proposal("exact", found)).collect();
    lines.extend(similar.iter().map(|found| proposal("similar", found)));
    lines.extend(detect_ambiguous_rooms(&candidates).iter().map(ambiguous));
    for run in &page.runs {
        let policy = RoomPolicy {
            auto_apply: (run.threshold > 0.0).then_some(run.threshold),
            hold: run.hold.iter().map(|class| class_named(class)).collect(),
            rejected: if run.rejected {
                page.rejected.iter().cloned().collect()
            } else {
                RejectedPairs::default()
            },
        };
        lines.extend(process(&rows, &RoomDecision::new(&candidates, &policy), run));
    }
    // One golden record is one line, and a hostile name may hold a line break.
    lines
        .into_iter()
        .map(|line| line.replace('\n', "\\n").replace('\r', "\\r"))
        .collect()
}

fn row(recorded: RecordedRow) -> RoomRow {
    RoomRow {
        canonical_hotel_id: recorded.canonical_hotel_id,
        canonical_room_id: recorded.canonical_room_id,
        source_room_id: recorded.source_room_id,
        supplier_code: recorded.supplier_code,
        supplier_property_code: recorded.supplier_property_code,
        name: recorded.name,
        room_code: recorded.room_code,
    }
}

fn class_named(label: &str) -> RoomClass {
    let classes = [
        RoomClass::ExactName,
        RoomClass::RoomCode,
        RoomClass::BaseName,
        RoomClass::SimilarName,
    ];
    classes.into_iter().find(|class| class.label() == label).unwrap()
}

fn labels(signals: &[RoomSignal]) -> String {
    signals
        .iter()
        .map(|signal| signal.label())
        .collect::<Vec<_>>()
        .join(",")
}

fn proposal(kind: &str, found: &RoomProposal) -> String {
    let RoomProposal {
        hotel_id,
        id_a,
        id_b,
        a,
        b,
        ..
    } = found;
    let sides = [
        (*id_a, *id_b),
        (&a.row.source_room_id, &b.row.source_room_id),
        (&a.row.supplier_code, &b.row.supplier_code),
        (&a.row.supplier_property_code, &b.row.supplier_property_code),
        (&a.row.name, &b.row.name),
        (&a.normalized_name, &b.normalized_name),
    ];
    let sides: String = sides.iter().map(|(a, b)| format!("|{a}|{b}")).collect();
    format!(
        "{kind} {hotel_id} {id_a} {id_b} {} {}{sides}",
        hex_float(found.score),
        labels(&found.signals)
    )
}

fn ambiguous(name: &AmbiguousName) -> String {
    let counts: Vec<String> = name
        .supplier_counts()
        .iter()
        .map(|(supplier, n)| format!("{supplier}={n}"))
        .collect();
    let room = |id: &str| format!("{id}/{}", name.name());
    let rooms: Vec<String> = name
        .rooms
        .iter()
        .map(|found| room(room_id(found.candidate.row)))
        .collect();
    format!(
        "ambiguous {} \"{}\" {} {}",
        name.hotel_id,
        name.name(),
        counts.join(","),
        rooms.join(",")
    )
}

fn room_id(row: &RoomRow) -> &str {
    if row.canonical_room_id.is_empty() {
        &row.source_room_id
    } else {
        &row.canonical_room_id
    }
}

/// How the merges of a run came out.
#[derive(Default)]
struct Applied {
    total: usize,
    similar: usize,
    code: usize,
    base: usize,
    failed: usize,
}

fn process(rows: &[RoomRow], decision: &RoomDecision, run: &Run) -> Vec<String> {
    let mut writes: Vec<String> = decision.merge_rows().iter().map(upsert).collect();
    let mut survivors = Survivors::default();
    let mut applied = Applied::default();
    let merges: Vec<_> = decision.with(Fate::Merge).collect();
    for hotel in merges.chunk_by(|a, b| a.hotel_id == b.hotel_id) {
        survivors.extend([merge_hotel(hotel, run, &mut applied, &mut writes)]);
    }
    writes.extend(decision.review_rows(&survivors).iter().map(upsert));
    let mut lines = vec![tally(rows, decision, run, &applied)];
    lines.extend(writes);
    lines
}

/// Runs a hotel's merges against the golden test's store, which refuses a room id ending in 7.
fn merge_hotel(merges: &[&RoomProposal], run: &Run, applied: &mut Applied, writes: &mut Vec<String>) -> Survivors {
    let mut survivors = Survivors::default();
    for merge in merges {
        let Some((a, b)) = survivors.pair(merge.id_a, merge.id_b) else {
            continue;
        };
        writes.push(format!("merge room {a} {b} auto:matching"));
        if a.ends_with('7') {
            applied.failed += 1;
            continue;
        }
        if run.survivors {
            let (absorbed, by) = if a.ends_with(['3', '4']) { (a, b) } else { (b, a) };
            let (absorbed, by) = (absorbed.to_owned(), by.to_owned());
            survivors.absorbed(&absorbed, &by);
        }
        writes.push(format!("mark room {} {} auto:matching", merge.id_a, merge.id_b));
        applied.total += 1;
        match merge.class {
            RoomClass::ExactName => {}
            RoomClass::RoomCode => applied.code += 1,
            RoomClass::BaseName => applied.base += 1,
            RoomClass::SimilarName => applied.similar += 1,
        }
    }
    survivors
}

fn upsert(row: &ProposalRow) -> String {
    format!(
        "upsert room {} {} {} {}",
        row.id_a,
        row.id_b,
        hex_float(row.score),
        labels(row.signals)
    )
}

fn tally(rows: &[RoomRow], decision: &RoomDecision, run: &Run, applied: &Applied) -> String {
    let hotels: HashSet<&str> = rows.iter().map(|row| row.canonical_hotel_id.as_str()).collect();
    let found = decision.tally;
    let fields = [
        ("Hotels", hotels.len()),
        ("Candidates", rows.len()),
        ("Proposed", found.exact_name),
        ("CodeLinked", found.room_code),
        ("BaseName", found.base_name),
        ("Similar", found.similar_name),
        ("Contested", found.contested),
        ("Held", found.held),
        ("BaseBlocked", found.base_blocked),
        ("Ambiguous", found.ambiguous),
        ("Duplicate", found.duplicates),
        ("AutoApplied", applied.total),
        ("AutoAppliedSimilar", applied.similar),
        ("AutoAppliedCode", applied.code),
        ("AutoAppliedBase", applied.base),
        ("AutoApplyFailed", applied.failed),
        ("WouldApply", found.would_merge),
        ("Superseded", 0),
    ];
    let fields: Vec<String> = fields.iter().map(|(name, count)| format!("{name}:{count}")).collect();
    format!("process {} {{{}}}", run.threshold, fields.join(" "))
}
