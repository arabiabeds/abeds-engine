//! The rooms a hotel's suppliers sell, as the passes read them.

use std::collections::HashMap;

use crate::text::normalize_name;

/// One supplier room of a hotel, as the database holds it.
#[derive(Clone, Debug, Default)]
pub struct RoomRow {
    pub canonical_hotel_id: String,
    /// Empty when the room has no canonical one yet.
    pub canonical_room_id: String,
    /// Stands for the room as long as it has no canonical one.
    pub source_room_id: String,
    pub supplier_code: String,
    pub supplier_property_code: String,
    pub name: String,
    /// The supplier's own code for the room.
    pub room_code: String,
}

/// A room as the passes see it: the rows that name one canonical room alike are one candidate.
#[derive(Clone, Debug)]
pub struct RoomCandidate<'a> {
    pub row: &'a RoomRow,
    pub normalized_name: String,
    /// The room codes of every row folded into it.
    pub(super) codes: Vec<&'a str>,
}

impl<'a> RoomCandidate<'a> {
    /// Rooms without a supplier count as one supplier's, so two of them are never merged.
    pub(super) fn supplier(&self) -> &'a str {
        let supplier = self.row.supplier_code.trim();
        if supplier.is_empty() { "unknown" } else { supplier }
    }

    pub(super) fn room_id(&self) -> &'a str {
        let row = self.row;
        if row.canonical_room_id.is_empty() {
            &row.source_room_id
        } else {
            &row.canonical_room_id
        }
    }
}

/// The candidates of a page of rows. Without folding, a supplier's duplicate codes, already merged
/// into one room, would read as an ambiguous name again.
///
/// The codes of the folded rows are kept: any of them can be the one that names another supplier's
/// room.
pub fn candidates(rows: &[RoomRow]) -> Vec<RoomCandidate<'_>> {
    let mut candidates: Vec<RoomCandidate> = Vec::with_capacity(rows.len());
    let mut seen: HashMap<(&str, &str, String), usize> = HashMap::new();
    for row in rows {
        let normalized_name = normalize_name(&row.name);
        let next = candidates.len();
        let at = if row.canonical_room_id.is_empty() {
            next
        } else {
            let key = (
                row.supplier_code.as_str(),
                row.canonical_room_id.as_str(),
                normalized_name.clone(),
            );
            *seen.entry(key).or_insert(next)
        };
        if at == next {
            candidates.push(RoomCandidate {
                row,
                normalized_name,
                codes: Vec::new(),
            });
        }
        let codes = &mut candidates[at].codes;
        let code = row.room_code.as_str();
        if !code.is_empty() && !codes.contains(&code) {
            codes.push(code);
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_one_room_fold_into_one_candidate_with_all_codes() {
        let row = |room: &str, code: &str, name: &str| RoomRow {
            canonical_room_id: room.into(),
            room_code: code.into(),
            name: name.into(),
            ..Default::default()
        };
        let rows = [
            row("R1", "a", "Deluxe"),
            row("R1", "b", "DELUXE"),
            row("R1", "c", "Suite"),
            row("", "", "Deluxe"),
        ];
        let candidates = candidates(&rows);
        let codes: Vec<&[&str]> = candidates.iter().map(|c| c.codes.as_slice()).collect();
        assert_eq!(codes, [&["a", "b"][..], &["c"], &[]]);
    }
}
