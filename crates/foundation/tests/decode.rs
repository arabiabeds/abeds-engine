//! Compares the lenient JSON reader with Go's `encoding/json`, over documents a supplier might send
//! and damaged ones: `parity/goldens/decode`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead as _, BufReader};

use abeds_foundation::decode::{Number, decode, decode_known};
use abeds_foundation::json;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Decoded {
    text: String,
    is_flag: bool,
    whole_number: i64,
    small: u8,
    price: f64,
    id: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    maybe: Option<i64>,
    inner: Inner,
    #[serde(skip_serializing_if = "Option::is_none")]
    optional: Option<Inner>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    items: Vec<Inner>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    words: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    counts: Vec<i64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    table: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Inner {
    name: String,
    amount: f64,
    nights: i64,
}

#[test]
fn reads_like_go() {
    let golden = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../parity/goldens/decode/decode.jsonl.gz"
    );
    let mut differences = Vec::new();
    let mut read = 0;
    for line in BufReader::new(GzDecoder::new(File::open(golden).unwrap())).lines() {
        let case: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let document = case["document"].as_str().unwrap();
        let (value, failed) = match decode::<Decoded>(document.as_bytes()) {
            Ok(value) => (value, false),
            Err(unreadable) => (unreadable.partial, true),
        };
        let value = String::from_utf8(json::to_vec(&value).unwrap()).unwrap();
        read += 1;
        // Go stops at such a text and loses what follows; we keep the rest on purpose.
        let go_stopped = case["error"]
            .as_str()
            .is_some_and(|text| text.contains("invalid number literal"));
        if (value != case["result"] && !go_stopped) || failed == case["error"].is_null() {
            differences.push(format!(
                "{document}\n  go   {} {}\n  rust {value} failed: {failed}",
                case["result"], case["error"]
            ));
        }
    }
    assert!(read > 3000);
    assert!(
        differences.is_empty(),
        "{} of {read} differ:\n{}",
        differences.len(),
        differences[..differences.len().min(15)].join("\n")
    );
}

#[test]
fn a_document_of_our_own_pages_has_no_unknown_field() {
    let read = decode_known::<Decoded>(br#"{"TEXT":"a","maybe":null,"inner":{"name":"b"}}"#).unwrap();
    assert_eq!((&*read.text, &*read.inner.name), ("a", "b"));

    // Also when the field is further in, and when a field is sent twice.
    for document in [
        r#"{"text":"a","more":1}"#,
        r#"{"inner":{"name":"b","more":1}}"#,
        r#"{"text":"a","text":"b","more":1}"#,
        r#"{"inner":{"name":"a"},"inner":{"more":1}}"#,
    ] {
        let refused = decode_known::<Decoded>(document.as_bytes()).unwrap_err();
        assert_eq!(refused.reason, r#"unknown field "more""#, "{document}");
        decode::<Decoded>(document.as_bytes()).unwrap();
    }
}
