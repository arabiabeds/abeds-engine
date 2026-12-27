//! The derived attributes a hotel or room is filtered by: amenities, themes and tags.
//!
//! A value exists only when the supplier's own content or a returned rate states it. Nothing is
//! filled with a default or read from the hotel's name; without a signal the list is empty.
//!
//! The content pages show the same amenities, themes and tags, so a hotel reads the same there as in a
//! search.

use std::cell::RefCell;

use hashbrown::HashMap;

use crate::Text;
use crate::answer::Amenity;
use crate::text::lower_case;
use crate::vocabulary::{LABELS, RULES};

/// The icon of a name outside the vocabulary.
pub const FALLBACK: &str = "dot";

/// The star from which a hotel has the tag "Top Rated" and the theme "Luxury".
const TOP_RATED_STAR: f64 = 4.5;

thread_local! {
    // The names come from ingested content, about 3,000 distinct ones, never from a request, so no
    // caller can grow this map. One map per thread needs no lock.
    static KEYS: RefCell<HashMap<Box<str>, Option<&'static str>>> = RefCell::default();
}

/// The vocabulary key of a supplier's amenity name, or `None` outside the vocabulary. Remembered
/// per name, because a name that matches nothing is compared with every rule.
pub fn key(name: &str) -> Option<&'static str> {
    KEYS.with_borrow_mut(|keys| match keys.get(name) {
        Some(key) => *key,
        None => {
            let key = find_key(name);
            keys.insert(name.into(), key);
            key
        }
    })
}

fn find_key(name: &str) -> Option<&'static str> {
    let name = normalize(name);
    if name.is_empty() {
        return None;
    }
    // With a space at both ends, a word at the start or the end of the name is a whole word too.
    let padded = format!(" {name} ");
    let has_word = |word: &str| padded.contains(&format!(" {word} ")) || padded.contains(&format!(" {word}s "));
    RULES
        .iter()
        .find(|rule| {
            rule.phrases.iter().any(|phrase| name.contains(phrase)) || rule.words.iter().any(|word| has_word(word))
        })
        .map(|rule| rule.key)
}

/// Lower-cases and turns every run of other characters into one space. Only `a` to `z` and digits
/// belong to a word, so an accented letter splits it.
fn normalize(name: &str) -> String {
    let lower = lower_case(name);
    let words = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

fn label(key: &'static str) -> &'static str {
    LABELS
        .iter()
        .find(|(k, _)| *k == key)
        .map_or("Other", |(_, label)| label)
}

fn known(key: &'static str) -> Amenity<'static> {
    Amenity {
        code: key,
        name: label(key),
        icon: key,
    }
}

/// A hotel's amenities: vocabulary entries only, so the facet stays a short stable list.
pub(crate) fn hotel_amenities(names: &[Text]) -> Vec<Amenity<'static>> {
    hotel_keys(names).into_iter().map(known).collect()
}

fn hotel_keys(names: impl IntoIterator<Item: AsRef<str>>) -> Vec<&'static str> {
    let mut keys: Vec<_> = names.into_iter().filter_map(|name| key(name.as_ref())).collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// A room's amenities: names outside the vocabulary stay, because they are real content and no facet
/// counts them.
pub(crate) fn room_amenities(names: &[Text]) -> Vec<Amenity<'_>> {
    let names = names.iter().filter(|name| !name.trim().is_empty());
    let mut amenities: Vec<_> = names.map(|name| amenity(name)).collect();
    amenities.sort_unstable();
    amenities.dedup();
    amenities
}

/// An amenity under the vocabulary. A name outside it is shown as it is, under the fallback icon.
pub fn amenity(name: &str) -> Amenity<'_> {
    match key(name) {
        Some(key) => known(key),
        None => Amenity {
            code: FALLBACK,
            name: name.trim(),
            icon: FALLBACK,
        },
    }
}

/// The themes that a hotel's amenities, star and category are evidence of, in alphabetical order.
/// The theme "Luxury" follows from the star, the tag of the same name from the price.
pub fn themes(amenity_names: impl IntoIterator<Item: AsRef<str>>, category_name: &str, star: f64) -> Vec<&'static str> {
    let mut themes: Vec<_> = hotel_keys(amenity_names).into_iter().filter_map(theme).collect();
    if star >= TOP_RATED_STAR {
        themes.push("Luxury");
    }
    let category = lower_case(category_name);
    let is = |words: &[&str]| words.iter().any(|word| category.contains(word));
    // The first match wins: a villa resort is a resort.
    if is(&["resort"]) {
        themes.push("Resort");
    } else if is(&["apartment", "condo", "villa", "vacation home"]) {
        themes.push("Long Stay");
    } else if is(&["hostel"]) {
        themes.push("Budget");
    }
    themes.sort_unstable();
    themes.dedup();
    themes
}

/// The theme an amenity is evidence of; most are evidence of none.
fn theme(key: &'static str) -> Option<&'static str> {
    Some(match key {
        "beachfront" | "beach" => "Beachfront",
        "spa" | "hammam" | "sauna" => "Spa Retreat",
        "kids-club" | "playground" | "babysitting" | "family" => "Family Friendly",
        "business-center" | "meeting-room" => "Business",
        "casino" | "nightclub" => "Nightlife",
        "golf" | "tennis" => "Golf & Sport",
        "adults-only" => "Adults Only",
        "all-inclusive" => "All Inclusive",
        _ => return None,
    })
}

/// The tags that follow from a hotel's star and its returned rates.
///
/// The price limits apply to the nightly price in the requested currency, whichever that is. A
/// price of 0 means that there is none, so it is no great value.
pub fn hotel_tags(star: f64, nightly: f64, free_cancellation: bool, instant: bool) -> Vec<&'static str> {
    // In alphabetical order, which is the order of the answer.
    let mut tags = Vec::new();
    if free_cancellation {
        tags.push("Free Cancellation");
    }
    if nightly > 0.0 && nightly <= 120.0 {
        tags.push("Great Value");
    }
    if instant {
        tags.push("Instant Confirmation");
    }
    if nightly >= 400.0 {
        tags.push("Luxury");
    }
    if star >= TOP_RATED_STAR {
        tags.push("Top Rated");
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_map_to_the_vocabulary() {
        assert_eq!(key("Free WiFi"), Some("wifi"));
        assert_eq!(key("Outdoor swimming POOLS"), Some("pool"));
        assert_eq!(key("Spare keys"), None);
        assert_eq!(normalize("  Wi-Fi (free) "), "wi fi free");
    }

    #[test]
    fn a_room_keeps_names_outside_the_vocabulary() {
        let names: Vec<Text> = ["Free WiFi", "wifi", " Spare keys ", " "].map(Text::from).into();
        let got: Vec<_> = room_amenities(&names).into_iter().map(|a| (a.code, a.name)).collect();
        assert_eq!(got, [("dot", "Spare keys"), ("wifi", label("wifi"))]);
        assert_eq!(hotel_amenities(&names).len(), 1);
    }
}
