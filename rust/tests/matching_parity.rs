//! Title similarity, year scores, score formatting, `toIntOrNull` and the ranker against Kotlin: every case in
//! `testdata/matching/expected.json`, which the Kotlin test `MatchingExportTest` writes (rust/MIGRATION.md, Phase 2).

mod support;

use plexify::domain::matching::ranker::{self, MatchRanker, RankedMatch};
use plexify::domain::matching::similarity;
use plexify::domain::model::{CanonicalMedia, MediaSearchResult, SearchResult, SeasonTitles};
use plexify::kotlin::text;
use serde_json::{Value, json};
use support::{assert_no_failures, bits, double, export, int, string};

#[test]
fn title_similarity_matches_kotlin() {
    let cases = export("matching/expected.json")["similarity"]
        .as_array()
        .expect("cases")
        .clone();
    let mut failures = Vec::new();
    for case in &cases {
        let (a, b) = (case["a"].as_str().unwrap(), case["b"].as_str().unwrap());
        let actual = json!({
            "a": a,
            "b": b,
            "normalizedA": similarity::normalized_title(a),
            "levenshtein": similarity::levenshtein(a, b),
            "similarity": bits(similarity::title_similarity(&similarity::normalized_title(a), &similarity::normalized_title(b))),
            "rawSimilarity": bits(similarity::title_similarity(a, b)),
            "confidence": bits(similarity::calculate_title_confidence(a, b)),
        });
        if &actual != case {
            failures.push(format!("expected: {case}\nactual:   {actual}"));
        }
    }
    assert_no_failures("similarity cases", cases.len(), &failures);
}

#[test]
fn year_scores_match_kotlin() {
    let cases = export("matching/expected.json")["yearScore"]
        .as_array()
        .expect("cases")
        .clone();
    let mut failures = Vec::new();
    for case in &cases {
        let score = ranker::year_score(
            int(&case["parsed"]).unwrap(),
            int(&case["candidate"]).unwrap(),
            case["isShow"].as_bool().unwrap(),
        );
        if bits(score) != case["score"].as_str().unwrap() {
            failures.push(format!("{case}: {score}"));
        }
    }
    assert_no_failures("year scores", cases.len(), &failures);
}

#[test]
fn score_formatting_matches_kotlin() {
    let cases = export("matching/expected.json")["format"]
        .as_array()
        .expect("cases")
        .clone();
    let mut failures = Vec::new();
    for case in &cases {
        let digits = u32::try_from(case["digits"].as_i64().unwrap()).unwrap();
        let text = ranker::format(double(&case["value"]), digits);
        if text != case["text"].as_str().unwrap() {
            failures.push(format!("{case}: {text}"));
        }
    }
    assert_no_failures("formats", cases.len(), &failures);
}

#[test]
fn to_int_or_null_matches_kotlin() {
    let cases = export("matching/expected.json")["toIntOrNull"]
        .as_array()
        .expect("cases")
        .clone();
    let mut failures = Vec::new();
    for case in &cases {
        let value = text::to_int_or_null(case["text"].as_str().unwrap());
        if value != int(&case["value"]) {
            failures.push(format!("{case}: {value:?}"));
        }
    }
    assert_no_failures("numbers", cases.len(), &failures);
}

fn search_result(value: &Value) -> MediaSearchResult {
    let common = SearchResult {
        title: string(&value["title"]).unwrap(),
        year: string(&value["year"]),
        imdb_id: string(&value["imdbId"]),
        tmdb_id: string(&value["tmdbId"]),
        provider: string(&value["provider"]).unwrap(),
        match_confidence: double(&value["matchConfidence"]),
        original_title: string(&value["originalTitle"]),
        alternative_titles: value["alternativeTitles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap().to_string())
            .collect(),
    };
    match value["kind"].as_str().unwrap() {
        "movie" => MediaSearchResult::Movie(common),
        _ => MediaSearchResult::TvShow(
            common,
            SeasonTitles::from_pairs(value["seasonTitles"].as_array().unwrap().iter().map(
                |pair| {
                    (
                        pair[0].as_str().unwrap().to_string(),
                        int(&pair[1]).unwrap(),
                    )
                },
            )),
        ),
    }
}

fn media_json(media: &CanonicalMedia) -> Value {
    match media {
        CanonicalMedia::Movie(movie) => json!({
            "kind": "movie", "title": movie.title, "year": movie.year, "imdbId": movie.imdb_id, "tmdbId": movie.tmdb_id,
        }),
        CanonicalMedia::TvShow(show) => json!({
            "kind": "tv", "title": show.title, "year": show.year, "imdbId": show.imdb_id, "tmdbId": show.tmdb_id,
        }),
    }
}

fn match_json(found: &RankedMatch, results: &[MediaSearchResult]) -> Value {
    json!({
        "media": media_json(&found.media),
        "titleSimilarity": bits(found.title_similarity),
        "yearScore": found.year_score.map(bits),
        "titleSeason": found.title_season.as_ref().map(|season| json!({ "season": season.season, "title": season.title })),
        "namesUnplacedArc": found.names_unplaced_arc,
        "score": bits(found.score),
        "results": found.results.iter().map(|result| results.iter().position(|r| r == result).unwrap()).collect::<Vec<_>>(),
    })
}

/// Which matches the caller keeps, as the Kotlin export names its predicates.
type Accepts = fn(&CanonicalMedia) -> bool;

#[test]
fn ranking_matches_kotlin() {
    let cases = export("matching/expected.json")["ranking"]
        .as_array()
        .expect("cases")
        .clone();
    let mut failures = Vec::new();
    for case in &cases {
        let input = &case["input"];
        let results: Vec<MediaSearchResult> = input["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(search_result)
            .collect();
        let parsed_title = input["parsedTitle"].as_str().unwrap();
        let parsed_year = input["parsedYear"].as_str();
        let ranker = MatchRanker::new(string(&input["yearOverride"]));
        let ranking = ranker.rank(&results, parsed_title, parsed_year);
        let awaiting = ranker::awaiting_aliases(&results);
        let accepts: [(&str, Accepts); 4] = [
            ("all", |_| true),
            ("shows", |media| matches!(media, CanonicalMedia::TvShow(_))),
            ("movies", |media| matches!(media, CanonicalMedia::Movie(_))),
            ("withTmdbId", |media| match media {
                CanonicalMedia::Movie(movie) => movie.tmdb_id.is_some(),
                CanonicalMedia::TvShow(show) => show.tmdb_id.is_some(),
            }),
        ];
        let mut change = serde_json::Map::new();
        for (name, accept) in accepts {
            change.insert(
                name.to_string(),
                json!(ranker.aliases_can_change_winner(
                    &results,
                    &awaiting,
                    parsed_title,
                    parsed_year,
                    accept
                )),
            );
        }
        let all: Vec<&MediaSearchResult> = results.iter().collect();
        let actual = json!({
            "matches": ranking.matches.iter().map(|found| match_json(found, &results)).collect::<Vec<_>>(),
            "miss": ranking.miss,
            "trace": ranking.trace,
            "awaiting": awaiting.iter().map(|result| results.iter().position(|r| r == result).unwrap()).collect::<Vec<_>>(),
            "aliasesCanChangeWinner": change,
            "consolidated": if results.is_empty() { Value::Null } else { media_json(&ranker::consolidate(&all, parsed_year)) },
        });
        if actual != case["output"] {
            failures.push(format!(
                "input:    {input}\nexpected: {}\nactual:   {actual}",
                case["output"]
            ));
        }
    }
    assert_no_failures("ranking cases", cases.len(), &failures);
}
