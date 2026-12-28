//! A room name without the board a supplier writes into it: "Deluxe Room - FIT BB" and "Deluxe
//! Room" are one room sold two ways, and the board belongs to the rate.

/// Trailing phrases that name a board or a rate condition. Words that look like one but name a
/// product are left out on purpose: "Female Only", "Single Use".
const RATE_PHRASES: &[&[&str]] = &[
    &["room", "only"],
    &["roomonly"],
    &["ro"],
    &["bb"],
    &["hb"],
    &["fb"],
    &["ai"],
    &["rb"],
    &["cp"],
    &["map"],
    &["fit"],
    &["bfr"],
    &["prepaid"],
    &["pre", "paid"],
    &["non", "refundable"],
    &["nonrefundable"],
    &["nrf"],
    &["refundable"],
    &["breakfast"],
    &["bed", "and", "breakfast"],
    &["bed", "breakfast"],
    &["b", "b"],
    &["breakfast", "included"],
    &["breakfast", "not", "included"],
    &["no", "breakfast"],
    &["without", "breakfast"],
    &["half", "board"],
    &["full", "board"],
    &["all", "inclusive"],
    &["ultra", "all", "inclusive"],
    &["board"],
];

/// The base of a normalised name; empty when it holds nothing but a board and filler words. An
/// empty base belongs to no group, or every "Room Only" of a hotel would be one room.
pub(super) fn base_name(name: &str) -> String {
    let words: Vec<&str> = name.split_ascii_whitespace().collect();
    let mut rest = words.as_slice();
    // The first phrase that fits is cut, so "bed and breakfast" loses "breakfast" and then "and".
    while let Some(cut) = RATE_PHRASES.iter().find_map(|phrase| rest.strip_suffix(*phrase)) {
        rest = cut;
        while let [before @ .., last] = rest
            && !before.is_empty()
            && is_left_dangling(last)
        {
            rest = before;
        }
    }
    let kept: Vec<&str> = rest.iter().copied().filter(|word| !is_filler(word)).collect();
    kept.join(" ")
}

/// Words that led up to a board: "with free hot breakfast". They only go where a board was cut
/// behind them, so "Villa Plus" keeps its "plus".
fn is_left_dangling(word: &str) -> bool {
    matches!(
        word,
        "with" | "incl" | "including" | "includes" | "and" | "plus" | "free" | "hot" | "full"
    ) || matches!(
        word,
        "continental" | "buffet" | "american" | "english" | "daily" | "complimentary"
    )
}

/// Words suppliers add or drop at will, wherever they stand: "Double Room with Balcony", "Double
/// Room Balcony".
fn is_filler(word: &str) -> bool {
    matches!(word, "room" | "rooms" | "rm" | "with")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_board_and_the_filler_words_go() {
        assert_eq!(base_name("deluxe room fit bb"), "deluxe");
        assert_eq!(base_name("superior room with free hot breakfast"), "superior");
        assert_eq!(base_name("double room with balcony"), "double balcony");
        assert_eq!(base_name("room only"), "");
    }

    #[test]
    fn words_that_name_a_product_stay() {
        assert_eq!(base_name("dorm bed female only"), "dorm bed female only");
    }
}
