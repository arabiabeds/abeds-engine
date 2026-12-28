//! Which supplier wins when two sell the same room at the same price.

use hashbrown::HashMap;

/// The priority of a supplier nobody ranked.
const DEFAULT: i32 = 100;

/// Our own ranking of the suppliers; the lower number wins. It only breaks ties and never beats a
/// better price.
#[derive(Clone, Debug, Default)]
pub struct SupplierPriority {
    by_code: HashMap<String, i32>,
}

impl SupplierPriority {
    pub fn new<'a>(ranked: impl IntoIterator<Item = (&'a str, i32)>) -> Self {
        let by_code = ranked.into_iter().map(|(code, rank)| (code.to_owned(), rank));
        Self {
            by_code: by_code.collect(),
        }
    }

    pub(crate) fn of(&self, supplier_code: &str) -> i32 {
        self.by_code.get(supplier_code).copied().unwrap_or(DEFAULT)
    }
}
