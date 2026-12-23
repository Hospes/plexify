//! The movie a movie file is, with its external IDs: the movie the ID in its path names, else the best its title
//! matches (Kotlin: `MovieMatcher.kt`).

use std::cmp::Ordering;

use super::describe_movie;
use super::match_search::{Found, Kind, MatchSearch, unless_failed_after};
use super::repository::MetadataRepository;
use crate::data::MetadataResult;
use crate::domain::matching::ranker::RankedMatch;
use crate::domain::matching::scoring::{EXACT_YEAR_SCORE, MIN_NUMBERED_MOVIE_SIMILARITY};
use crate::domain::model::{CanonicalMedia, CanonicalMovie, MediaSearchResult, Movie};
use crate::logging::Log;

/// The movie a file is, or why it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovieMatch {
    Found(CanonicalMovie),
    /// The searches found no movie at all.
    NoResults,
    /// No movie found matches confidently, or a name whose number may be an episode's has no sure match.
    NoConfidentMatch,
}

pub struct MovieMatcher<'a> {
    pub metadata: &'a MetadataRepository,
    pub search: &'a MatchSearch,
    pub title_override: Option<&'a str>,
    pub year_override: Option<&'a str>,
}

impl MovieMatcher<'_> {
    /// The [`MovieMatch`] for [parsed]. Fails when a lookup failed: that says nothing about the movie, so the file is a
    /// failure.
    pub fn find(&self, log: &Log, parsed: &Movie) -> MetadataResult<MovieMatch> {
        if let Some(movie) = self.find_movie_by_id(&log.indent(), parsed)? {
            return Ok(MovieMatch::Found(movie));
        }
        let (results, ranking) = self.look_up_movie(log, &parsed.title, parsed.year.as_deref())?;
        if results.is_empty() {
            return Ok(MovieMatch::NoResults);
        }
        let Some(best) = ranking.into_iter().next() else {
            return Ok(MovieMatch::NoConfidentMatch);
        };
        if parsed.as_episode.is_some() && !self.is_sure_match(log, parsed, &best)? {
            return Ok(MovieMatch::NoConfidentMatch);
        }
        let CanonicalMedia::Movie(best) = best.media else {
            return Ok(MovieMatch::NoConfidentMatch);
        };
        self.metadata
            .movie_with_imdb_id(log, best)
            .map(MovieMatch::Found)
    }

    /// Whether [best] is surely the movie of [parsed], whose number may be an episode's: a similar title, a year that
    /// fits, no ID in the path that names something else, and no show the name may mean ([`may_mean`]). Fails when a
    /// lookup of the shows' aliases failed and no show resembles the name by a title already known.
    fn is_sure_match(&self, log: &Log, parsed: &Movie, best: &RankedMatch) -> MetadataResult<bool> {
        // Its movie would have been the match: the ID may be the show's.
        if parsed.media_id.is_some() {
            log.debug("The number may be an episode's, and the ID in the path is no such movie's");
            return Ok(false);
        }
        if best.title_similarity < MIN_NUMBERED_MOVIE_SIMILARITY || best.year_score.is_none() {
            log.debug("The number may be an episode's, and no movie has this title and year");
            return Ok(false);
        }
        log.debug("The number may be an episode's; looking for a show the name may mean");
        let (title, year) = (&parsed.title, parsed.year.as_deref());
        let all = |_: &CanonicalMedia| true;
        // The shows alone, so the few alias lookups of a search all go to them.
        let search = || {
            let mut results = self.metadata.search(log, title, year)?;
            results.retain(MediaSearchResult::is_show);
            Ok(results)
        };
        let shows =
            self.search
                .search_for(log, self.metadata, Kind::Show, title, year, &all, search)?;
        let ranking = self.search.rank(log, &shows, title, year, false);
        Ok(!ranking.matches.iter().any(|show| may_mean(show, best)))
    }

    /// The movie the ID in the path names, with its external IDs; `None` when the path names none or it isn't this
    /// file's movie, so the title is searched. Fails when the lookup failed.
    fn find_movie_by_id(
        &self,
        log: &Log,
        parsed: &Movie,
    ) -> MetadataResult<Option<CanonicalMovie>> {
        let Some(id) = &parsed.media_id else {
            return Ok(None);
        };
        log.debug(&format!("Looking up the movie {id} in the path"));
        let record = self.metadata.find_movie(log, id)?;
        let ranked = self.search.rank_by_id(
            log,
            id,
            record.as_ref(),
            "movie",
            &parsed.title,
            parsed.year.as_deref(),
        );
        let movie = match ranked.map(|ranked| ranked.media) {
            Some(CanonicalMedia::Movie(movie)) => {
                Some(self.metadata.movie_with_imdb_id(log, movie)?)
            }
            _ => None,
        };
        if let Some(movie) = &movie {
            log.status(&format!(
                "Matched movie by the ID in its path: {}",
                describe_movie(movie)
            ));
        }
        Ok(movie)
    }

    /// Every movie result found for [title] and [year], with the ranked candidates. Fails when a search failed and
    /// nothing else found a candidate.
    ///
    /// The general search returns one page and ignores the year, so when its best match is not from the filename
    /// year, two more searches follow: the same title with the year, which finds a remade film missing from that
    /// page, then, unless the user set the title or the year, the year read as part of the title.
    fn look_up_movie(&self, log: &Log, title: &str, year: Option<&str>) -> MetadataResult<Found> {
        let all = |_: &CanonicalMedia| true;
        let first =
            self.search
                .search_for(log, self.metadata, Kind::Movie, title, year, &all, || {
                    self.metadata.search(log, title, year)
                })?;
        let first_ranking = self
            .search
            .rank(log, &first, title, year, year.is_none())
            .matches;
        let Some(year) = year else {
            return Ok((first, first_ranking));
        };
        if best_year(&first_ranking).as_deref() == Some(year) {
            return Ok((first, first_ranking));
        }

        log.debug(&format!(
            "No match from {year} among the first results; searching again with the year"
        ));
        let by_year = unless_failed_after(
            log,
            self.search.search_for(
                log,
                self.metadata,
                Kind::Movie,
                title,
                Some(year),
                &all,
                || self.metadata.search_movies(log, title, year),
            ),
            &first_ranking,
        )?;
        let merged = merged_with(first, by_year);
        let ranking = self.search.rank(log, &merged, title, Some(year), false);

        if best_year(&ranking.matches).as_deref() != Some(year)
            && self.title_override.is_none()
            && self.year_override.is_none()
        {
            return self.search.with_year_in_title(
                log,
                self.metadata,
                Kind::Movie,
                title,
                year,
                merged,
                ranking,
                &format!("Still no match from {year}"),
            );
        }
        if ranking.matches.is_empty() {
            self.search.report_miss(log, &ranking, title);
        }
        Ok((merged, ranking.matches))
    }
}

/// Whether a name that [movie] matches may mean [show] instead. The scores alone don't tell: a show that premiered
/// before the name's year scores low, though the year may be a later season's ("The Boys (2020)"). So a title closer
/// than the movie's is enough, or one as close when the movie isn't from that very year.
fn may_mean(show: &RankedMatch, movie: &RankedMatch) -> bool {
    let is_from_that_year = movie.year_score == Some(EXACT_YEAR_SCORE);
    show.score >= movie.score
        || show.title_similarity > movie.title_similarity
        || (show.title_similarity == movie.title_similarity && !is_from_that_year)
}

/// These results and [later] ones, each record once, in the order first found (it breaks ties). A record both
/// searches found keeps the copy with the most aliases, then the higher confidence, else the first: each search looks
/// up the aliases of a few results only, and the other copy may lack the alias that names the film.
fn merged_with(
    first: Vec<MediaSearchResult>,
    later: Vec<MediaSearchResult>,
) -> Vec<MediaSearchResult> {
    let mut groups: Vec<((String, String), Vec<MediaSearchResult>)> = Vec::new();
    for result in first.into_iter().chain(later) {
        let common = result.common();
        let key = (
            common.provider.clone(),
            common.tmdb_id.clone().unwrap_or_else(|| {
                format!(
                    "{}:{}",
                    common.title,
                    common.year.as_deref().unwrap_or("null")
                )
            }),
        );
        match groups.iter_mut().find(|(existing, _)| *existing == key) {
            Some((_, copies)) => copies.push(result),
            None => groups.push((key, vec![result])),
        }
    }
    groups
        .into_iter()
        .map(|(_, copies)| {
            // `maxWith` keeps the first of equal copies.
            let mut copies = copies.into_iter();
            let mut best = copies.next().expect("a group has a copy");
            for copy in copies {
                if compare_copies(&best, &copy) == Ordering::Less {
                    best = copy;
                }
            }
            best
        })
        .collect()
}

fn compare_copies(a: &MediaSearchResult, b: &MediaSearchResult) -> Ordering {
    let (a, b) = (a.common(), b.common());
    a.alternative_titles
        .len()
        .cmp(&b.alternative_titles.len())
        .then_with(|| a.match_confidence.total_cmp(&b.match_confidence))
}

fn best_year(ranking: &[RankedMatch]) -> Option<String> {
    match ranking.first().map(|best| &best.media) {
        Some(CanonicalMedia::Movie(movie)) => movie.year.map(|year| year.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::SearchResult;

    #[test]
    fn a_record_both_searches_found_keeps_the_copy_with_more_aliases_then_the_higher_confidence() {
        let copy = |title: &str, aliases: usize, match_confidence: f64| {
            MediaSearchResult::Movie(SearchResult {
                title: title.to_string(),
                tmdb_id: Some("1".to_string()),
                alternative_titles: vec!["Alias".to_string(); aliases],
                match_confidence,
                ..SearchResult::default()
            })
        };
        let kept = |first, later| {
            merged_with(vec![first], vec![later])[0]
                .common()
                .title
                .clone()
        };
        assert_eq!(kept(copy("a", 0, 90.0), copy("b", 1, 10.0)), "b");
        assert_eq!(kept(copy("a", 1, 10.0), copy("b", 0, 90.0)), "a");
        assert_eq!(kept(copy("a", 1, 10.0), copy("b", 1, 90.0)), "b");
        assert_eq!(kept(copy("a", 1, 90.0), copy("b", 1, 10.0)), "a");
        assert_eq!(kept(copy("a", 1, 50.0), copy("b", 1, 50.0)), "a");
    }
}
