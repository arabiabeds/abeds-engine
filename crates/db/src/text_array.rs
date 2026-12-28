//! How a list of texts is bound to a statement.

use laravel::db::{Nullable, Value};

/// A list bound to one `text[]` parameter, for `column = ANY({list}::text[])`.
///
/// The framework binds a list as JSON, or as one parameter for each item. Here every length runs the
/// same prepared statement, and an empty list matches nothing instead of failing.
#[derive(Clone, Copy)]
pub(crate) struct TextArray<'a, T>(pub &'a [T]);

impl<T: AsRef<str>> From<&TextArray<'_, T>> for Value<'_> {
    fn from(list: &TextArray<'_, T>) -> Self {
        let mut literal = String::from("{");
        for (at, text) in list.0.iter().enumerate() {
            literal.push_str(if at == 0 { "\"" } else { ",\"" });
            for char in text.as_ref().chars() {
                if matches!(char, '"' | '\\') {
                    literal.push('\\');
                }
                literal.push(char);
            }
            literal.push('"');
        }
        literal.push('}');
        Self::Text(Some(literal.into()))
    }
}

impl<T> Nullable for TextArray<'_, T> {
    fn null() -> Value<'static> {
        Value::Text(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_cannot_leave_its_place_in_the_list() {
        let list = TextArray(&["a", "", "NULL", r#"x","y"#, r"\"]);
        let value: Value<'_> = (&list).into();
        let Value::Text(Some(literal)) = value else {
            panic!("a list is bound as text");
        };
        assert_eq!(literal, r#"{"a","","NULL","x\",\"y","\\"}"#);
    }
}
