//! Ranks search results against the title and year parsed from a file name (see [`super::scoring`]
//! for the formula and the weights). Pure: it prints nothing, and returns what the caller reports.
//!
//! The order of the arithmetic matters: the recorded scores (tests/matching_parity.rs) are compared to the last bit.

use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;

use super::scoring::{
    ADJACENT_YEAR_SCORE, ALT_TITLES_CONFIDENCE_THRESHOLD, EXACT_YEAR_SCORE, MAX_ALT_TITLES_LOOKUPS,
    MIN_TITLE_SIMILARITY, MINIMUM_CONFIDENCE_SCORE, MINIMUM_CONFIDENCE_SCORE_TEXT,
    PROVIDER_AGREEMENT_BONUS, PROVIDER_CONFIDENCE_DIVISOR, SHOW_YEAR_DECAY, SHOW_YEAR_FLOOR,
    TITLE_WEIGHT, YEAR_MISMATCH_SCORE,
};
use super::similarity::{normalized_title, title_similarity};
use crate::domain::model::{
    CanonicalMedia, CanonicalMovie, CanonicalShow, MediaSearchResult, SeasonTitles,
};

/// A candidate from [`MatchRanker::rank`]: its record consolidated across providers, and how it matched.
#[derive(Debug, Clone)]
pub struct RankedMatch {
    pub media: CanonicalMedia,
    /// Best title similarity over every title the candidate is known by.
    pub title_similarity: f64,
    /// The [`year_score`] it got, or `None` when the file name or the candidate has no year.
    pub year_score: Option<f64>,
    /// The season the searched title names, when it is that season's own title.
    pub title_season: Option<TitleSeason>,
    /// The searched title ends in an arc that no title of this candidate places.
    pub names_unplaced_arc: bool,
    /// Its match score; at least the confidence minimum.
    pub score: f64,
    /// The search results it consolidates.
    pub results: Vec<MediaSearchResult>,
}

/// A season named by its own title, e.g. an anime arc: "Kimetsu no Yaiba: Hashira Geiko-hen" is season 5.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleSeason {
    pub season: i32,
    pub title: String,
}

/// What [`MatchRanker::rank`] found.
#[derive(Debug, Clone)]
pub struct Ranking {
    /// Every candidate scoring at least the confidence minimum, best first.
    pub matches: Vec<RankedMatch>,
    /// Why none qualifies, when there were results to rank; `None` otherwise.
    pub miss: Option<String>,
    /// How each candidate scored, in order, for the verbose output.
    pub trace: Vec<String>,
}

/// Ranks search results. [year_override], the year the user set, is a hard filter: a candidate whose known year
/// differs is discarded. A candidate without a year is kept, since there is nothing to verify against.
pub struct MatchRanker {
    year_override: Option<String>,
}

struct ScoredGroup<'r> {
    group: Vec<&'r MediaSearchResult>,
    score: f64,
    similarity: f64,
    year_score: Option<f64>,
    title_season: Option<TitleSeason>,
    names_unplaced_arc: bool,
}

/// `"'Title (year)'"`, with "null" for a missing year.
fn title_and_year(result: &MediaSearchResult) -> String {
    let common = result.common();
    format!(
        "'{} ({})'",
        common.title,
        common.year.as_deref().unwrap_or("null")
    )
}

fn or_null(value: Option<&str>) -> &str {
    value.unwrap_or("null")
}

impl MatchRanker {
    pub fn new(year_override: Option<String>) -> MatchRanker {
        MatchRanker { year_override }
    }

    pub fn rank(
        &self,
        results: &[MediaSearchResult],
        parsed_title: &str,
        parsed_year: Option<&str>,
    ) -> Ranking {
        if results.is_empty() {
            return Ranking {
                matches: Vec::new(),
                miss: None,
                trace: Vec::new(),
            };
        }
        let mut trace = vec![format!(
            "Consolidating {} results for title: '{parsed_title}' year: '{}'",
            results.len(),
            or_null(parsed_year)
        )];
        let groups = group_by_candidate(results);
        trace.push(format!("{} unique media candidates found.", groups.len()));

        let mut year_rejected: Vec<String> = Vec::new();
        let mut year_mismatched: Vec<String> = Vec::new();
        let override_year = self
            .year_override
            .as_deref()
            .and_then(|year| year.parse::<i32>().ok());
        let parsed_y = parsed_year.and_then(|year| year.parse::<i32>().ok());

        let mut scored: Vec<ScoredGroup<'_>> = Vec::new();
        for (_, group) in groups {
            let representative = group[0];
            let candidate_year = representative
                .common()
                .year
                .as_deref()
                .and_then(|year| year.parse::<i32>().ok());
            if let (Some(override_year), Some(candidate_year)) = (override_year, candidate_year)
                && candidate_year != override_year
            {
                trace.push(format!(
                    "Candidate: {} | Discarded (year does not match override {override_year})",
                    title_and_year(representative)
                ));
                year_rejected.push(title_and_year(representative));
                continue;
            }

            let normalized_parsed_title = normalized_title(parsed_title);
            // Score against every title the group is known by (display, original-language and alternative titles).
            let title_scores = scores_of_titles(&group, &normalized_parsed_title);
            let (best_title, similarity) = first_max(&title_scores);
            let matched_via = if best_title != representative.common().title {
                format!(" (matched via '{best_title}')")
            } else {
                String::new()
            };

            let mut score = 0.0;
            if similarity < MIN_TITLE_SIMILARITY {
                trace.push(format!(
                    "Candidate: {} | Discarded (title similarity too low)",
                    title_and_year(representative)
                ));
                continue;
            }
            score += similarity * TITLE_WEIGHT;

            let year_score = match (parsed_y, candidate_year) {
                (Some(parsed_y), Some(group_y)) => {
                    Some(year_score(parsed_y, group_y, representative.is_show()))
                }
                _ => None,
            };
            // A known year that contradicts the file name's makes it another film or show of the same title.
            if let Some(year_score) = year_score
                && year_score < 0.0
            {
                trace.push(format!(
                    "Candidate: {} | Discarded (year does not match {})",
                    title_and_year(representative),
                    parsed_y.expect("a year score needs the file name's year")
                ));
                year_mismatched.push(title_and_year(representative));
                continue;
            }
            score += year_score.unwrap_or(0.0);
            score += (distinct_providers(&group) as f64 - 1.0) * PROVIDER_AGREEMENT_BONUS;
            score += average(group.iter().map(|result| result.common().match_confidence))
                / PROVIDER_CONFIDENCE_DIVISOR;

            trace.push(format!(
                "Candidate: {} | Score: {}{matched_via}",
                title_and_year(representative),
                format(score, 2)
            ));
            let title_season = season_named_by(&group, &title_scores);
            let names_unplaced_arc =
                title_season.is_none() && names_unplaced_arc(parsed_title, &group);
            scored.push(ScoredGroup {
                group,
                score,
                similarity,
                year_score,
                title_season,
                names_unplaced_arc,
            });
        }

        let best = first_max_by(&scored, |group| group.score);
        // Not `>=`, which a NaN score would fail: only a score below the minimum is a miss.
        let Some(best) = best.filter(|best| {
            best.score.partial_cmp(&MINIMUM_CONFIDENCE_SCORE) != Some(Ordering::Less)
        }) else {
            let reason = if !year_rejected.is_empty() {
                format!(
                    "{} rejected (year does not match override {})",
                    listed(&year_rejected),
                    or_null(self.year_override.as_deref())
                )
            } else if !year_mismatched.is_empty() {
                format!(
                    "{} rejected (year does not match {})",
                    listed(&year_mismatched),
                    or_null(parsed_year)
                )
            } else if let Some(best) = best {
                format!(
                    "best candidate {} scored {}, below the {MINIMUM_CONFIDENCE_SCORE_TEXT} confidence minimum",
                    title_and_year(best.group[0]),
                    format(best.score, 2)
                )
            } else {
                format!(
                    "none of {} provider result(s) resembled the title",
                    results.len()
                )
            };
            return Ranking {
                matches: Vec::new(),
                miss: Some(reason),
                trace,
            };
        };

        trace.push(format!(
            "Best match selected: '{}' with score {}",
            best.group[0].common().title,
            format(best.score, 2)
        ));
        let mut qualified: Vec<&ScoredGroup<'_>> = scored
            .iter()
            .filter(|group| group.score >= MINIMUM_CONFIDENCE_SCORE)
            .collect();
        // A stable sort, so the best stays the one first_max_by picks on a tie.
        qualified.sort_by(|a, b| b.score.total_cmp(&a.score));
        let matches = qualified
            .into_iter()
            .map(|group| RankedMatch {
                media: consolidate(&group.group, parsed_year),
                title_similarity: group.similarity,
                year_score: group.year_score,
                title_season: group.title_season.clone(),
                names_unplaced_arc: group.names_unplaced_arc,
                score: group.score,
                results: group.group.iter().map(|&result| result.clone()).collect(),
            })
            .collect();
        Ranking {
            matches,
            miss: None,
            trace,
        }
    }

    /// Whether looking up the aliases of the [awaiting] results could change which of [results] wins for
    /// [parsed_title] and [parsed_year], among the matches [accepts] keeps. A lookup
    /// costs a request per result, so it is made only when it could.
    ///
    /// Without a winner it could, when one of [results] awaits aliases: an alias may be the only title that matches (an
    /// anime searched by its romaji title: "Hametsu no Oukoku" is "The Kingdoms of Ruin"), and it changes why nothing
    /// matched. With one, aliases change only the scores of the results that await them, to at most an exact title and
    /// full provider confidence at their own year (see `best_score`). The winner then keeps its place when every
    /// awaiting result's best is below its score, or equal to it and later in [results], since the earlier one wins a
    /// tie. A winner that awaits aliases itself never does: under the alias threshold, its own best is above its score.
    /// So the winner, its score and the season its title names are what the lookups would give. Runner-ups may differ:
    /// a result that only an alias names as closely as the winner is no fallback show without the lookup.
    pub fn aliases_can_change_winner(
        &self,
        results: &[MediaSearchResult],
        awaiting: &[MediaSearchResult],
        parsed_title: &str,
        parsed_year: Option<&str>,
        accepts: impl Fn(&CanonicalMedia) -> bool,
    ) -> bool {
        let groups = group_by_candidate(results);
        let awaiting_groups: Vec<&Vec<&MediaSearchResult>> = groups
            .iter()
            .map(|(_, group)| group)
            .filter(|group| {
                group.iter().any(|&result| awaiting.contains(result))
                    && accepts(&consolidate(group, parsed_year))
            })
            .collect();
        if awaiting_groups.is_empty() {
            return false;
        }
        let ranking = self.rank(results, parsed_title, parsed_year);
        let Some(winner) = ranking
            .matches
            .iter()
            .find(|candidate| accepts(&candidate.media))
        else {
            return true;
        };
        let order: Vec<&String> = groups.iter().map(|(key, _)| key).collect();
        let index_of = |key: &str| order.iter().position(|candidate| *candidate == key);
        let winner_index = index_of(&candidate_key(&winner.results[0]));
        awaiting_groups.into_iter().any(|group| {
            let Some(best) = self.best_score(group, parsed_year) else {
                return false;
            };
            best > winner.score
                || (best == winner.score && index_of(&candidate_key(group[0])) < winner_index)
        })
    }

    /// The most [group] can score once its aliases are known: title similarity 1.0 and provider confidence 100, with
    /// its own year. `None` when its year rules it out (the user's year, or a contradiction).
    fn best_score(&self, group: &[&MediaSearchResult], parsed_year: Option<&str>) -> Option<f64> {
        let representative = group[0];
        let candidate_year = representative
            .common()
            .year
            .as_deref()
            .and_then(|year| year.parse::<i32>().ok());
        let override_year = self
            .year_override
            .as_deref()
            .and_then(|year| year.parse::<i32>().ok());
        if let (Some(override_year), Some(candidate_year)) = (override_year, candidate_year)
            && candidate_year != override_year
        {
            return None;
        }
        let parsed_y = parsed_year.and_then(|year| year.parse::<i32>().ok());
        let year_score = match (parsed_y, candidate_year) {
            (Some(parsed_y), Some(candidate_year)) => Some(year_score(
                parsed_y,
                candidate_year,
                representative.is_show(),
            )),
            _ => None,
        };
        if year_score.is_some_and(|score| score < 0.0) {
            return None;
        }
        Some(
            TITLE_WEIGHT * 1.0
                + year_score.unwrap_or(0.0)
                + (distinct_providers(group) as f64 - 1.0) * PROVIDER_AGREEMENT_BONUS
                + 100.0 / PROVIDER_CONFIDENCE_DIVISOR,
        )
    }
}

/// The results grouped by [`candidate_key`], groups and results in the order of [results].
fn group_by_candidate(results: &[MediaSearchResult]) -> Vec<(String, Vec<&MediaSearchResult>)> {
    let mut groups: Vec<(String, Vec<&MediaSearchResult>)> = Vec::new();
    for result in results {
        let key = candidate_key(result);
        match groups.iter_mut().find(|(existing, _)| *existing == key) {
            Some((_, group)) => group.push(result),
            None => groups.push((key, vec![result])),
        }
    }
    groups
}

/// The candidate a result is about: its TMDB ID, else its IMDb ID, else the provider's own record. Never the title
/// alone: distinct titles look alike once folded.
fn candidate_key(result: &MediaSearchResult) -> String {
    let kind = if result.is_show() { "tv" } else { "movie" };
    let common = result.common();
    if let Some(tmdb_id) = &common.tmdb_id {
        return format!("{kind}:tmdb:{tmdb_id}");
    }
    if let Some(imdb_id) = &common.imdb_id {
        return format!("{kind}:imdb:{imdb_id}");
    }
    format!(
        "{kind}:{}:{}:{}",
        common.provider,
        common.title,
        or_null(common.year.as_deref())
    )
}

/// Every title of [group] once, in order, with its similarity to [normalized_parsed_title].
fn scores_of_titles(
    group: &[&MediaSearchResult],
    normalized_parsed_title: &str,
) -> Vec<(String, f64)> {
    let mut titles: Vec<String> = Vec::new();
    for title in group.iter().flat_map(|result| result.all_titles()) {
        if !titles.contains(&title) {
            titles.push(title);
        }
    }
    titles
        .into_iter()
        .map(|title| {
            let similarity = title_similarity(normalized_parsed_title, &normalized_title(&title));
            (title, similarity)
        })
        .collect()
}

/// The first of the highest. [scores] is never empty: every result has a title.
fn first_max(scores: &[(String, f64)]) -> (String, f64) {
    let mut best = &scores[0];
    for candidate in &scores[1..] {
        if best.1.total_cmp(&candidate.1) == Ordering::Less {
            best = candidate;
        }
    }
    best.clone()
}

/// The first of the highest by [key].
fn first_max_by<T>(items: &[T], key: impl Fn(&T) -> f64) -> Option<&T> {
    let mut best: Option<&T> = None;
    for item in items {
        if best.is_none_or(|current| key(current).total_cmp(&key(item)) == Ordering::Less) {
            best = Some(item);
        }
    }
    best
}

fn distinct_providers(group: &[&MediaSearchResult]) -> usize {
    let mut providers: Vec<&str> = Vec::new();
    for result in group {
        if !providers.contains(&result.common().provider.as_str()) {
            providers.push(&result.common().provider);
        }
    }
    providers.len()
}

/// The mean: the sum in order, divided by the count; NaN for none.
fn average(values: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut count) = (0.0, 0u32);
    for value in values {
        sum += value;
        count += 1;
    }
    if count == 0 {
        f64::NAN
    } else {
        sum / f64::from(count)
    }
}

/// The season the searched title names: when it resembles one season's own title more than any title of the whole
/// show. A release named after the show itself, or equally after two seasons, names none.
fn season_named_by(
    group: &[&MediaSearchResult],
    title_scores: &[(String, f64)],
) -> Option<TitleSeason> {
    let season_titles = SeasonTitles::from_pairs(
        group
            .iter()
            .filter_map(|result| result.season_titles())
            .flat_map(|titles| {
                titles
                    .iter()
                    .map(|(title, season)| (title.to_string(), season))
            }),
    );
    type Scored<'s> = Vec<&'s (String, f64)>;
    let (season_scores, show_scores): (Scored<'_>, Scored<'_>) = title_scores
        .iter()
        .partition(|(title, _)| season_titles.contains(title));
    let best = max_of(season_scores.iter().map(|(_, score)| *score))?;
    if best <= max_of(show_scores.iter().map(|(_, score)| *score)).unwrap_or(0.0) {
        return None;
    }
    let named: Vec<&&(String, f64)> = season_scores
        .iter()
        .filter(|(_, score)| *score == best)
        .collect();
    let mut seasons: Vec<i32> = Vec::new();
    for (title, _) in &named {
        let season = season_titles.get(title).expect("a season title");
        if !seasons.contains(&season) {
            seasons.push(season);
        }
    }
    let [season] = seasons[..] else { return None };
    Some(TitleSeason {
        season,
        title: named[0].0.clone(),
    })
}

/// The highest value; `None` for none.
fn max_of(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.reduce(f64::max)
}

/// An arc at the end of a release title: romaji "-hen" (separators are spaces by then), English "Arc", Japanese and
/// Chinese 編/篇.
static ARC_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:[[:space:]](?:hen|arc)|[編篇])$").unwrap());
const ARC_ENDINGS: [&str; 4] = ["hen", "arc", "編", "篇"];

/// True when the searched title ends in an arc and the candidate has no season title that places it. A show whose own
/// title ends that way (Noah's Arc) is not an arc.
fn names_unplaced_arc(parsed_title: &str, group: &[&MediaSearchResult]) -> bool {
    if !ARC_SUFFIX.is_match(parsed_title.trim()) {
        return false;
    }
    let is_season_title = |title: &str| {
        group
            .iter()
            .filter_map(|result| result.season_titles())
            .any(|titles| titles.contains(title))
    };
    group
        .iter()
        .flat_map(|result| result.all_titles())
        .filter(|title| !is_season_title(title))
        .all(|title| {
            !ARC_ENDINGS
                .iter()
                .any(|ending| normalized_title(&title).ends_with(ending))
        })
}

/// The results whose aliases a provider looks up after a search: the first [`MAX_ALT_TITLES_LOOKUPS`] that don't
/// resemble the query by their own titles, in its order, of every kind of media.
pub fn awaiting_aliases(results: &[MediaSearchResult]) -> Vec<MediaSearchResult> {
    results
        .iter()
        .filter(|result| result.common().match_confidence < ALT_TITLES_CONFIDENCE_THRESHOLD)
        .take(MAX_ALT_TITLES_LOOKUPS)
        .cloned()
        .collect()
}

/// Merges one candidate's results across providers into a golden record with all their IDs.
pub fn consolidate(group: &[&MediaSearchResult], parsed_year: Option<&str>) -> CanonicalMedia {
    let best = group
        .iter()
        .find(|result| result.common().year.as_deref() == parsed_year)
        .unwrap_or(&group[0]);
    let imdb_id = group
        .iter()
        .find_map(|result| result.common().imdb_id.clone());
    let tmdb_id = group
        .iter()
        .find_map(|result| result.common().tmdb_id.clone());
    let common = best.common();
    let year = common
        .year
        .as_deref()
        .and_then(|year| year.parse::<i32>().ok());
    if best.is_show() {
        CanonicalMedia::TvShow(CanonicalShow {
            title: common.title.clone(),
            year,
            imdb_id,
            tmdb_id,
        })
    } else {
        CanonicalMedia::Movie(CanonicalMovie {
            title: common.title.clone(),
            year,
            imdb_id,
            tmdb_id,
        })
    }
}

/// The year's part of a candidate's score: the same year, one year off, a show that premiered earlier (slowly less,
/// to at least the floor), or a contradiction (negative: the candidate is discarded).
pub fn year_score(parsed_year: i32, candidate_year: i32, is_show: bool) -> f64 {
    let diff = parsed_year.wrapping_sub(candidate_year);
    if diff == 0 {
        EXACT_YEAR_SCORE
    } else if diff.wrapping_abs() == 1 {
        ADJACENT_YEAR_SCORE
    } else if is_show && diff > 1 {
        SHOW_YEAR_FLOOR.max(ADJACENT_YEAR_SCORE - f64::from(diff - 1) * SHOW_YEAR_DECAY)
    } else {
        YEAR_MISMATCH_SCORE
    }
}

/// The first few rejected candidates for a "No match" line, with a count of the rest.
fn listed(candidates: &[String]) -> String {
    let shown = candidates
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if candidates.len() > 3 {
        format!("{shown} and {} more", candidates.len() - 3)
    } else {
        shown
    }
}

/// A score with [digits] decimals, rounded half up. The whole part is divided and the fraction taken with a modulo, so
/// the sign of a value between -1 and 0 is lost (scores aren't negative).
pub fn format(value: f64, digits: u32) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    let factor = 10f64.powf(f64::from(digits));
    let scaled = round_to_int(value * factor);
    let divisor = factor as i32;
    let whole = scaled / divisor;
    let fraction = scaled.rem_euclid(divisor);
    format!("{whole}.{fraction:0>width$}", width = digits as usize)
}

/// Half up (`floor(x + 0.5)`), clamped to `i32`'s range.
fn round_to_int(value: f64) -> i32 {
    if value > f64::from(i32::MAX) {
        i32::MAX
    } else if value < f64::from(i32::MIN) {
        i32::MIN
    } else {
        (value + 0.5).floor() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn year_scores() {
        assert_eq!(year_score(2010, 2010, false), EXACT_YEAR_SCORE);
        assert_eq!(year_score(2010, 2011, false), ADJACENT_YEAR_SCORE);
        assert_eq!(year_score(2010, 2005, false), YEAR_MISMATCH_SCORE);
        assert_eq!(
            year_score(2022, 2019, true),
            ADJACENT_YEAR_SCORE - 2.0 * SHOW_YEAR_DECAY
        );
        assert_eq!(year_score(2060, 2010, true), SHOW_YEAR_FLOOR);
    }

    #[test]
    fn matches_of_equal_score_keep_the_order_of_the_results() {
        // The sort is stable; enough matches that an unstable one would reorder them.
        let results: Vec<MediaSearchResult> = (0..64)
            .map(|n| {
                MediaSearchResult::Movie(crate::domain::model::SearchResult {
                    title: "Inception".to_string(),
                    year: Some(if n % 2 == 0 { "2010" } else { "2011" }.to_string()),
                    tmdb_id: Some(n.to_string()),
                    provider: "tmdb".to_string(),
                    match_confidence: 100.0,
                    ..Default::default()
                })
            })
            .collect();
        let ranking = MatchRanker::new(None).rank(&results, "Inception", Some("2010"));
        let ids: Vec<String> = ranking
            .matches
            .iter()
            .map(|m| m.results[0].common().tmdb_id.clone().unwrap())
            .collect();
        let expected: Vec<String> = (0..64)
            .step_by(2)
            .chain((1..64).step_by(2))
            .map(|n: i32| n.to_string())
            .collect();
        assert_eq!(ids, expected);
    }

    #[test]
    fn formats_scores() {
        assert_eq!(format(25.0, 2), "25.00");
        assert_eq!(format(17.5, 2), "17.50");
        assert_eq!(format(0.125, 2), "0.13");
        assert_eq!(
            format(-0.5, 2),
            "0.50",
            "the division and the modulo lose the sign of -0.5"
        );
        assert_eq!(format(f64::NAN, 2), "NaN");
    }
}
