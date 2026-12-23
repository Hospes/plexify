//! What the parity tests share: reading a recording, and the JSON shapes it has.
//!
//! The recordings hold what Plexify 0.6.8, the last version written in Kotlin, did with each input (testdata/README.md).

#![allow(dead_code)] // each test file uses a part

use std::path::PathBuf;

use serde_json::Value;

/// The recording at `testdata/<relative>`.
pub fn export(relative: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).expect("valid JSON")
}

pub fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

pub fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

pub fn int(value: &Value) -> Option<i32> {
    value
        .as_i64()
        .map(|number| i32::try_from(number).expect("an Int"))
}

/// A double the export wrote as the hex of its bits.
pub fn double(value: &Value) -> f64 {
    f64::from_bits(u64::from_str_radix(value.as_str().expect("hex bits"), 16).expect("hex bits"))
}

pub fn bits(value: f64) -> String {
    format!("{:x}", value.to_bits())
}

/// Fails with every difference at once, not only the first.
pub fn assert_no_failures(what: &str, total: usize, failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{} of {total} {what} differ (first 20):\n\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n")
    );
}
