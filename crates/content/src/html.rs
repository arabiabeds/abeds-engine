//! The suppliers' HTML as plain text.
//!
//! Expedia sends policies, fees and descriptions as HTML, nearly always as a list. We answer the
//! entries of that list, so that no client has to know HTML.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use abeds_foundation::json::Any;
use regex::Regex;

/// Where one entry ends and the next one starts, also inside a nested list. The name of a tag has to
/// end there, or `<link>` would be read as `<li>`.
static BREAK: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)</li(?-u:\s)*>|<br(?-u:\s)*/?>|</p(?-u:\s)*>|</div(?-u:\s)*>|</tr(?-u:\s)*>|</(?:ul|ol)(?-u:\s)*>|<(?:ul|ol|li)(?:(?-u:\s)[^>]*)?>",
    )
});

/// Any other `<` is text, as in "aged <18", and must not take away what follows it.
static TAG: LazyLock<Regex> = LazyLock::new(|| regex("<[a-zA-Z/!][^>]*>"));

/// A dash or a star is a bullet only with a space behind it: "-5 °C" starts with a number.
static BULLET: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:[•·]|[-–—*](?:(?-u:\s)|$))(?-u:\s)*"));

static SPACES: LazyLock<Regex> = LazyLock::new(|| regex(r"[ \t\u{00A0}]+"));

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is fixed")
}

/// The entries of an HTML text, without empty ones. A text without a list is one entry.
pub(crate) fn lines(html: &str) -> Vec<String> {
    let text = BREAK.replace_all(html, "\n");
    let text = TAG.replace_all(&text, "");
    // Last, so that an escaped `<` stays a part of the text.
    let text = htmlize::unescape(text);
    let line = |line: &str| {
        let line = SPACES.replace_all(line.trim(), " ");
        let line = BULLET.replace(&line, "");
        line.trim().to_owned()
    };
    text.split('\n').map(line).filter(|line| !line.is_empty()).collect()
}

/// A supplier's document with a list of plain text for every text in it. A text of which nothing is
/// left is dropped; whatever is no text stays as it is.
pub(crate) fn document(document: BTreeMap<String, Any>) -> BTreeMap<String, Any> {
    let plain = |(key, value)| {
        let value = match value {
            Any::String(html) => {
                let lines = lines(&html);
                if lines.is_empty() {
                    return None;
                }
                Any::Array(lines.into_iter().map(Any::String).collect())
            }
            Any::Object(inner) => Any::Object(self::document(inner)),
            other => other,
        };
        Some((key, value))
    };
    document.into_iter().filter_map(plain).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_becomes_its_entries() {
        let html = "<ul class=\"x\"> <li>Pool from 7:00\u{a0} AM.</li><LI>Rooms<ol><li>- one</li><li>-5 °C</li></ol></li></ul>";
        assert_eq!(lines(html), ["Pool from 7:00 AM.", "Rooms", "one", "-5 °C"]);
        assert_eq!(
            lines("<p>Aged <18 &amp; &lt;b&gt;</p>&nbsp;<link>Fees apply*"),
            ["Aged <18 & <b>", "Fees apply*"]
        );
        assert!(lines("<ul></ul> • ").is_empty());
    }
}
