//! Which of our own tax types a supplier's tax or fee is.
//!
//! Suppliers name their taxes in codes of their own ("sales_tax", "Municipality fee"). An operator
//! maps each name to one of our types once, and a customer then reads one wording whoever sold the
//! room. A name is matched whole and never guessed: a wrong type could promise that a fee is a tax.
//!
//! The names nobody has mapped are collected, so that an operator can find them:
//! [`TaxLabels::take_unmapped`].

use std::sync::{Mutex, PoisonError};

use hashbrown::{HashMap, HashSet};
use serde::Serialize;

use crate::Text;
use crate::text::lower_case;

/// How many different unmapped names are collected. They come from the suppliers, so their number has
/// no limit of its own.
const MAX_UNMAPPED: usize = 1000;

/// The mapping of all suppliers.
#[derive(Debug, Default)]
pub struct TaxLabels {
    /// By supplier code, then by the supplier's name; both in lower case.
    suppliers: HashMap<String, HashMap<String, TaxLabel>>,
    /// By supplier code.
    notices: HashMap<String, Text>,
    unmapped: Mutex<Unmapped>,
}

/// Unmapped names as pairs of supplier code and name.
#[derive(Debug, Default)]
struct Unmapped {
    seen: HashSet<(String, String)>,
    /// Those of them that nobody has taken yet.
    new: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaxLabel {
    /// The code of our type; empty while the name is not mapped.
    pub tax_type: Text,
    pub category: Text,
    pub text: TaxText,
}

/// What a customer reads for one of our types.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TaxText {
    pub en: Text,
    pub tr: Text,
}

impl TaxLabels {
    pub fn insert(&mut self, supplier_code: &str, name: &str, label: TaxLabel) {
        let names = self.suppliers.entry(key(supplier_code)).or_default();
        names.insert(key(name), label);
    }

    /// Names the legal text a supplier wants shown beside its taxes. It is a code and not the text,
    /// so that nobody learns from it which supplier it is.
    pub fn insert_notice(&mut self, supplier_code: &str, notice: &str) {
        self.notices.insert(key(supplier_code), notice.into());
    }

    /// Empty for a supplier that wants none.
    pub fn notice(&self, supplier_code: &str) -> &str {
        self.notices.get(&key(supplier_code)).map_or("", |notice| notice)
    }

    /// `None` for a name nobody has mapped.
    pub fn label(&self, supplier_code: &str, name: &str) -> Option<&TaxLabel> {
        self.suppliers.get(&key(supplier_code))?.get(&key(name))
    }

    /// Our type and category. A name that nobody has mapped yet has no type and the category
    /// `other`, and is shown in the supplier's own words.
    pub fn find(&self, supplier_code: &str, name: &str) -> (&str, &str) {
        if let Some(label) = self.label(supplier_code, name) {
            return (&label.tax_type, &label.category);
        }
        let (supplier_code, name) = (key(supplier_code), key(name));
        if !supplier_code.is_empty() && !name.is_empty() {
            let mut unmapped = self.unmapped.lock().unwrap_or_else(PoisonError::into_inner);
            let id = (supplier_code, name);
            if unmapped.seen.len() < MAX_UNMAPPED && !unmapped.seen.contains(&id) {
                unmapped.new.push(id.clone());
                unmapped.seen.insert(id);
            }
        }
        ("", "other")
    }

    /// The names nobody has mapped, as pairs of supplier code and name. Each one comes only once as
    /// long as this mapping is used.
    pub fn take_unmapped(&self) -> Vec<(String, String)> {
        let mut unmapped = self.unmapped.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut unmapped.new)
    }

    /// Whether both say the same. A mapping that did not change should stay
    /// in use, because a new one reports every unmapped name again.
    pub fn is_same(&self, other: &Self) -> bool {
        self.suppliers == other.suppliers && self.notices == other.notices
    }
}

fn key(text: &str) -> String {
    lower_case(text.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unmapped_name_is_reported_once() {
        let mut labels = TaxLabels::default();
        let city_tax = TaxLabel {
            tax_type: "city_tax".into(),
            category: "tax".into(),
            text: TaxText::default(),
        };
        labels.insert("Expedia", " City Tax ", city_tax);
        assert_eq!(labels.find("expedia", "CITY TAX"), ("city_tax", "tax"));
        assert_eq!(labels.find("juniper", "city tax"), ("", "other"));
        assert_eq!(labels.find("juniper", "City tax "), ("", "other"));
        labels.find("juniper", " ");
        assert_eq!(labels.take_unmapped(), [("juniper".to_owned(), "city tax".to_owned())]);
        labels.find("juniper", "city tax");
        assert!(labels.take_unmapped().is_empty());

        for n in 0..2 * MAX_UNMAPPED {
            labels.find("juniper", &n.to_string());
        }
        assert_eq!(labels.take_unmapped().len(), MAX_UNMAPPED - 1);
    }
}
