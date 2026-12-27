//! Query strings as Go writes them (`net/url`).

/// Escapes a query parameter's name or value: everything but letters, digits and `-_.~`, with `+` for a space.
#[must_use]
pub fn query_escape(text: &str) -> String {
    use std::fmt::Write as _;

    let mut escaped = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b' ' => escaped.push('+'),
            b'-' | b'_' | b'.' | b'~' => escaped.push(char::from(byte)),
            _ if byte.is_ascii_alphanumeric() => escaped.push(char::from(byte)),
            _ => write!(escaped, "%{byte:02X}").expect("a String takes every write"),
        }
    }
    escaped
}
