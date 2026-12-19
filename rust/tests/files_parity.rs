//! The order of names in a folder against Kotlin's: `testdata/files/name-order.json`, written by the Kotlin test
//! `FilesExportTest`.

mod support;

use std::cmp::Ordering;

use plexify::files::name_order;
use support::{assert_no_failures, export};

#[test]
fn names_sort_as_kotlin_sorts_them() {
    let export = export("files/name-order.json");
    let sorted: Vec<&str> = export["sorted"]
        .as_array()
        .expect("sorted")
        .iter()
        .map(|name| name.as_str().expect("a name"))
        .collect();
    let mut ours = sorted.clone();
    ours.reverse();
    ours.sort_by(|a, b| name_order::compare(a, b));
    assert_eq!(ours, sorted);

    let pairs = export["pairs"].as_array().expect("pairs");
    let failures: Vec<String> = pairs
        .iter()
        .filter_map(|pair| {
            let (a, b) = (pair[0].as_str().expect("a"), pair[1].as_str().expect("b"));
            let expected = match pair[2].as_i64().expect("a sign") {
                -1 => Ordering::Less,
                0 => Ordering::Equal,
                _ => Ordering::Greater,
            };
            let ours = name_order::compare(a, b);
            (ours != expected)
                .then(|| format!("{a:?} vs {b:?}: rust {ours:?}, kotlin {expected:?}"))
        })
        .collect();
    assert_no_failures("name pairs", pairs.len(), &failures);
}
