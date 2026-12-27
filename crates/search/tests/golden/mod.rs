//! Reads the files of `parity/goldens/search` and compares values the way both sides mean them.

use std::io::Read as _;
use std::path::Path;

use flate2::read::GzDecoder;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The lines of a recorded file.
pub fn lines<T: DeserializeOwned>(name: &str) -> Vec<T> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../parity/goldens/search")
        .join(name);
    let mut text = String::new();
    GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

/// Go writes a list without entries as `null` and a whole number without a fraction.
fn normal(value: &Value) -> Value {
    match value {
        Value::Array(values) if values.is_empty() => Value::Null,
        Value::Array(values) => values.iter().map(normal).collect(),
        Value::Object(fields) => {
            let fields = fields.iter().map(|(key, value)| (key.clone(), normal(value)));
            Value::Object(fields.collect())
        }
        Value::Number(number) => json!(number.as_f64()),
        other => other.clone(),
    }
}

/// Every place where the two values differ, with both sides.
pub fn differences(go: &Value, rust: &Value) -> Vec<String> {
    let mut found = Vec::new();
    compare(&normal(go), &normal(rust), "", &mut found);
    found
}

fn compare(go: &Value, rust: &Value, path: &str, found: &mut Vec<String>) {
    match (go, rust) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|key| !a.contains_key(*key))) {
                let missing = Value::from("(absent)");
                let (a, b) = (a.get(key).unwrap_or(&missing), b.get(key).unwrap_or(&missing));
                compare(a, b, &format!("{path}.{key}"), found);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (at, (a, b)) in a.iter().zip(b).enumerate() {
                compare(a, b, &format!("{path}[{at}]"), found);
            }
        }
        _ if go != rust => found.push(format!("{path}: go {go}, rust {rust}")),
        _ => {}
    }
}

/// How many differences are worth reading. ALL_DIFFERENCES shows every one.
fn shown() -> usize {
    match std::env::var_os("ALL_DIFFERENCES") {
        Some(_) => usize::MAX,
        None => 20,
    }
}

/// Whether a long comparison can stop.
#[allow(dead_code, reason = "not every test is a long comparison")]
pub fn is_enough(differences: &[String]) -> bool {
    differences.len() >= shown()
}

/// Fails with the first differences and their number.
pub fn assert_none(differences: &[String]) {
    let text = differences.iter().take(shown()).cloned().collect::<Vec<_>>().join("\n");
    assert!(differences.is_empty(), "{} differences:\n{text}", differences.len());
}
