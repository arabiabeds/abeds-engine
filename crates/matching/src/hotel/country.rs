//! Whether two records are in one country. A disagreement holds a pair at 0.3, so a territory
//! that two suppliers file differently must not read as one.

use crate::text::uppercase;

/// A country code as the matcher compares it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Country(String);

impl Country {
    /// `None` when the supplier states none.
    pub(super) fn new(code: &str) -> Option<Self> {
        if code.is_empty() {
            return None;
        }
        Some(Self(match uppercase(code.trim()) {
            // One supplier files Hong Kong and Macau under China.
            code if matches!(code.as_str(), "HK" | "MO") => "CN".into(),
            code => code,
        }))
    }

    /// Whether "hotel" and "apartment" name one kind of property here. Saudi licensing files
    /// hotel apartments as furnished units, and suppliers call one property either.
    pub(super) fn files_apartments_as_hotels(&self) -> bool {
        self.0 == "SA"
    }
}
