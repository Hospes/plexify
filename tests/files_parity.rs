//! The order of names in a folder against the recording: `testdata/files/name-order.json`.

mod support;

use std::cmp::Ordering;

use plexify::files::name_order;
use support::{assert_no_failures, export};

#[test]
fn names_sort_as_recorded() {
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
                .then(|| format!("{a:?} vs {b:?}: sorted {ours:?}, recorded {expected:?}"))
        })
        .collect();
    assert_no_failures("name pairs", pairs.len(), &failures);
}
