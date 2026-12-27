//! The kind of property a name states. A hotel and the apartments in the same building share the
//! door, the phone and the photographs, and are two properties.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PropertyType {
    Hostel,
    Villa,
    Camping,
    Guesthouse,
    Apartment,
    Hotel,
}

impl PropertyType {
    /// The type a normalised name states. The more specific word wins: "Bauhaus Budget Hotel -
    /// Hostel" is a hostel, "City Apartment Hotel" an apartment. The checks run from the specific
    /// to the general for that, and "hotel" is the last.
    pub(super) fn of(name: &str, words: &[&str]) -> Option<Self> {
        let word = |any: &[&str]| words.iter().any(|word| any.contains(word));
        let phrase = |any: &[&str]| any.iter().any(|phrase| name.contains(phrase));
        if word(&["hostel"]) {
            Some(Self::Hostel)
        } else if word(&["villa"]) {
            Some(Self::Villa)
        } else if word(&["camping"]) || phrase(&["holiday park", "caravan park", "campsite", "camp site"]) {
            Some(Self::Camping)
        } else if word(&["guesthouse", "pension", "homestay"])
            || phrase(&["guest house", "bed and breakfast"])
            // "B&B"
            || words.windows(2).any(|pair| pair == ["b", "b"])
        {
            Some(Self::Guesthouse)
        } else if phrase(&["apart", "appart", "apts"]) {
            // Anywhere in the name: "Appart'hôtel" is one word.
            Some(Self::Apartment)
        } else if word(&["hotel", "motel", "inn", "suites", "resort"]) {
            Some(Self::Hotel)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str) -> Option<PropertyType> {
        PropertyType::of(name, &name.split(' ').collect::<Vec<_>>())
    }

    #[test]
    fn the_specific_word_wins() {
        assert_eq!(of("bauhaus budget hotel hostel"), Some(PropertyType::Hostel));
        assert_eq!(of("odalys city apartment hotel"), Some(PropertyType::Apartment));
        assert_eq!(of("rose b b"), Some(PropertyType::Guesthouse));
        assert_eq!(of("cozy schoorl home"), None);
    }
}
