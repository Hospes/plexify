//! The searching and ranking the show and movie matchers share (Kotlin: `MatchSearch.kt`): a search with the alias
//! lookups that could change its match, a ranking printed as it was decided, the record the ID in a path names ranked
//! as a search result, and the year closing a name read as part of the title.

use super::repository::MetadataRepository;
use crate::data::MetadataResult;
use crate::domain::matching::ranker::{
    MatchRanker, RankedMatch, Ranking, awaiting_aliases, consolidate, format, year_score,
};
use crate::domain::matching::similarity::calculate_title_confidence;
use crate::domain::model::{CanonicalMedia, MediaId, MediaSearchResult};
use crate::domain::naming::path_formatter::is_named_by_id;
use crate::kotlin::double;
use crate::logging::Log;

/// The kind of result a matcher takes from a search (Kotlin: the type `searchFor` filters by).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Show,
}

impl Kind {
    fn takes(self, result: &MediaSearchResult) -> bool {
        result.is_show() == (self == Kind::Show)
    }

    fn of(self, results: Vec<MediaSearchResult>) -> Vec<MediaSearchResult> {
        results
            .into_iter()
            .filter(|result| self.takes(result))
            .collect()
    }
}

/// Every result found, and the ranked candidates.
pub type Found = (Vec<MediaSearchResult>, Vec<RankedMatch>);

pub struct MatchSearch {
    pub ranker: MatchRanker,
}

impl MatchSearch {
    pub fn new(ranker: MatchRanker) -> MatchSearch {
        MatchSearch { ranker }
    }

    /// The [kind] results of [search] for [title] and [year], with their aliases looked up only when they could change
    /// the best match the caller takes among those [accepts] keeps. The lookups are those the provider always made,
    /// for the same results with every kind counted, with the same failure rule. Fails when the search or the lookups
    /// failed.
    #[allow(clippy::too_many_arguments)]
    pub fn search_for(
        &self,
        log: &Log,
        metadata: &MetadataRepository,
        kind: Kind,
        title: &str,
        year: Option<&str>,
        accepts: &dyn Fn(&CanonicalMedia) -> bool,
        search: impl FnOnce() -> MetadataResult<Vec<MediaSearchResult>>,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        let results = search()?;
        let of_kind = kind.of(results.clone());
        if !self.ranker.aliases_can_change_winner(
            &of_kind,
            &awaiting_aliases(&results),
            title,
            year,
            accepts,
        ) {
            return Ok(of_kind);
        }
        log.indent().debug(&format!(
            "Alternative titles may change the match for '{title}'; looking them up"
        ));
        Ok(kind.of(metadata.with_alternative_titles(log, results, title)?))
    }

    /// The ranking of [results], with how each candidate scored printed in verbose mode. When none qualifies, the
    /// reason is reported unless [report_miss] is false (a ranking that a second search may redo).
    pub fn rank(
        &self,
        log: &Log,
        results: &[MediaSearchResult],
        parsed_title: &str,
        parsed_year: Option<&str>,
        report_miss: bool,
    ) -> Ranking {
        let ranking = self.ranker.rank(results, parsed_title, parsed_year);
        print(log, &ranking, parsed_title, report_miss);
        ranking
    }

    /// Reports why [ranking], ranked for [parsed_title] without reporting its miss, matched nothing, once no other
    /// search follows. How each candidate scored is printed again in verbose mode.
    pub fn report_miss(&self, log: &Log, ranking: &Ranking, parsed_title: &str) {
        print(log, ranking, parsed_title, true);
    }

    /// [record], the [kind] the ID in the path names, ranked as a search result for the parsed title and year is, so a
    /// tag that isn't this file's gives way to the title search. A title named by its ID ("tmdb-1721501") has no title
    /// to rank: the ID holds when the record's title is one plexify names by its ID and its year doesn't contradict
    /// the name's. `None`, with the reason reported, when the ID doesn't hold or names nothing.
    pub fn rank_by_id(
        &self,
        log: &Log,
        id: &MediaId,
        record: Option<&MediaSearchResult>,
        kind: &str,
        parsed_title: &str,
        parsed_year: Option<&str>,
    ) -> Option<RankedMatch> {
        let Some(record) = record else {
            log.status(&format!(
                "No {kind} has the ID {id} in the path; matching by title"
            ));
            return None;
        };
        let common = record.common();
        let year = common
            .year
            .as_ref()
            .map_or(String::new(), |year| format!(" ({year})"));
        let found = format!("'{}'{year}", common.title);
        if !id.from_title {
            let confidence = record
                .all_titles()
                .iter()
                .map(|title| calculate_title_confidence(parsed_title, title))
                .reduce(double::max)
                .expect("a record has its own title");
            let mut ranked = record.clone();
            match &mut ranked {
                MediaSearchResult::Movie(result) | MediaSearchResult::TvShow(result, _) => {
                    result.match_confidence = confidence
                }
            }
            let ranking = self.rank(log, &[ranked], parsed_title, parsed_year, false);
            return match ranking.matches.into_iter().next() {
                Some(matched) => Some(matched),
                None => {
                    let parsed_year =
                        parsed_year.map_or(String::new(), |year| format!(" ({year})"));
                    log.status(&format!(
                        "Warning: the ID {id} in the path is the {kind} {found}, not '{parsed_title}'{parsed_year}; \
                         matching by title"
                    ));
                    None
                }
            };
        }
        if !is_named_by_id(&common.title) {
            log.debug(&format!("'{id}' is a title: the {kind} {id} is {found}"));
            return None;
        }
        let parsed_y = parsed_year.and_then(|year| year.parse::<i32>().ok());
        let record_y = common
            .year
            .as_deref()
            .and_then(|year| year.parse::<i32>().ok());
        if let (Some(parsed_y), Some(record_y)) = (parsed_y, record_y)
            && year_score(parsed_y, record_y, record.is_show()) < 0.0
        {
            log.status(&format!(
                "Warning: the ID {id} in the path is the {kind} {found}, not from {parsed_y}; matching by title"
            ));
            return None;
        }
        Some(RankedMatch {
            media: consolidate(&[record], parsed_year),
            title_similarity: 1.0,
            year_score: None,
            title_season: None,
            names_unplaced_arc: false,
            score: 0.0,
            results: Vec::new(),
        })
    }

    /// The year closing a name read as part of its title: "[title] [year]" searched as the whole title, after the
    /// search for [title] found [found], ranked as [ranking] with no match from [year] ([no_match] says so in verbose
    /// mode). Only a result whose title has the year counts. Its match wins if it scores higher; else [ranking]
    /// stands, and its miss, if any, is reported. Gives every result found, with the ranked candidates. Fails when the
    /// search failed and [ranking] has no candidate.
    #[allow(clippy::too_many_arguments)]
    pub fn with_year_in_title(
        &self,
        log: &Log,
        metadata: &MetadataRepository,
        kind: Kind,
        title: &str,
        year: &str,
        found: Vec<MediaSearchResult>,
        ranking: Ranking,
        no_match: &str,
    ) -> MetadataResult<Found> {
        let joined_title = format!("{title} {year}");
        let names_year = |media: &CanonicalMedia| match media {
            CanonicalMedia::Movie(movie) => movie.title.contains(year),
            CanonicalMedia::TvShow(show) => show.title.contains(year),
        };
        log.debug(&format!(
            "{no_match}; trying '{joined_title}' as the whole title"
        ));
        let joined = unless_failed_after(
            log,
            self.search_for(
                log,
                metadata,
                kind,
                &joined_title,
                None,
                &names_year,
                || metadata.search(log, &joined_title, None),
            ),
            &ranking.matches,
        )?;
        let joined_ranking: Vec<RankedMatch> = self
            .rank(log, &joined, &joined_title, None, false)
            .matches
            .into_iter()
            .filter(|candidate| names_year(&candidate.media))
            .collect();
        let mut all = found;
        all.extend(joined);
        if let Some(joined_score) = joined_ranking.first().map(|candidate| candidate.score)
            && joined_score > ranking.matches.first().map_or(0.0, |best| best.score)
        {
            log.debug(&format!(
                "'{joined_title}' matches better ({})",
                format(joined_score, 2)
            ));
            return Ok((all, joined_ranking));
        }
        if ranking.matches.is_empty() {
            self.report_miss(log, &ranking, title);
        }
        Ok((all, ranking.matches))
    }
}

fn print(log: &Log, ranking: &Ranking, parsed_title: &str, report_miss: bool) {
    let log = log.indent();
    for line in &ranking.trace {
        log.debug(line);
    }
    if let Some(reason) = &ranking.miss {
        if report_miss {
            log.status(&format!("No match for '{parsed_title}': {reason}"));
        } else {
            log.debug(&format!("No match yet: {reason}"));
        }
    }
}

/// This result of a search that followed one finding [found]: a failure is left out (as no results) when [found] has
/// a candidate; with none yet, the failed search decides the file.
pub fn unless_failed_after<T>(
    log: &Log,
    result: MetadataResult<Vec<T>>,
    found: &[RankedMatch],
) -> MetadataResult<Vec<T>> {
    match result {
        Ok(results) => Ok(results),
        Err(error) if found.is_empty() => Err(error),
        Err(error) => {
            log.debug(&format!("Search failed: {}", error.message()));
            Ok(Vec::new())
        }
    }
}
