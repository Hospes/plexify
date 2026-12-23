//! The filename parser against the recording: every case in `testdata/parser/expected.json`.

use std::path::PathBuf;

use plexify::domain::model::{MediaId, ParsedMediaInfo};
use plexify::domain::parser;
use serde_json::{Value, json};

/// The latest release year the recording holds for: its inputs avoid 2028-2031, so any year from 2027 to 2031 gives the
/// same results.
const LATEST_RELEASE_YEAR: i32 = 2027;

fn expected_cases() -> Vec<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/parser/expected.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let Value::Array(cases) = serde_json::from_str(&text).expect("valid JSON") else {
        panic!("an array of cases")
    };
    cases
}

fn optional(value: &Value) -> Option<&str> {
    value.as_str()
}

fn media_id_json(id: Option<&MediaId>) -> Value {
    id.map_or(
        Value::Null,
        |id| json!({ "database": id.database.name(), "id": id.id, "fromTitle": id.from_title }),
    )
}

/// The shape the recording has.
fn output_json(parsed: &ParsedMediaInfo) -> Value {
    let mut output = match parsed {
        ParsedMediaInfo::Movie(movie) => json!({
            "kind": "movie",
            "title": movie.title,
            "year": movie.year,
        }),
        ParsedMediaInfo::Episode(episode) => json!({
            "kind": "episode",
            "showTitle": episode.show_title,
            "season": episode.season,
            "episode": episode.episode,
            "lastEpisode": episode.last_episode,
            "year": episode.year,
            "bareShowYear": episode.bare_show_year,
            "numberedSeason": episode.numbered_season.as_ref().map_or(Value::Null, |numbered| json!({
                "showTitle": numbered.show_title,
                "season": numbered.season,
            })),
        }),
    };
    let fields = output.as_object_mut().expect("an object");
    fields.insert("resolution".into(), json!(parsed.resolution()));
    fields.insert("quality".into(), json!(parsed.quality()));
    fields.insert("hdr".into(), json!(parsed.hdr()));
    fields.insert("releaseGroup".into(), json!(parsed.release_group()));
    fields.insert("edition".into(), json!(parsed.edition()));
    fields.insert("mediaId".into(), media_id_json(parsed.media_id()));
    output
}

#[test]
fn every_recorded_case_parses_as_recorded() {
    let cases = expected_cases();
    assert!(
        cases.len() > 300,
        "the recording holds {} cases",
        cases.len()
    );
    let mut failures = Vec::new();
    for case in &cases {
        let input = &case["input"];
        let name = input["name"].as_str().expect("a name");
        let parsed = parser::parse_with_latest_year(
            name,
            optional(&input["parent"]),
            optional(&input["grandparent"]),
            LATEST_RELEASE_YEAR,
        );
        let actual = output_json(&parsed);
        if actual != case["output"] {
            failures.push(format!(
                "input:    {input}\nexpected: {}\nactual:   {actual}",
                case["output"]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
}
