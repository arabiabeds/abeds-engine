//! Building footprints. One building is not one hotel: a tower can hold many, so a shared footprint
//! only supports a pair that other evidence already holds.

/// The building footprint a property's position lies in.
#[derive(Clone, Debug)]
pub struct Building {
    pub source: String,
    pub id: String,
    /// The footprint holds several properties of one supplier, so lying in it says nothing about
    /// which of them a record is.
    pub complex: bool,
}

impl Building {
    /// An id is only known within its source.
    pub(super) fn same(&self, other: &Self) -> bool {
        self.id == other.id && self.source == other.source
    }
}
