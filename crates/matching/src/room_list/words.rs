//! The vocabulary of room names.

use std::collections::HashSet;
use std::sync::LazyLock;

/// The words every catalogue uses in room names: never distinctive, and no wing on their own. Some
/// are also read as facets; they stand here for the names in which no facet reads them.
static COMMON: LazyLock<HashSet<&str>> = LazyLock::new(|| set(include_str!("common_words.txt")));

/// The words at least 150 properties carry, counted over the rooms of every supplier. One of them,
/// such as "panoramic" or "sunset", names a kind of room and not a building.
static FREQUENT: LazyLock<HashSet<&str>> = LazyLock::new(|| set(include_str!("frequent_words.txt")));

fn set(words: &'static str) -> HashSet<&'static str> {
    words.split_ascii_whitespace().collect()
}

pub(super) fn is_common(word: &str) -> bool {
    COMMON.contains(word)
}

pub(super) fn is_frequent(word: &str) -> bool {
    FREQUENT.contains(word)
}

/// Common words that still name a wing: "East Wing", "Main Building".
pub(super) fn names_a_wing(word: &str) -> bool {
    matches!(
        word,
        "main" | "new" | "old" | "east" | "west" | "north" | "south" | "garden" | "pool" | "annex" | "annexe"
    )
}

/// The views every coast or city has. Two hotels that share one have nothing in common.
pub(super) fn is_common_view(word: &str) -> bool {
    matches!(
        word,
        "city" | "sea" | "ocean" | "beach" | "garden" | "pool" | "mountain" | "park" | "courtyard" | "street"
    ) || matches!(
        word,
        "lake" | "river" | "golf" | "landmark" | "inner" | "outside" | "interior" | "exterior" | "road" | "no"
    )
}

/// The words that rank one room above another.
pub(super) fn is_class(word: &str) -> bool {
    matches!(
        word,
        "standard" | "superior" | "deluxe" | "executive" | "premium" | "premier" | "economy" | "budget" | "basic"
    ) || matches!(
        word,
        "classic" | "junior" | "presidential" | "royal" | "family" | "club" | "luxury" | "comfort" | "business"
    ) || matches!(word, "ambassador" | "honeymoon" | "grand" | "signature" | "elite")
}

/// How many guests a word says a room takes.
pub(super) fn capacity(word: &str) -> Option<u8> {
    Some(match word {
        "single" => 1,
        "double" | "twin" => 2,
        "triple" => 3,
        "quadruple" => 4,
        "quintuple" => 5,
        "sextuple" => 6,
        _ => return None,
    })
}

/// The full words of a shorthand suppliers write into room names. One can stand for two: "hv" is a
/// "haram view". Plurals and spelled numbers are brought to one form here too.
pub(super) fn expand(word: &str) -> Option<&'static [&'static str]> {
    Some(match word {
        "dbl" | "dble" => &["double"],
        "twn" => &["twin"],
        "sgl" | "sng" | "sngl" => &["single"],
        "trp" | "tpl" | "trpl" | "trip" | "tripple" => &["triple"],
        "qd" | "qdr" | "quad" | "qdpl" | "quadrupple" => &["quadruple"],
        "quin" | "quint" => &["quintuple"],
        "std" | "stnd" | "stand" => &["standard"],
        "sup" | "supr" => &["superior"],
        "dlx" | "dlux" | "delux" => &["deluxe"],
        "exe" | "exec" => &["executive"],
        "prem" => &["premium"],
        "js" => &["junior", "suite"],
        "jr" | "jnr" => &["junior"],
        "ste" | "suites" => &["suite"],
        "fam" => &["family"],
        "apt" | "appt" | "apts" | "apartments" => &["apartment"],
        "br" | "bdr" | "bdrm" | "bedrooms" => &["bedroom"],
        "hv" => &["haram", "view"],
        "kv" => &["kaaba", "view"],
        "cv" => &["city", "view"],
        "sv" => &["sea", "view"],
        "kaba" | "kabah" | "kaabah" => &["kaaba"],
        "harram" | "alharam" => &["haram"],
        "studios" => &["studio"],
        "villas" => &["villa"],
        "chalets" => &["chalet"],
        "one" => &["1"],
        "two" => &["2"],
        "three" => &["3"],
        "four" => &["4"],
        "five" => &["5"],
        "six" => &["6"],
        "towers" => &["tower"],
        "wings" => &["wing"],
        _ => return None,
    })
}
