//! One Arabic name reaches us in several Latin spellings: "Al Ayam" and "Alayam", "Takhasusi" and
//! "Takhasussi", "Taibah" and "Taiba", or with an Arabic copy of itself appended.
//!
//! The folded form is one more reading of a name and never replaces the plain one, on which the
//! thresholds were measured.

use crate::text::is_letter;

/// How many letters must remain once a glued article is cut: "elaf" and "alba" keep theirs. Here
/// and below lengths are in bytes, as Go counts them.
const STEM_MIN: usize = 4;

/// The consonants whose article is written assimilated: "as salam", "ar rawda".
const SUN_LETTERS: &[u8] = b"tdrzsnl";

/// The words of a normalised name in the one spelling both sides are compared in.
///
/// The steps run in this order, and each reads what the one before it left:
///
/// 1. an Arabic copy of a Latin name goes;
/// 2. an article goes, whether it stands alone or is glued to its word;
/// 3. doubled letters become one: "takhasussi", "makkah";
/// 4. a final "ah" loses its h: "taibah", "madinah";
/// 5. the spellings still apart are looked up in a table.
///
/// Only an empty name folds to nothing: a last word is never an article, so "al" alone stays.
pub(super) fn fold_name(words: &[&str]) -> Vec<String> {
    let words = without_arabic_copy(words);
    let mut folded = Vec::with_capacity(words.len());
    for (i, word) in words.iter().enumerate() {
        let next = words.get(i + 1);
        if next.is_some_and(|next| is_article(word, next)) {
            continue;
        }
        let mut word = collapse_doubles(without_article(word));
        // The taa marbuta, which some suppliers write and others leave out.
        if word.len() >= 4 && word.ends_with("ah") {
            word.pop();
        }
        folded.push(variant(&word).map_or(word, str::to_owned));
    }
    folded
}

/// The words without Arabic script, when Latin letters remain. Compared with a side that has the
/// Latin name only, the copy would read as a row of rare words that contradict. A name written in
/// Arabic alone keeps its script.
fn without_arabic_copy(words: &[&str]) -> Vec<String> {
    let has = |test: fn(char) -> bool| words.iter().any(|word| word.contains(test));
    let mixed = has(is_arabic) && has(|c| c.is_ascii_alphabetic());
    let kept = words.iter().map(|word| match mixed {
        true => word.replace(is_arabic, ""),
        false => word.to_string(),
    });
    kept.filter(|word| !word.is_empty()).collect()
}

fn is_arabic(c: char) -> bool {
    matches!(c, '\u{600}'..='\u{6FF}' | '\u{750}'..='\u{77F}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

/// Whether `word` is an article of its own in front of `next`.
fn is_article(word: &str, next: &str) -> bool {
    match word.as_bytes() {
        b"al" | b"el" | b"ul" => true,
        [b'a', sun] => SUN_LETTERS.contains(sun) && next.as_bytes()[0] == *sun,
        _ => false,
    }
}

/// `word` without an article glued to its front: "alayam", "assalam". A glued "ul" stays, because
/// "ultra" and "ulysses" are words.
fn without_article(word: &str) -> &str {
    let glued = match word.as_bytes() {
        [b'a' | b'e', b'l', ..] => true,
        [b'a', sun, second, ..] => SUN_LETTERS.contains(sun) && second == sun,
        _ => false,
    };
    if glued && word.len() >= 2 + STEM_MIN {
        &word[2..]
    } else {
        word
    }
}

/// Every run of one repeated letter becomes one letter. "1001" keeps its digits.
fn collapse_doubles(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut previous = None;
    for c in word.chars() {
        if previous != Some(c) || !is_letter(c) {
            out.push(c);
        }
        previous = Some(c);
    }
    out
}

/// The spellings the steps above leave apart. The keys are words those steps have been through:
/// "mecca" arrives here as "meca" and "makkah" as "maka", so a key with a doubled letter or a final
/// "ah" would never be found.
fn variant(word: &str) -> Option<&'static str> {
    Some(match word {
        "meca" | "meka" => "maka",
        "medina" => "madina",
        "tayba" | "teiba" => "taiba",
        "borj" => "burj",
        "funduq" | "fundq" | "funduk" | "fondok" | "otel" => "hotel",
        "qaser" | "kasr" | "kasar" => "qasr",
        "eiman" | "eman" => "iman",
        "jida" => "jeda",
        "riyadh" => "riyad",
        "harem" => "haram",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(name: &str) -> String {
        fold_name(&name.split(' ').collect::<Vec<_>>()).join(" ")
    }

    #[test]
    fn articles_go_and_short_stems_stay() {
        assert_eq!(fold("al ayam"), "ayam");
        assert_eq!(fold("alayam"), "ayam");
        assert_eq!(fold("ar rawda assalam"), "rawda salam");
        assert_eq!(fold("elaf alba"), "elaf alba");
        assert_eq!(fold("dar al"), "dar al");
    }

    #[test]
    fn spellings_meet_in_one_form() {
        assert_eq!(fold("takhasussi taibah"), "takhasusi taiba");
        assert_eq!(fold("mecca"), fold("makkah"));
        assert_eq!(fold("1001 nights"), "1001 nights");
    }

    #[test]
    fn an_arabic_copy_is_dropped_only_beside_latin_letters() {
        assert_eq!(fold("ayam فندق"), "ayam");
        assert_eq!(fold("فندق"), "فندق");
    }
}
