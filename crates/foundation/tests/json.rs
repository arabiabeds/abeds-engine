//! Every value here was written by Go's `encoding/json`; see `parity/goldens/v1/README.md`.

use std::collections::BTreeMap;

use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json::{self, Any};
use jiff::Timestamp;
use jiff::tz::Offset;
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Deserialize)]
struct Golden {
    /// UTF-8 as hex, Go's text.
    strings: Vec<(String, String)>,
    /// The bits as hex, Go's text.
    floats: Vec<(String, String)>,
    float_stream: FloatStream,
    integers: Vec<(String, String)>,
    /// A stored document, the text of a `json.RawMessage` holding it.
    documents: Vec<(String, String)>,
    /// A document, the text of the `any` it decodes to.
    any: Vec<(String, String)>,
    /// UTC with nine digits, offset in seconds, `time.Time`, whole seconds in UTC.
    times: Vec<(String, String, String, String)>,
    keys: (String, String),
}

#[derive(Deserialize)]
struct FloatStream {
    count: u64,
    fnv1a64: String,
}

fn golden() -> Golden {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/goldens/v1/json_values.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn body(value: &impl serde::Serialize) -> String {
    String::from_utf8(json::to_body(value).unwrap()).unwrap()
}

#[test]
fn strings() {
    let mut compared = 0;
    for (text, expected) in golden().strings {
        let bytes = hex::decode(text).unwrap();
        // Go keeps broken UTF-8 in a string and writes each bad byte as the escape \ufffd. A Rust
        // string cannot hold it, so those cases belong to whoever reads the request.
        let Ok(text) = str::from_utf8(&bytes) else {
            assert!(expected.contains(r"\ufffd"));
            continue;
        };
        assert_eq!(body(&text), expected);
        compared += 1;
    }
    assert!(compared > 400, "{compared}");
}

#[test]
fn numbers() {
    let golden = golden();
    for (bits, expected) in &golden.floats {
        let value = f64::from_bits(u64::from_str_radix(bits, 16).unwrap());
        assert_eq!(&body(&value), expected);
    }
    for (value, expected) in &golden.integers {
        assert_eq!(&body(&value.parse::<i64>().unwrap()), expected);
    }
}

/// A million floats, compared through a hash of their texts: half of them random bits, half prices.
#[test]
fn a_long_stream_of_floats() {
    let stream = golden().float_stream;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for index in 0..stream.count {
        let value = f64::from_bits(float_bits(index));
        if !value.is_finite() {
            continue;
        }
        for byte in json::to_body(&value).unwrap() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(format!("{hash:016x}"), stream.fnv1a64);
}

fn float_bits(index: u64) -> u64 {
    let mut z = (index + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    if index.is_multiple_of(2) {
        return z;
    }
    ((z % 10_000_000) as f64 / 100.0 * ((z >> 60) + 1) as f64 / 3.0).to_bits()
}

#[test]
fn stored_documents_and_free_form_values() {
    let golden = golden();
    for (document, expected) in golden.documents {
        assert_eq!(body(&RawValue::from_string(document).unwrap()), expected);
    }
    for (document, expected) in golden.any {
        assert_eq!(body(&serde_json::from_str::<Any>(&document).unwrap()), expected);
    }
}

#[test]
fn map_keys_are_sorted_by_byte() {
    let (input, expected) = golden().keys;
    assert_eq!(
        body(&serde_json::from_str::<BTreeMap<String, i64>>(&input).unwrap()),
        expected
    );
}

#[test]
fn times() {
    for (at, offset, with_nanos, in_seconds) in golden().times {
        // Go's year 9999 ends a few hours after the last instant jiff can hold.
        let Ok(at) = at.parse::<Timestamp>() else {
            assert!(at.starts_with("9999-12-31"));
            continue;
        };
        let offset = Offset::from_seconds(offset.parse().unwrap()).unwrap();
        assert_eq!(format!("\"{}\"", json::rfc3339_nano(at, offset)), with_nanos);
        assert_eq!(json::rfc3339(at), in_seconds);
    }
}

#[test]
fn reads_only_the_time_format_go_reads() {
    let read = |text| json::parse_rfc3339(text).map(|at| json::rfc3339_nano(at, Offset::UTC));
    for (text, wanted) in [
        ("2027-02-01T00:00:00Z", "2027-02-01T00:00:00Z"),
        ("2027-02-01T00:00:00.500+03:00", "2027-01-31T21:00:00.5Z"),
        (
            "2027-02-01T00:00:00,1234567899999-00:00",
            "2027-02-01T00:00:00.123456789Z",
        ),
    ] {
        assert_eq!(read(text).as_deref(), Some(wanted));
    }
    for text in [
        "2027-02-01 00:00:00Z",
        "2027-02-01t00:00:00z",
        "2027-02-01T00:00Z",
        "2027-02-01T00:00:00",
        "2027-02-01T00:00:00+03",
        "2027-02-01T00:00:00+0300",
        "2027-02-01T00:00:00.Z",
        "2027-02-01T00:00:60Z",
        "2027-02-01T00:00:00Z[UTC]",
        "2027-02-30T00:00:00Z",
        "20270201T000000Z",
        "",
    ] {
        assert_eq!(read(text), None, "{text}");
    }
}

#[test]
fn an_error_names_its_status_and_when_to_come_back() {
    let error = ApiError::conflict("the booking <b> is being made")
        .with_field("hold_token")
        .with_detail("retry_after_sec", &30)
        .with_detail("reason", &"booking_in_progress");
    assert_eq!(error.code.status(), 409);
    assert_eq!(error.retry_after(), Some(30));
    assert_eq!(
        String::from_utf8(error.to_body()).unwrap(),
        concat!(
            r#"{"error":{"code":"conflict","message":"the booking \u003cb\u003e is being made","field":"hold_token","#,
            r#""details":{"reason":"booking_in_progress","retry_after_sec":30}}}"#,
            "\n"
        )
    );
    assert_eq!(ApiError::new(Code::NotEntitled, "").code.status(), 403);
    assert_eq!(
        ApiError::internal().with_detail("retry_after_sec", &0).retry_after(),
        None
    );
}
