//! Reads the goldens for the other `v1_*` tests. Cargo also builds it as a test, an empty one.
#![allow(dead_code)]

use std::io::Read;

use serde::de::DeserializeOwned;

const GOLDENS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/goldens/v1/");

pub fn read(name: &str) -> String {
    let bytes = std::fs::read(format!("{GOLDENS}{name}")).unwrap();
    let mut text = String::new();
    if name.ends_with(".gz") {
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_string(&mut text)
            .unwrap();
    } else {
        text = String::from_utf8(bytes).unwrap();
    }
    text
}

pub fn json_lines<T: DeserializeOwned>(name: &str) -> Vec<T> {
    read(name)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
