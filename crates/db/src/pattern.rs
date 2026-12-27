//! Patterns for `LIKE` and `ILIKE` out of what somebody typed. The characters that mean something in a
//! pattern stand for themselves.

pub(crate) fn containing(text: &str) -> String {
    format!("%{}%", literal(text))
}

pub(crate) fn starting_with(text: &str) -> String {
    format!("{}%", literal(text))
}

fn literal(text: &str) -> String {
    let mut literal = String::with_capacity(text.len());
    for char in text.chars() {
        if matches!(char, '\\' | '%' | '_') {
            literal.push('\\');
        }
        literal.push(char);
    }
    literal
}
