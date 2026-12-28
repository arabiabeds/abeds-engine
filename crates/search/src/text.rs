//! Letter case as the Go service sees it: one character for one, in every language.
//!
//! The rules decide which hotels a filter keeps and how names are ordered, so they are Go's and not
//! the fuller ones of the standard library, where a letter can become two.

/// Lower-cases character by character. The Turkish `İ` would otherwise become an `i` and a separate
/// dot, and "İnternet" two words.
#[must_use]
pub fn lower_case(text: &str) -> String {
    text.chars().filter_map(|c| c.to_lowercase().next()).collect()
}

/// Whether two texts differ in nothing but their case.
pub(crate) fn equal_fold(a: &str, b: &str) -> bool {
    a.chars().map(fold).eq(b.chars().map(fold))
}

/// One spelling for all cases of a letter. Upper case comes first, because it is what joins letters
/// with two small forms, like `σ` and `ς`. A letter whose other case is two letters has no other
/// case here.
fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    // Its upper case is the plain `I`, but the two are different letters.
    if c == 'ı' {
        return c;
    }
    let only = |mut cased: std::char::ToUppercase| cased.next().filter(|_| cased.next().is_none());
    let upper = only(c.to_uppercase()).unwrap_or(c);
    let mut lower = upper.to_lowercase();
    lower.next().filter(|_| lower.next().is_none()).unwrap_or(upper)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_is_one_letter_for_one() {
        assert_eq!(lower_case("İNTERNET ΟΔΟΣ"), "internet οδοσ");
        assert!(equal_fold("MÖVENPICK ΟΔΟΣ", "mövenpick οδος"));
        assert!(!equal_fold("ısparta", "ISPARTA"));
        assert!(!equal_fold("İzmir", "izmir"));
        assert!(!equal_fold("Straße", "STRASSE"));
        assert!(!equal_fold("Dubai", "Dubai "));
    }
}
