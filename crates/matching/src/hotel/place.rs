//! What outside place services say: two records resolved to one place, or to two.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceSource {
    /// Its first answer is an identity.
    Google,
    /// Our own judgement over an open data set: enough for a review, never for a merge.
    Overture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceStatus {
    /// Overture: one place clearly ahead of the others.
    Confident,
    /// Overture: candidates without a winner.
    Ambiguous,
    /// Google: an answer in its own order.
    Ranked,
}

/// A place a service offers for a property.
#[derive(Clone, Debug)]
pub struct PlaceRef {
    pub source: PlaceSource,
    pub place_id: String,
    /// 1 is the best.
    pub rank: u32,
    pub status: PlaceStatus,
}

/// The strongest source that resolves both records to one place.
pub(super) fn same_place(a: &[PlaceRef], b: &[PlaceRef]) -> Option<PlaceSource> {
    let same = |source: &PlaceSource| resolved(a, *source).is_some_and(|place| resolved(b, *source) == Some(place));
    [PlaceSource::Google, PlaceSource::Overture].into_iter().find(same)
}

/// Whether Google resolves the records to two places, neither among the other's answers. Overture
/// contradicts nothing: its resolution is our own judgement.
pub(super) fn conflicting(a: &[PlaceRef], b: &[PlaceRef]) -> bool {
    let google = PlaceSource::Google;
    let (Some(place_a), Some(place_b)) = (resolved(a, google), resolved(b, google)) else {
        return false;
    };
    let offers = |refs: &[PlaceRef], place: &str| refs.iter().any(|r| r.source == google && r.place_id == place);
    !offers(b, place_a) && !offers(a, place_b)
}

/// The place a source resolves the property to: its first answer, unless the source had to choose
/// among equals.
fn resolved(refs: &[PlaceRef], source: PlaceSource) -> Option<&str> {
    let decided = match source {
        PlaceSource::Google => PlaceStatus::Ranked,
        PlaceSource::Overture => PlaceStatus::Confident,
    };
    let best = refs
        .iter()
        // Two answers without an id are not the same place.
        .find(|r| r.source == source && r.rank == 1 && r.status == decided && !r.place_id.is_empty())?;
    Some(&best.place_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google(ids: &[&str]) -> Vec<PlaceRef> {
        let place = |(i, id): (usize, &&str)| PlaceRef {
            source: PlaceSource::Google,
            place_id: id.to_string(),
            rank: i as u32 + 1,
            status: PlaceStatus::Ranked,
        };
        ids.iter().enumerate().map(place).collect()
    }

    #[test]
    fn two_first_answers_conflict_unless_the_other_side_offers_one() {
        assert_eq!(
            same_place(&google(&["x", "y"]), &google(&["x"])),
            Some(PlaceSource::Google)
        );
        assert_eq!(same_place(&google(&[""]), &google(&[""])), None);
        assert!(conflicting(&google(&["x"]), &google(&["y"])));
        assert!(!conflicting(&google(&["x"]), &google(&["y", "x"])));
        assert!(!conflicting(&google(&["x"]), &[]));
    }

    #[test]
    fn an_ambiguous_place_resolves_nothing() {
        let place = |status| {
            vec![PlaceRef {
                source: PlaceSource::Overture,
                place_id: "o".into(),
                rank: 1,
                status,
            }]
        };
        let confident = place(PlaceStatus::Confident);
        assert_eq!(same_place(&confident, &confident), Some(PlaceSource::Overture));
        assert_eq!(same_place(&confident, &place(PlaceStatus::Ambiguous)), None);
    }
}
