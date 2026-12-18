//! The episode group mapper against Kotlin: every case in `testdata/episode-groups/expected.json`, which the Kotlin
//! test `EpisodeGroupExportTest` writes (rust/MIGRATION.md, Phase 2).

mod support;

use plexify::domain::episode_group::{self, Resolution, SEASON_LIKE_TYPES};
use plexify::domain::model::{
    CanonicalEpisode, CanonicalShow, EpisodeGroup, EpisodeGroupPart, EpisodeGroupType,
};
use serde_json::{Value, json};
use support::{assert_no_failures, export, int};

fn group(value: &Value) -> EpisodeGroup {
    let show = CanonicalShow {
        title: "Show".to_string(),
        year: Some(2010),
        tmdb_id: Some("1".to_string()),
        ..CanonicalShow::default()
    };
    let kind = value["type"].as_str().unwrap();
    EpisodeGroup {
        name: value["name"].as_str().unwrap().to_string(),
        kind: EpisodeGroupType::ALL
            .into_iter()
            .find(|t| t.name() == kind)
            .expect("a known type"),
        parts: value["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|part| EpisodeGroupPart {
                name: part["name"].as_str().unwrap().to_string(),
                order: int(&part["order"]).unwrap(),
                episodes: part["episodes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| CanonicalEpisode {
                        show: show.clone(),
                        season: int(&e[0]).unwrap(),
                        episode: int(&e[1]).unwrap(),
                        title: e[2].as_str().unwrap().to_string(),
                        last_episode: None,
                    })
                    .collect(),
            })
            .collect(),
    }
}

#[test]
fn season_like_types_match_kotlin() {
    let expected = export("episode-groups/expected.json")["seasonLikeTypes"].clone();
    let actual: Vec<&str> = SEASON_LIKE_TYPES.iter().map(|t| t.name()).collect();
    assert_eq!(json!(actual), expected);
}

#[test]
fn resolutions_match_kotlin() {
    let cases = export("episode-groups/expected.json")["cases"]
        .as_array()
        .expect("cases")
        .clone();
    let mut failures = Vec::new();
    let mut total = 0;
    for case in &cases {
        let groups: Vec<EpisodeGroup> = case["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(group)
            .collect();
        let index_of = |target: &EpisodeGroup| groups.iter().position(|g| g == target).unwrap();
        for query in case["queries"].as_array().unwrap() {
            total += 1;
            let resolution = episode_group::resolve(
                &groups,
                int(&query["season"]).unwrap(),
                int(&query["episode"]).unwrap(),
                query["providerHasSeason"].as_bool().unwrap(),
            );
            let actual = match resolution {
                Resolution::Found {
                    episode,
                    group,
                    part,
                } => json!({
                    "kind": "found",
                    "season": episode.season,
                    "episode": episode.episode,
                    "title": episode.title,
                    "group": index_of(group),
                    "part": group.parts.iter().position(|p| p == part).unwrap(),
                }),
                Resolution::Ambiguous(found) => {
                    json!({ "kind": "ambiguous", "groups": found.into_iter().map(index_of).collect::<Vec<_>>() })
                }
                Resolution::NotFound => json!({ "kind": "notFound" }),
            };
            if actual != query["resolution"] {
                failures.push(format!("query: {query}\nactual: {actual}"));
            }
        }
    }
    assert_no_failures("lookups", total, &failures);
}
