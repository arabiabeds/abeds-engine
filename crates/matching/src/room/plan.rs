//! The four passes over the rooms of one hotel.
//!
//! Every proposal joins two clusters that were apart when it was made, so a room never holds one
//! supplier twice, except where that supplier lists one room once per board or per seller.
//!
//! Rooms, names and clusters are always walked in order. The plan of a hotel is therefore the same
//! on every run, although one join can rule out another.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::ambiguity::{AmbiguousName, AmbiguousRoom};
use super::base_name::base_name;
use super::candidate::RoomCandidate;
use super::cluster::Clusters;
use super::proposal::{RoomClass, RoomProposal, RoomSignal};

/// The suppliers that list one room several times, HyperGuest once per board and Juniper once per
/// seller: several of their rooms may fold into one.
///
/// Expedia is not among them. Its rooms of one name are mostly different products.
const FOLD_SUPPLIERS: &[&str] = &["hyperguest", "juniper"];

/// A Juniper room carries the id of the Expedia room it was mapped from as its code.
const CODE_SOURCE: &str = "juniper";
const CODE_TARGET: &str = "expedia";
/// Shorter codes are a supplier's own and could equal another's by chance. Expedia's room ids have
/// six digits or more.
const CODE_MIN: usize = 6;

/// The room pairs an operator rejected. They are never proposed or merged again.
#[derive(Clone, Debug, Default)]
pub struct RejectedPairs(HashMap<String, HashSet<String>>);

impl RejectedPairs {
    fn contains(&self, a: &str, b: &str) -> bool {
        self.0.get(a.min(b)).is_some_and(|others| others.contains(a.max(b)))
    }
}

impl FromIterator<(String, String)> for RejectedPairs {
    fn from_iter<T: IntoIterator<Item = (String, String)>>(pairs: T) -> Self {
        let mut rejected: HashMap<String, HashSet<String>> = HashMap::new();
        for (a, b) in pairs {
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            rejected.entry(a).or_default().insert(b);
        }
        Self(rejected)
    }
}

/// Everything decided for one hotel.
#[derive(Debug, Default)]
pub(super) struct HotelPlan<'a> {
    /// In the order they were made: each is between two clusters that were apart at that time.
    pub proposals: Vec<RoomProposal<'a>>,
    pub ambiguous: Vec<AmbiguousName<'a>>,
    /// Base names not merged because a supplier holds them in rooms it may not fold.
    pub base_blocked: usize,
}

/// Plans every hotel of the candidates, in hotel order.
pub(super) fn plan_rooms<'a>(candidates: &'a [RoomCandidate<'a>], rejected: &RejectedPairs) -> Vec<HotelPlan<'a>> {
    let mut hotels: BTreeMap<&str, Vec<&RoomCandidate>> = BTreeMap::new();
    for candidate in candidates {
        let hotel_id = candidate.row.canonical_hotel_id.trim();
        if !hotel_id.is_empty() {
            hotels.entry(hotel_id).or_default().push(candidate);
        }
    }
    let plan = |(hotel_id, candidates): (&'a str, Vec<_>)| Planner::new(hotel_id, &candidates, rejected).plan();
    hotels.into_iter().map(plan).collect()
}

/// A canonical room: every name each of its suppliers gives it, and their codes.
struct Room<'a> {
    id: &'a str,
    names: Vec<RoomName<'a>>,
    codes: HashMap<&'a str, Vec<&'a str>>,
}

pub(super) struct RoomName<'a> {
    pub candidate: &'a RoomCandidate<'a>,
    pub base: String,
}

/// A cluster that holds a name, and the first of its rooms that does.
#[derive(Clone, Copy)]
struct Holder {
    root: usize,
    room: usize,
}

type CodeOwners<'a> = HashMap<&'a str, Vec<usize>>;

/// The passes over one hotel, the surest evidence first. Rooms are numbered in id order.
pub(super) struct Planner<'a, 'r> {
    hotel_id: &'a str,
    rooms: Vec<Room<'a>>,
    pub clusters: Clusters<'a>,
    rejected: &'r RejectedPairs,
    /// The clusters an ambiguous name is held by, which are left to an operator. By the root they
    /// had then: one that another name joins to a lower cluster afterwards is open again, as in Go.
    blocked: Vec<bool>,
    plan: HotelPlan<'a>,
}

impl<'a, 'r> Planner<'a, 'r> {
    fn new(hotel_id: &'a str, candidates: &[&'a RoomCandidate<'a>], rejected: &'r RejectedPairs) -> Self {
        let rooms = rooms_of(candidates);
        let suppliers = rooms
            .iter()
            .map(|room| room.names.iter().map(|name| name.candidate.supplier()).collect());
        Self {
            hotel_id,
            clusters: Clusters::new(suppliers),
            rejected,
            blocked: vec![false; rooms.len()],
            plan: HotelPlan::default(),
            rooms,
        }
    }

    fn plan(mut self) -> HotelPlan<'a> {
        self.exact_name_pass();
        self.room_code_pass();
        self.base_name_pass();
        self.similar_name_pass();
        self.plan
    }

    /// Joins the rooms that share a normalised name, unless a supplier holds it in two of them:
    /// nothing then says which of the two another supplier's room is.
    fn exact_name_pass(&mut self) {
        for (name, rooms) in self.rooms_by(|name| &name.candidate.normalized_name) {
            let holders = self.holders(&rooms);
            if holders.len() < 2 {
                continue;
            }
            let matches = |other: &RoomName| other.candidate.normalized_name == name;
            if self
                .holders_by_supplier(&holders)
                .values()
                .any(|holders| holders.len() > 1)
            {
                self.mark_ambiguous(&holders, matches);
            } else {
                self.merge_holders(RoomClass::ExactName, &holders, matches);
            }
        }
    }

    /// Reports the name and keeps the later passes off its rooms.
    fn mark_ambiguous(&mut self, holders: &[Holder], matches: impl Fn(&RoomName) -> bool) {
        let room = |holder: &Holder| AmbiguousRoom {
            candidate: self.name_of(holder.room, &matches),
            suppliers: self.clusters.suppliers(holder.root).clone(),
        };
        let rooms = holders.iter().map(room).collect();
        self.plan.ambiguous.push(AmbiguousName {
            hotel_id: self.hotel_id,
            rooms,
        });
        for holder in holders {
            self.blocked[holder.root] = true;
        }
    }

    /// Joins a Juniper room with the one Expedia room its codes name, when no other Juniper room
    /// names it.
    fn room_code_pass(&mut self) {
        let sources = self.code_owners(CODE_SOURCE);
        let targets = self.code_owners(CODE_TARGET);
        for root in 0..self.rooms.len() {
            if self.clusters.root(root) == root
                && self.clusters.suppliers(root).contains(CODE_SOURCE)
                && let Some(target) = self.code_target(root, &sources, &targets)
            {
                self.merge(
                    RoomClass::RoomCode,
                    root,
                    target,
                    vec![RoomSignal::Pass(RoomClass::RoomCode)],
                    |_| true,
                );
            }
        }
    }

    /// The rooms that carry each code of a supplier, leaving out the codes too short to trust.
    fn code_owners(&self, supplier: &str) -> CodeOwners<'a> {
        let mut owners = CodeOwners::new();
        for (at, room) in self.rooms.iter().enumerate() {
            for code in room
                .codes
                .get(supplier)
                .into_iter()
                .flatten()
                .filter(|code| code.len() >= CODE_MIN)
            {
                owners.entry(code).or_default().push(at);
            }
        }
        owners
    }

    /// The Expedia cluster a Juniper one is joined with. The link has to hold in both directions,
    /// and Juniper is the only supplier both may hold: it lists one room once per seller.
    fn code_target(&self, root: usize, sources: &CodeOwners, targets: &CodeOwners) -> Option<usize> {
        let target = self.linked(root, CODE_SOURCE, targets)?;
        let mutual = self.linked(target, CODE_TARGET, sources) == Some(root);
        let shares_another = self
            .clusters
            .shared(root, target)
            .any(|supplier| supplier != CODE_SOURCE);
        let blocked = self.blocked[root] || self.blocked[target];
        (mutual && !shares_another && !blocked && !self.is_rejected(root, target)).then_some(target)
    }

    /// The one other cluster that a supplier's codes in this one lead to; `None` when they lead to
    /// two.
    fn linked(&self, root: usize, supplier: &str, owners: &CodeOwners) -> Option<usize> {
        let mut linked = None;
        for &room in self.clusters.members(root) {
            let codes = self.rooms[room].codes.get(supplier).into_iter().flatten();
            for &owner in codes.filter_map(|code| owners.get(code)).flatten() {
                let other = self.clusters.root(owner);
                if other != root && linked.replace(other).is_some_and(|earlier| earlier != other) {
                    return None;
                }
            }
        }
        linked
    }

    /// Joins the rooms that share a base name. A supplier may hold it more than once only where it
    /// lists one room per board.
    ///
    /// A base name that a single supplier holds is passed over: this is about rooms of several.
    fn base_name_pass(&mut self) {
        for (base, rooms) in self.rooms_by(|name| &name.base) {
            let holders = self.holders(&rooms);
            let by_supplier = self.holders_by_supplier(&holders);
            if holders.len() < 2 || by_supplier.len() < 2 {
                continue;
            }
            let mut suppliers = by_supplier.iter();
            let foldable = suppliers.all(|(supplier, roots)| roots.len() < 2 || self.folds(supplier, &base, roots));
            if foldable && !holders.iter().any(|holder| self.blocked[holder.root]) {
                self.merge_holders(RoomClass::BaseName, &holders, |name| name.base == base);
            } else {
                self.plan.base_blocked += 1;
            }
        }
    }

    /// Whether a supplier's clusters with this base name are one room listed per board: at most one
    /// of them holds another supplier, and no full name repeats, which would be a duplicate listing.
    fn folds(&self, supplier: &str, base: &str, roots: &[usize]) -> bool {
        if !FOLD_SUPPLIERS.contains(&supplier) {
            return false;
        }
        let mut holder: HashMap<&str, usize> = HashMap::new();
        for &root in roots {
            let names = self
                .clusters
                .members(root)
                .iter()
                .flat_map(|&room| &self.rooms[room].names);
            for name in names.filter(|name| name.base == base && name.candidate.supplier() == supplier) {
                let earlier = holder.insert(&name.candidate.normalized_name, root);
                if earlier.is_some_and(|earlier| earlier != root) {
                    return false;
                }
            }
        }
        roots
            .iter()
            .filter(|&&root| self.clusters.suppliers(root).len() > 1)
            .count()
            <= 1
    }

    /// The rooms that carry each name, by a key of the name.
    fn rooms_by(&self, key: impl for<'n> Fn(&'n RoomName<'a>) -> &'n str) -> BTreeMap<String, BTreeSet<usize>> {
        let mut rooms: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for (at, room) in self.rooms.iter().enumerate() {
            for key in room.names.iter().map(&key).filter(|key| !key.is_empty()) {
                rooms.entry(key.to_owned()).or_default().insert(at);
            }
        }
        rooms
    }

    /// The clusters the rooms are in, by root.
    fn holders(&self, rooms: &BTreeSet<usize>) -> Vec<Holder> {
        let mut holders = BTreeMap::new();
        for &room in rooms {
            holders.entry(self.clusters.root(room)).or_insert(room);
        }
        holders.into_iter().map(|(root, room)| Holder { root, room }).collect()
    }

    fn holders_by_supplier(&self, holders: &[Holder]) -> BTreeMap<&'a str, Vec<usize>> {
        let mut roots: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for holder in holders {
            for &supplier in self.clusters.suppliers(holder.root) {
                roots.entry(supplier).or_default().push(holder.root);
            }
        }
        roots
    }

    /// Joins every cluster to the first, unless an operator rejected a pair across any two. One
    /// rejection keeps the whole group apart.
    fn merge_holders(&mut self, class: RoomClass, holders: &[Holder], matches: impl Fn(&RoomName) -> bool) {
        let rejected = |(at, holder): (usize, &Holder)| {
            holders[..at]
                .iter()
                .any(|earlier| self.is_rejected(earlier.root, holder.root))
        };
        let Some((first, others)) = holders.split_first() else {
            return;
        };
        if holders.iter().enumerate().any(rejected) {
            return;
        }
        for other in others {
            let mut signals = vec![RoomSignal::Pass(class)];
            if !self.clusters.are_disjoint(first.root, other.root) {
                signals.push(RoomSignal::BoardVariant);
            }
            self.merge(class, first.room, other.room, signals, &matches);
        }
    }

    /// Proposes a pair the pass is sure of, at a score of 1, and joins it.
    fn merge(
        &mut self,
        class: RoomClass,
        a: usize,
        b: usize,
        signals: Vec<RoomSignal>,
        matches: impl Fn(&RoomName) -> bool,
    ) {
        let same_supplier = !self.clusters.are_disjoint(self.clusters.root(a), self.clusters.root(b));
        let (name_a, name_b) = (self.name_of(a, &matches), self.name_of(b, &matches));
        let proposal = RoomProposal::new(self.hotel_id, class, name_a, name_b, 1.0, signals);
        self.plan.proposals.push(RoomProposal {
            same_supplier,
            ..proposal
        });
        self.clusters.join(a, b);
    }

    /// The first name of a room that matches: the one the room is shown by.
    fn name_of(&self, room: usize, matches: impl Fn(&RoomName) -> bool) -> &'a RoomCandidate<'a> {
        let names = &self.rooms[room].names;
        names.iter().find(|name| matches(name)).unwrap_or(&names[0]).candidate
    }

    /// Whether an operator rejected a pair of a member of each.
    pub(super) fn is_rejected(&self, a: usize, b: usize) -> bool {
        let ids = |root| self.clusters.members(root).iter().map(|&room| self.rooms[room].id);
        !self.rejected.0.is_empty() && ids(a).any(|a| ids(b).any(|b| self.rejected.contains(a, b)))
    }

    /// The names of every cluster that is not left to an operator, by root.
    pub(super) fn open_names(&self) -> BTreeMap<usize, Vec<&RoomName<'a>>> {
        let mut open: BTreeMap<usize, Vec<&RoomName>> = BTreeMap::new();
        for (at, room) in self.rooms.iter().enumerate() {
            let root = self.clusters.root(at);
            if !self.blocked[root] {
                open.entry(root)
                    .or_default()
                    .extend(room.names.iter().filter(|name| !name.base.is_empty()));
            }
        }
        open
    }

    /// Unlike [`merge`](Self::merge) this only records the pair; the caller joins the clusters.
    pub(super) fn propose_similar(
        &mut self,
        a: &'a RoomCandidate<'a>,
        b: &'a RoomCandidate<'a>,
        score: f64,
        signals: Vec<RoomSignal>,
    ) {
        let proposal = RoomProposal::new(self.hotel_id, RoomClass::SimilarName, a, b, score, signals);
        self.plan.proposals.push(proposal);
    }
}

/// The canonical rooms of a hotel in id order. A candidate without an id or a readable name is no
/// room.
fn rooms_of<'a>(candidates: &[&'a RoomCandidate<'a>]) -> Vec<Room<'a>> {
    let mut rooms: BTreeMap<&str, Room> = BTreeMap::new();
    for &candidate in candidates {
        let (id, name, supplier) = (candidate.room_id(), &candidate.normalized_name, candidate.supplier());
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let room = rooms.entry(id).or_insert_with(|| Room {
            id,
            names: Vec::new(),
            codes: HashMap::new(),
        });
        let known =
            |known: &RoomName| known.candidate.supplier() == supplier && known.candidate.normalized_name == *name;
        if !room.names.iter().any(known) {
            room.names.push(RoomName {
                candidate,
                base: base_name(name),
            });
        }
        room.codes.entry(supplier).or_default().extend(&candidate.codes);
    }
    rooms.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::super::candidate::{RoomRow, candidates};
    use super::*;

    fn row(supplier: &str, id: &str, name: &str, code: &str) -> RoomRow {
        RoomRow {
            canonical_hotel_id: "H".into(),
            canonical_room_id: id.into(),
            supplier_code: supplier.into(),
            name: name.into(),
            room_code: code.into(),
            ..Default::default()
        }
    }

    /// The ids and labels of what is proposed.
    fn proposed(rows: &[RoomRow], rejected: &[(&str, &str)]) -> Vec<(String, String, Vec<&'static str>)> {
        let rejected = rejected.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let candidates = candidates(rows);
        let proposals = plan_rooms(&candidates, &rejected)
            .into_iter()
            .flat_map(|plan| plan.proposals);
        let proposal = |p: RoomProposal| {
            (
                p.id_a.to_owned(),
                p.id_b.to_owned(),
                p.signals.iter().map(|signal| signal.label()).collect(),
            )
        };
        proposals.map(proposal).collect()
    }

    fn pair(a: &str, b: &str, signals: &[&'static str]) -> (String, String, Vec<&'static str>) {
        (a.into(), b.into(), signals.to_vec())
    }

    #[test]
    fn one_name_joins_every_supplier_that_uses_it() {
        let rows = [
            row("expedia", "3", "Deluxe Room", ""),
            row("juniper", "1", "DELUXE ROOM", ""),
            row("ratehawk", "2", "Deluxe-Room", ""),
        ];
        assert_eq!(
            proposed(&rows, &[]),
            [pair("1", "2", &["exact_name"]), pair("1", "3", &["exact_name"])]
        );
        // A rejected pair stops the whole group; what is left is a pair of similar names.
        assert_eq!(
            proposed(&rows, &[("3", "2")]),
            [pair("1", "2", &["similar_name", "class"])]
        );
    }

    #[test]
    fn a_name_one_supplier_holds_twice_proposes_nothing() {
        let rows = [
            row("expedia", "1", "Deluxe Room", ""),
            row("expedia", "2", "Deluxe Room", ""),
            row("juniper", "3", "Deluxe Room", ""),
        ];
        assert_eq!(proposed(&rows, &[]), []);
    }

    #[test]
    fn a_room_code_joins_rooms_whatever_their_names() {
        let mut rows = vec![
            row("juniper", "1", "Habitacion", "201234567"),
            row("expedia", "2", "Garden Villa", "201234567"),
        ];
        assert_eq!(proposed(&rows, &[]), [pair("1", "2", &["room_code"])]);
        rows.push(row("juniper", "3", "Another Name", "201234567"));
        assert_eq!(proposed(&rows, &[]), []);
    }

    #[test]
    fn board_variants_fold_into_the_room_of_another_supplier() {
        let rows = [
            row("expedia", "1", "Deluxe Room", ""),
            row("hyperguest", "2", "Deluxe Room BB", ""),
            row("hyperguest", "3", "Deluxe Room HB", ""),
        ];
        let expected = [
            pair("1", "2", &["base_name"]),
            pair("1", "3", &["base_name", "board_variant"]),
        ];
        assert_eq!(proposed(&rows, &[]), expected);
        let others = rows.map(|row| RoomRow {
            supplier_code: row.supplier_code.replace("hyperguest", "gimmonix"),
            ..row
        });
        assert_eq!(
            proposed(&others, &[]),
            [pair("1", "2", &["similar_name", "class", "contested"])]
        );
    }
}
