//! The naming strategies and the path formatter against Kotlin: every case in `testdata/naming/expected.json`, which
//! the Kotlin test `NamingExportTest` writes (rust/MIGRATION.md, Phase 2).

mod support;

use plexify::domain::model::{
    CanonicalEpisode, CanonicalMovie, CanonicalShow, Episode, Movie, ParsedMediaInfo,
};
use plexify::domain::naming::path_formatter::{self, NamingError};
use plexify::domain::naming::strategy::NamingStrategy;
use serde_json::{Value, json};
use support::{assert_no_failures, export, int, string};

#[test]
fn strategies_match_kotlin() {
    let expected = export("naming/expected.json")["strategies"].clone();
    let actual: Vec<Value> = [NamingStrategy::Plex, NamingStrategy::Jellyfin]
        .into_iter()
        .map(|strategy| {
            json!({
                "name": strategy.name(),
                "movieFolderTemplate": strategy.movie_folder_template(),
                "movieFileTemplate": strategy.movie_file_template(),
                "tvShowFolderTemplate": strategy.tv_show_folder_template(),
                "seasonFolderTemplate": strategy.season_folder_template(),
                "episodeFileTemplate": strategy.episode_file_template(),
                "requiredMetadataFields": strategy.required_metadata_fields(),
                "needsImdbId": strategy.needs_imdb_id(),
                "toString": strategy.to_string(),
            })
        })
        .collect();
    assert_eq!(Value::Array(actual), expected);
}

#[test]
fn named_by_id_matches_kotlin() {
    let cases = export("naming/expected.json")["isNamedById"]
        .as_array()
        .expect("cases")
        .clone();
    let failures: Vec<String> = cases
        .iter()
        .filter(|case| {
            path_formatter::is_named_by_id(case["title"].as_str().unwrap())
                != case["namedById"].as_bool().unwrap()
        })
        .map(Value::to_string)
        .collect();
    assert_no_failures("titles", cases.len(), &failures);
}

fn parsed(input: &Value) -> ParsedMediaInfo {
    let (resolution, quality, hdr, edition, release_group) = (
        string(&input["resolution"]),
        string(&input["quality"]),
        string(&input["hdr"]),
        string(&input["edition"]),
        string(&input["releaseGroup"]),
    );
    if input["kind"] == "episode" {
        ParsedMediaInfo::Episode(Episode {
            show_title: "x".to_string(),
            season: Some(1),
            episode: 1,
            resolution,
            quality,
            hdr,
            release_group,
            edition,
            ..Episode::default()
        })
    } else {
        ParsedMediaInfo::Movie(Movie {
            title: "x".to_string(),
            resolution,
            quality,
            hdr,
            release_group,
            edition,
            ..Movie::default()
        })
    }
}

#[test]
fn paths_match_kotlin() {
    let cases = export("naming/expected.json")["paths"]
        .as_array()
        .expect("cases")
        .clone();
    let mut failures = Vec::new();
    for case in &cases {
        let input = &case["input"];
        let templates: Vec<&str> = input["templates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .collect();
        let (title, year, imdb_id, tmdb_id) = (
            string(&input["title"]).unwrap(),
            int(&input["year"]),
            string(&input["imdbId"]),
            string(&input["tmdbId"]),
        );
        let source = input["sourceFile"].as_str().unwrap();
        let result = if input["kind"] == "episode" {
            let media = CanonicalEpisode {
                show: CanonicalShow {
                    title,
                    year,
                    imdb_id,
                    tmdb_id,
                },
                season: int(&input["season"]).unwrap(),
                episode: int(&input["episode"]).unwrap(),
                title: string(&input["episodeTitle"]).unwrap(),
                last_episode: int(&input["lastEpisode"]),
            };
            path_formatter::format_episode_path(
                templates[0],
                templates[1],
                templates[2],
                &media,
                &parsed(input),
                source,
            )
        } else {
            let media = CanonicalMovie {
                title,
                year,
                imdb_id,
                tmdb_id,
            };
            path_formatter::format_movie_path(
                templates[0],
                templates[1],
                &media,
                &parsed(input),
                source,
            )
        };
        let actual = match result {
            Ok(segments) => json!({ "segments": segments }),
            Err(NamingError(message)) => json!({ "error": message }),
        };
        if actual != case["output"] {
            failures.push(format!(
                "input:    {input}\nexpected: {}\nactual:   {actual}",
                case["output"]
            ));
        }
    }
    assert_no_failures("path cases", cases.len(), &failures);
}
