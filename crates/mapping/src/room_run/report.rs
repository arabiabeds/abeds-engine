//! The lines in the file of a dry run.
//!
//! A pair has the names that the Go service gave it, so that the files of both can be held against each other.

use std::io::Write;

use abeds_db::Result;
use abeds_matching::room::RoomProposal;
use serde::Serialize;

/// Rooms of one supplier that are one.
#[derive(Debug, Serialize)]
pub(super) struct GroupLine<'a> {
    /// Which fold has found them.
    pub kind: &'static str,
    pub hotel_id: &'a str,
    pub property_id: &'a str,
    pub name: &'a str,
    pub room_ids: Vec<&'a str>,
}

/// Two rooms that may be one.
#[derive(Debug, Serialize)]
pub(super) struct PairLine<'a> {
    kind: &'static str,
    class: &'static str,
    hotel_id: &'a str,
    id_a: &'a str,
    id_b: &'a str,
    supplier_a: &'a str,
    supplier_b: &'a str,
    name_a: &'a str,
    name_b: &'a str,
    score: f64,
    signals: Vec<&'static str>,
    /// It needs no operator.
    auto: bool,
    /// This run would merge it.
    applied: bool,
    #[serde(skip_serializing_if = "crate::is_false")]
    same_supplier: bool,
}

impl<'a> PairLine<'a> {
    pub(super) fn of(pair: &'a RoomProposal<'a>, auto: bool, applied: bool) -> Self {
        let (a, b) = (pair.a.row, pair.b.row);
        Self {
            kind: "room_proposal",
            class: pair.class.label(),
            hotel_id: pair.hotel_id,
            id_a: pair.id_a,
            id_b: pair.id_b,
            supplier_a: &a.supplier_code,
            supplier_b: &b.supplier_code,
            name_a: &a.name,
            name_b: &b.name,
            score: pair.score,
            signals: pair.signals.iter().map(|signal| signal.label()).collect(),
            auto,
            applied,
            same_supplier: pair.same_supplier,
        }
    }
}

pub(super) fn write(file: &mut (dyn Write + Send), line: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut *file, line)?;
    Ok(file.write_all(b"\n")?)
}
