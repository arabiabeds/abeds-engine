//! The chain names suppliers append to a hotel's own name: "voco Makkah" and "voco Makkah by IHG"
//! are one hotel, which one supplier labels with its operator.
//!
//! Only the floors for equal names read a name without its chain. Every other signal reads the
//! whole name.

/// "DoubleTree by Hilton" is a brand, not a hotel with a suffix: this many words must remain.
const CORE_MIN: usize = 2;

/// Operators that follow "by", or stand in "an ... hotel".
const OWNERS: &[&[&str]] = &[
    &["ihg"],
    &["ihg", "hotels"],
    &["ihg", "hotels", "resorts"],
    &["marriott"],
    &["marriott", "international"],
    &["marriott", "bonvoy"],
    &["hilton"],
    &["hilton", "worldwide"],
    &["hyatt"],
    &["wyndham"],
    &["accor"],
    &["radisson"],
    &["melia"],
    &["rotana"],
    &["millennium"],
    &["best", "western"],
    &["choice", "hotels"],
    &["minor", "hotels"],
    &["louvre", "hotels"],
    &["barcelo"],
    &["sofitel"],
    &["meininger"],
];

/// Soft brands: who markets the hotel, not which building it is.
const COLLECTIONS: &[&[&str]] = &[
    &["autograph", "collection"],
    &["curio", "collection"],
    &["tapestry", "collection"],
    &["tribute", "portfolio"],
    &["luxury", "collection"],
    &["trademark", "collection"],
    &["ascend", "hotel", "collection"],
    &["ascend", "collection"],
    &["unbound", "collection"],
    &["vignette", "collection"],
    &["registry", "collection"],
    &["handwritten", "collection"],
    &["radisson", "individuals"],
    &["mgallery"],
    &["mgallery", "hotel", "collection"],
    &["mgallery", "collection"],
    &["lxr", "hotels", "resorts"],
];

/// `words` without its trailing chain names: "Curio Collection by Hilton" goes in two cuts.
///
/// Nothing is cut elsewhere: "Hampton by Hilton Dubai" keeps every word.
pub(super) fn brand_core<'a, 'w>(mut words: &'a [&'w str]) -> &'a [&'w str] {
    while let Some(rest) = cut(words).filter(|rest| rest.len() >= CORE_MIN) {
        words = rest;
    }
    words
}

/// One chain name off the end, whichever form it is written in.
fn cut<'a, 'w>(words: &'a [&'w str]) -> Option<&'a [&'w str]> {
    by_owner(words)
        .or_else(|| an_owners_hotel(words))
        .or_else(|| collection(words))
}

/// "... by IHG"
fn by_owner<'a, 'w>(words: &'a [&'w str]) -> Option<&'a [&'w str]> {
    let mut before = OWNERS.iter().filter_map(|owner| words.strip_suffix(*owner));
    before.find_map(|rest| rest.strip_suffix(&["by"]).filter(|rest| !rest.is_empty()))
}

/// "... an IHG Hotel", "... a Tribute Portfolio Resort"
fn an_owners_hotel<'a, 'w>(words: &'a [&'w str]) -> Option<&'a [&'w str]> {
    let (&"hotel" | &"hotels" | &"resort" | &"property", words) = words.split_last()? else {
        return None;
    };
    let labels = OWNERS.iter().chain(COLLECTIONS);
    let mut before = labels.filter_map(|label| words.strip_suffix(*label));
    before.find_map(|rest| match rest.split_last()? {
        (&"a" | &"an", rest) if !rest.is_empty() => Some(rest),
        _ => None,
    })
}

/// "..., Autograph Collection", "... The Luxury Collection"
fn collection<'a, 'w>(words: &'a [&'w str]) -> Option<&'a [&'w str]> {
    let mut before = COLLECTIONS.iter().filter_map(|label| words.strip_suffix(*label));
    let rest = before.find(|rest| !rest.is_empty())?;
    Some(rest.strip_suffix(&["the"]).unwrap_or(rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core(name: &str) -> String {
        brand_core(&name.split(' ').collect::<Vec<_>>()).join(" ")
    }

    #[test]
    fn suffixes_are_cut_until_none_is_left() {
        assert_eq!(core("voco makkah by ihg"), "voco makkah");
        assert_eq!(core("hotel x y curio collection by hilton"), "hotel x y");
        assert_eq!(core("royal palm the luxury collection"), "royal palm");
        assert_eq!(core("royal palm an ihg hotel"), "royal palm");
    }

    #[test]
    fn a_brand_that_is_the_name_stays() {
        assert_eq!(core("doubletree by hilton"), "doubletree by hilton");
        assert_eq!(core("hampton by hilton dubai"), "hampton by hilton dubai");
    }
}
