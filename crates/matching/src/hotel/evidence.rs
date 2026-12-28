//! Which of its signals decides about a pair.

use super::signal::Signal;

/// The signals that decide alone, the strongest first. A code settles a pair whatever else was found. A conflict of units
/// and a missing position hold a pair down whatever else was found: what they overturned stays among its signals, so they
/// come before it.
const DECISIVE: [Signal; 9] = [
    Signal::ExternalCode,
    Signal::SourceRef,
    Signal::Giata,
    Signal::UnitConflict,
    Signal::NoCoordinates,
    Signal::IdenticalNameClose,
    Signal::AddressCorroborated,
    Signal::PhoneCorroborated,
    Signal::Conclusive,
];

/// What decided about a pair: one signal, or the mean of all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvidenceClass(Option<Signal>);

impl EvidenceClass {
    /// The class of a pair that is stored with these signals.
    pub fn of(signals: &[impl AsRef<str>]) -> Self {
        let carries = |label: &str| signals.iter().any(|signal| signal.as_ref() == label);
        Self(DECISIVE.into_iter().find(|signal| carries(signal.label())))
    }

    pub fn parse(label: &str) -> Option<Self> {
        let mut classes = DECISIVE.into_iter().map(Some).chain([None]).map(Self);
        classes.find(|class| class.label() == label)
    }

    pub fn label(self) -> &'static str {
        self.0.map_or("blend", Signal::label)
    }

    /// The signal a pair of this class carries. None decided about a blend.
    pub fn signal(self) -> Option<&'static str> {
        self.0.map(Signal::label)
    }

    /// The signals a pair of this class does not carry, because each of them would have decided first.
    pub fn stronger(self) -> Vec<&'static str> {
        let stronger = DECISIVE.into_iter().take_while(|signal| Some(*signal) != self.0);
        stronger.map(Signal::label).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strongest_signal_decides() {
        assert_eq!(EvidenceClass::of(&["conclusive", "name", "giata"]).label(), "giata");
        assert_eq!(
            EvidenceClass::of(&["conclusive", "unit_conflict"]).label(),
            "unit_conflict"
        );
        assert_eq!(EvidenceClass::of(&["name", "city"]).label(), "blend");
    }

    #[test]
    fn a_class_is_told_by_what_it_carries_and_what_it_does_not() {
        let giata = EvidenceClass::parse("giata").unwrap();
        assert_eq!(
            (giata.signal(), giata.stronger()),
            (Some("giata"), vec!["external_code", "source_ref"])
        );

        let blend = EvidenceClass::parse("blend").unwrap();
        assert_eq!((blend.signal(), blend.stronger().len()), (None, DECISIVE.len()));

        assert_eq!(EvidenceClass::parse("name"), None);
    }
}
