//! How the matcher reads text.
//!
//! The Go service's rules character by character: its Unicode version and its one-to-one case
//! mappings. `str::to_lowercase` and `char::is_alphabetic` answer differently for `İ`, `Σ` and
//! combining marks, and the stored vocabularies were built with these. The one exception is the
//! upper case of Greek letters with an iota below, which only country and postal codes would meet.

mod tables;

/// Lower case, without accents or punctuation, words separated by one space.
///
/// An apostrophe is dropped rather than read as a space: "L'ancora" and "Lancora" are one name.
/// The letters and digits of every script stay, and only the accents `unaccented` lists go. An
/// accent written as a mark of its own is punctuation and separates two words.
pub fn normalize_name(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !matches!(c, '\'' | '’' | '`')) {
        let c = lower(c);
        if let Some(plain) = unaccented(c) {
            out.push_str(plain);
        } else if is_word(c) {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// The lower-cased words of `text`, accents kept. Unlike in [`normalize_name`] an apostrophe
/// separates two words, so the two must not be swapped: the room vocabularies are read with this
/// one.
pub(crate) fn words(text: &str) -> Vec<String> {
    lowercase(text)
        .split(|c| !is_word(c))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn lowercase(text: &str) -> String {
    text.chars().map(lower).collect()
}

pub(crate) fn uppercase(text: &str) -> String {
    text.chars().map(upper).collect()
}

/// Whether two texts are equal but for their case, as Go's `strings.EqualFold` answers.
pub(crate) fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.chars().map(fold_case).eq(b.chars().map(fold_case))
}

/// Whether `c` is a letter in the pinned Unicode version.
pub(crate) fn is_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || !c.is_ascii() && contains(tables::LETTERS, c)
}

/// Whether `c` belongs to a word: a letter or a decimal digit of any script.
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || !c.is_ascii() && (contains(tables::LETTERS, c) || contains(tables::DIGITS, c))
}

/// Whether one of the sorted, inclusive ranges holds `c`.
fn contains(ranges: &[(u32, u32)], c: char) -> bool {
    let c = u32::from(c);
    let after = ranges.partition_point(|&(first, _)| first <= c);
    after > 0 && c <= ranges[after - 1].1
}

fn lower(c: char) -> char {
    // Only `İ` maps to two characters; the first is the one-to-one mapping.
    c.to_lowercase()
        .next()
        .filter(|mapped| is_known(c, *mapped))
        .unwrap_or(c)
}

/// A letter whose upper case is several characters stays as it is: `ß`.
fn upper(c: char) -> char {
    let mut mapped = c.to_uppercase();
    match (mapped.next(), mapped.next()) {
        (Some(single), None) if is_known(c, single) => single,
        _ => c,
    }
}

/// Whether the pinned Unicode version has the mapping: later ones pair old letters with new ones.
fn is_known(c: char, mapped: char) -> bool {
    is_letter(c) == is_letter(mapped)
}

/// One character for all the case variants of a letter. The way leads over the upper case, because
/// `ſ` and `s` only meet in `S`.
fn fold_case(c: char) -> char {
    match c {
        // The Turkish letters fold to nothing but themselves. Both would end in `i` below.
        'İ' | 'ı' => c,
        _ => lower(upper(c)),
    }
}

/// The plain spelling of an accented letter suppliers write both ways. Not every Latin letter:
/// the vocabularies and thresholds were measured with exactly these.
fn unaccented(c: char) -> Option<&'static str> {
    Some(match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => "a",
        'ç' => "c",
        'é' | 'è' | 'ê' | 'ë' => "e",
        'ğ' => "g",
        'ı' | 'í' | 'ì' | 'î' | 'ï' => "i",
        'ñ' => "n",
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => "o",
        'ş' => "s",
        'ß' => "ss",
        'ú' | 'ù' | 'û' | 'ü' => "u",
        'ý' | 'ÿ' => "y",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_case_accents_and_punctuation() {
        assert_eq!(normalize_name("  L'Ancora -- Hôtel & Spa!"), "lancora hotel spa");
        assert_eq!(normalize_name("KIRŞEHİR ılıca Straße"), "kirsehir ilica strasse");
        assert_eq!(normalize_name("\u{3000}--’"), "");
    }

    #[test]
    fn a_combining_mark_separates_words() {
        assert_eq!(normalize_name("Cafe\u{301} Roma"), "cafe roma");
        assert_eq!(normalize_name("Ho\u{302}tel"), "ho tel");
    }

    #[test]
    fn letters_of_every_script_are_kept() {
        assert_eq!(normalize_name("فندق ١٢ ΟΔΟΣ １２"), "فندق ١٢ οδοσ １２");
    }

    #[test]
    fn case_folding_joins_the_long_s_but_not_the_dotless_i() {
        assert!(eq_ignore_case("ſ\u{212A}1", "SK1"));
        assert!(eq_ignore_case("ΣΑΣ", "σας"));
        assert!(!eq_ignore_case("I1", "ı1"));
        assert!(!eq_ignore_case("i1", "İ1"));
    }
}
