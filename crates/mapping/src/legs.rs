//! Which suppliers are held against each other.
//!
//! Nobody keeps a list of them. A supplier takes part from its first hotel on, so that a new one cannot be forgotten.

use std::fmt;
use std::str::FromStr;

use abeds_db::{Error, Result, suppliers};

/// The suppliers that all others are held against, the best one first: nobody describes a hotel as reliably as Expedia,
/// then come Juniper and HyperGuest.
const ANCHORS: [&str; 3] = ["expedia", "juniper", "hyperguest"];

/// From which supplier to which one a job looks, by their codes. Written `juniper/expedia`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    pub source: String,
    pub target: String,
}

/// The legs that a run goes over.
#[derive(Clone, Debug)]
pub enum Legs {
    /// Every supplier that has hotels against every other one.
    All,
    /// Those of them that this supplier is part of.
    Of(String),
    These(Vec<Leg>),
}

impl Legs {
    /// A supplier without a hotel is an error. A code that is mistyped would pass for a finished run otherwise.
    pub(crate) async fn read(&self) -> Result<Vec<Leg>> {
        if let Self::These(legs) = self {
            return Ok(legs.clone());
        }
        let codes = suppliers::with_hotels().await?;
        let mut legs = between(&codes);
        if let Self::Of(supplier) = self {
            if !codes.contains(supplier) {
                let codes = codes.join(", ");
                return Err(Error::msg(format!(
                    "the supplier \"{supplier}\" has no hotels, only these have some: {codes}"
                )));
            }
            legs.retain(|leg| leg.involves(supplier));
        }
        Ok(legs)
    }
}

/// Every supplier against every other one, each two of them once. That is enough, because a pair is the same one from both
/// sides.
///
/// The one that comes later in the order is the source: a run looks up every hotel of the source, and the anchors have the
/// most. From Juniper to Expedia it looks up 93,000 hotels, the other way round 761,000 for the same pairs.
pub(crate) fn between(codes: &[impl AsRef<str>]) -> Vec<Leg> {
    let rank = |code: &str| {
        ANCHORS
            .iter()
            .position(|anchor| *anchor == code)
            .unwrap_or(ANCHORS.len())
    };
    let mut codes: Vec<&str> = codes
        .iter()
        .map(AsRef::as_ref)
        .filter(|code| !code.is_empty())
        .collect();
    codes.sort_unstable_by_key(|code| (rank(code), *code));
    codes.dedup();
    let mut legs = Vec::new();
    for (at, source) in codes.iter().enumerate() {
        legs.extend(codes[..at].iter().map(|target| Leg {
            source: (*source).to_owned(),
            target: (*target).to_owned(),
        }));
    }
    legs
}

impl Leg {
    pub(crate) fn involves(&self, supplier: &str) -> bool {
        self.source == supplier || self.target == supplier
    }
}

impl fmt::Display for Leg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.source, self.target)
    }
}

impl FromStr for Leg {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text.split('/').map(str::trim).collect::<Vec<_>>()[..] {
            [source, target] if source.is_empty() || target.is_empty() => {
                Err(format!("\"{text}\" does not name two suppliers"))
            }
            [source, target] if source == target => Err(format!("\"{text}\" holds a supplier against itself")),
            [source, target] => Ok(Self {
                source: source.to_owned(),
                target: target.to_owned(),
            }),
            _ => Err(format!("\"{text}\" is not written as source/target")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(legs: &[Leg]) -> String {
        Vec::from_iter(legs.iter().map(Leg::to_string)).join(",")
    }

    #[test]
    fn a_leg_is_two_different_suppliers() {
        let leg: Leg = " juniper / expedia ".parse().unwrap();
        assert_eq!(leg.to_string(), "juniper/expedia");
        for wrong in ["", "juniper", "juniper/", "juniper/juniper", "a/b/c"] {
            assert!(wrong.parse::<Leg>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_supplier_that_nobody_has_named_is_held_against_all_others() {
        let legs = between(&["iolx3", "juniper", "expedia", "iol", "hyperguest", "iol", ""]);
        let all = "juniper/expedia,hyperguest/expedia,hyperguest/juniper,iol/expedia,iol/juniper,iol/hyperguest,\
                   iolx3/expedia,iolx3/juniper,iolx3/hyperguest,iolx3/iol";
        assert_eq!(written(&legs), all);

        let mut legs = between(&["expedia", "newcomer", "juniper"]);
        legs.retain(|leg| leg.involves("newcomer"));
        assert_eq!(written(&legs), "newcomer/expedia,newcomer/juniper");
        assert!(between(&["expedia"]).is_empty());
    }
}
