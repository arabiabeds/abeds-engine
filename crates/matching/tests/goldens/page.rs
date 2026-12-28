//! Reads the recorded pages of `parity/goldens/matching`.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use serde::de::DeserializeOwned;

pub fn goldens() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/matching")
}

pub fn extra() -> PathBuf {
    std::env::var_os("MATCHING_EXTRA")
        .expect("MATCHING_EXTRA names a directory")
        .into()
}

fn open(path: PathBuf) -> impl Read {
    let file = File::open(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    BufReader::new(GzDecoder::new(file))
}

pub fn read_json<T: DeserializeOwned>(directory: &Path, name: &str) -> T {
    serde_json::from_reader(open(directory.join(format!("{name}.json.gz")))).unwrap()
}

/// Compares with a golden and shows the first differences.
pub fn assert_same(directory: &Path, golden: &str, got: Vec<String>) {
    let mut want = String::new();
    open(directory.join(format!("{golden}.txt.gz")))
        .read_to_string(&mut want)
        .unwrap();
    let want: Vec<&str> = want.lines().collect();
    let differing: Vec<_> = want
        .iter()
        .zip(&got)
        .enumerate()
        .filter(|(_, (want, got))| *want != got)
        .collect();
    for (at, (want, got)) in differing.iter().take(10) {
        eprintln!("{golden} line {}:\n  go   {want}\n  rust {got}", at + 1);
    }
    println!("{golden}: {} lines compared, {} differ", want.len(), differing.len());
    assert_eq!(
        (differing.len(), got.len()),
        (0, want.len()),
        "{golden}: differing lines and line count"
    );
}

/// Go's `strconv.FormatFloat(value, 'x', -1, 64)`: every bit of the value, readable.
pub fn hex_float(value: f64) -> String {
    const MANTISSA_BITS: u32 = 52;
    if value.is_nan() {
        return "NaN".into();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return format!("{sign}0x0p+00");
    }
    assert!(value.is_normal(), "{value} is not a score");
    let bits = value.to_bits();
    let exponent = (bits >> MANTISSA_BITS & 0x7FF) as i32 - 1023;
    let digits = format!("{:013x}", bits & ((1 << MANTISSA_BITS) - 1));
    let digits = digits.trim_end_matches('0');
    let point = if digits.is_empty() { "" } else { "." };
    let exponent_sign = if exponent < 0 { '-' } else { '+' };
    format!("{sign}0x1{point}{digits}p{exponent_sign}{:02}", exponent.abs())
}

#[test]
fn floats_are_written_as_go_writes_them() {
    assert_eq!(hex_float(0.0), "0x0p+00");
    assert_eq!(hex_float(-1.0), "-0x1p+00");
    assert_eq!(hex_float(0.95), "0x1.e666666666666p-01");
    assert_eq!(hex_float(1050.5), "0x1.06ap+10");
}
