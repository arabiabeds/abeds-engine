//! The rooms of a hotel that are one room so far.

use std::collections::BTreeSet;

/// Which of a hotel's rooms the passes have joined so far. A cluster goes by its lowest room, so
/// the outcome does not depend on which side of a join comes first.
pub(super) struct Clusters<'a> {
    root: Vec<usize>,
    /// By root; a room that is no longer one keeps an empty entry.
    members: Vec<Vec<usize>>,
    suppliers: Vec<BTreeSet<&'a str>>,
}

impl<'a> Clusters<'a> {
    pub(super) fn new(suppliers: impl Iterator<Item = BTreeSet<&'a str>>) -> Self {
        let suppliers: Vec<_> = suppliers.collect();
        let rooms = 0..suppliers.len();
        Self {
            root: rooms.clone().collect(),
            members: rooms.map(|room| vec![room]).collect(),
            suppliers,
        }
    }

    /// The room its cluster goes by.
    pub(super) fn root(&self, room: usize) -> usize {
        self.root[room]
    }

    /// The rooms of a cluster, lowest first.
    pub(super) fn members(&self, root: usize) -> &[usize] {
        &self.members[root]
    }

    pub(super) fn suppliers(&self, root: usize) -> &BTreeSet<&'a str> {
        &self.suppliers[root]
    }

    /// The suppliers both clusters hold.
    pub(super) fn shared(&self, a: usize, b: usize) -> impl Iterator<Item = &'a str> {
        self.suppliers[a].intersection(&self.suppliers[b]).copied()
    }

    pub(super) fn are_disjoint(&self, a: usize, b: usize) -> bool {
        self.suppliers[a].is_disjoint(&self.suppliers[b])
    }

    /// Takes any two rooms, not only roots. A root read before may be none afterwards.
    pub(super) fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root[a], self.root[b]);
        if a == b {
            return;
        }
        let (root, absorbed) = (a.min(b), a.max(b));
        let rooms = std::mem::take(&mut self.members[absorbed]);
        for &room in &rooms {
            self.root[room] = root;
        }
        self.members[root].extend(rooms);
        self.members[root].sort_unstable();
        let suppliers = std::mem::take(&mut self.suppliers[absorbed]);
        self.suppliers[root].extend(suppliers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lowest_room_stays_the_root() {
        let mut clusters = Clusters::new(["x", "y", "z"].map(|s| BTreeSet::from([s])).into_iter());
        clusters.join(2, 1);
        clusters.join(1, 0);
        assert_eq!((clusters.root(2), clusters.members(0)), (0, &[0, 1, 2][..]));
        assert_eq!(clusters.suppliers(0).len(), 3);
    }
}
