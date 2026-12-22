//! TMDB's endpoints as a [`MetadataProvider`] (Kotlin: `TmdbProvider`). [`TmdbHttp`] sends the requests; [`dto`]
//! reads the answers.

use super::dto::{
    self, AlternativeTitlesDto, EpisodeGroupDto, EpisodeGroupSummary, ExternalIdsDto, FindResponse,
    MediaItem, MovieDetails, MovieItem, Results, Season, TvDetails,
};
use super::http::{TmdbHttp, ends_lookups};
use crate::data::{
    AliasCache, AliasLookup, ErrorKind, MetadataError, MetadataProvider, MetadataResult,
};
use crate::domain::episode_group::SEASON_LIKE_TYPES;
use crate::domain::matching::scoring::{ALT_TITLES_CONFIDENCE_THRESHOLD, MAX_ALT_TITLES_LOOKUPS};
use crate::domain::matching::similarity::calculate_title_confidence;
use crate::domain::model::{
    AlternativeTitles, CanonicalMedia, CanonicalSeason, CanonicalShow, Database, EpisodeGroup,
    EpisodeGroupType, ExternalIds, MediaId, MediaSearchResult,
};
use crate::kotlin::double;

/// Cap on extra API calls per show: popular shows can carry a dozen community-made groups.
const MAX_EPISODE_GROUP_LOOKUPS: usize = 6;
/// Shows often carry an absolute order with and one without specials; both are fetched so they can agree.
const MAX_ABSOLUTE_GROUP_LOOKUPS: usize = 2;

pub struct TmdbProvider {
    http: TmdbHttp,
}

/// A value Kotlin puts into a string template: `null` prints as "null".
fn template(value: Option<&str>) -> &str {
    value.unwrap_or("null")
}

impl TmdbProvider {
    pub fn new(http: TmdbHttp) -> TmdbProvider {
        TmdbProvider { http }
    }

    /// One cheap call before a run, so wrong or revoked credentials fail once and clearly.
    pub fn verify_credentials(&self) -> MetadataResult<()> {
        let result = self.http.get("authentication", &[], false, &|| {
            "verifying credentials".to_string()
        });
        self.http.catching(result.map(|_| ()))
    }

    /// TMDB matches aliases server-side (e.g. romaji anime titles), but the search response only carries the
    /// localized and original titles. For results that don't resemble the query by either, pull the alternative
    /// titles so scoring can see the alias: the first [`MAX_ALT_TITLES_LOOKUPS`] such results, in TMDB's order. A
    /// cached alias set still counts toward the limit, so it reaches the results a fetch would have.
    ///
    /// A lookup for a record TMDB doesn't have (HTTP 404) leaves its result as it is. Any other failure fails the
    /// search unless a result resembles the query anyway: the missing alias may be the match. One with no answer, or
    /// still rate-limited after its retries, also ends the lookups; after another HTTP error the next ones go on.
    fn look_up_alternative_titles(
        &self,
        results: Vec<MediaSearchResult>,
        title: &str,
        cache: &mut dyn AliasCache,
        with_external_ids: bool,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        let mut lookups = 0;
        let mut failed: Option<MetadataError> = None;
        let mut stopped = false;
        let mut enriched = Vec::with_capacity(results.len());
        for result in results {
            if stopped
                || result.common().match_confidence >= ALT_TITLES_CONFIDENCE_THRESHOLD
                || lookups >= MAX_ALT_TITLES_LOOKUPS
            {
                enriched.push(result);
                continue;
            }
            lookups += 1;
            let mut fetch = || {
                if with_external_ids {
                    self.alternative_titles_with_external_ids(&result)
                } else {
                    self.alternative_titles(&result).map(|aliases| AliasLookup {
                        aliases,
                        external_ids: None,
                    })
                }
            };
            match cache.get_or_fetch(&result, &mut fetch) {
                Ok(aliases) => enriched.push(with_aliases(result, &aliases, title)),
                Err(error) => {
                    if ends_lookups(&error) {
                        stopped = true;
                    }
                    failed.get_or_insert(error);
                    enriched.push(result);
                }
            }
        }
        if let Some(failure) = failed
            && !enriched
                .iter()
                .any(|result| result.common().match_confidence >= ALT_TITLES_CONFIDENCE_THRESHOLD)
        {
            return Err(failure);
        }
        Ok(enriched)
    }

    /// A 404 is an answer: TMDB has no such record, so it has no aliases either.
    fn alternative_titles(&self, result: &MediaSearchResult) -> MetadataResult<AlternativeTitles> {
        let kind = if result.is_show() { "tv" } else { "movie" };
        let path = format!(
            "{kind}/{}/alternative_titles",
            template(result.common().tmdb_id.as_deref())
        );
        let action = || format!("fetching alternative titles of '{}'", result.common().title);
        match self
            .http
            .get_json::<AlternativeTitlesDto>(&path, &[], true, &action)
        {
            Ok(titles) => Ok(titles.to_domain_model()),
            Err(error) if error.is(ErrorKind::NotFound) => Ok(AlternativeTitles::default()),
            Err(error) => Err(error),
        }
    }

    /// The record's details with its aliases (and a show's external IDs) appended: the request [movie] and [show]
    /// send. A 404 is an answer for the aliases, but leaves the IMDb ID to its own lookup.
    fn alternative_titles_with_external_ids(
        &self,
        result: &MediaSearchResult,
    ) -> MetadataResult<AliasLookup> {
        let action = || format!("fetching alternative titles of '{}'", result.common().title);
        let id = template(result.common().tmdb_id.as_deref());
        let lookup = if result.is_show() {
            self.http
                .get_json::<TvDetails>(
                    &format!("tv/{id}"),
                    &[("append_to_response", "alternative_titles,external_ids")],
                    true,
                    &action,
                )
                .map(|details| details.to_alias_lookup())
        } else {
            self.http
                .get_json::<MovieDetails>(
                    &format!("movie/{id}"),
                    &[("append_to_response", "alternative_titles")],
                    true,
                    &action,
                )
                .map(|details| details.to_alias_lookup())
        };
        match lookup {
            Err(error) if error.is(ErrorKind::NotFound) => Ok(AliasLookup::default()),
            lookup => lookup,
        }
    }

    fn find(&self, id: &MediaId) -> MetadataResult<FindResponse> {
        self.http.get_json(
            &format!("find/{}", id.id),
            &[("external_source", "imdb_id")],
            false,
            &|| format!("looking up {id}"),
        )
    }

    fn movie_by_id(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        let tmdb_id = match id.database {
            Database::Tmdb => id.id.clone(),
            Database::Imdb => match self.find(id)?.movie_results.into_iter().next() {
                Some(movie) => movie.id.to_string(),
                None => {
                    return Err(MetadataError::new(
                        ErrorKind::NotFound,
                        format!("No movie found for {id}"),
                    ));
                }
            },
        };
        self.http
            .get_json::<MovieDetails>(
                &format!("movie/{tmdb_id}"),
                &[("append_to_response", "alternative_titles")],
                false,
                &|| format!("looking up movie {id}"),
            )
            .map(|details| details.to_domain_model())
    }

    fn show_by_id(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        let tmdb_id = match id.database {
            Database::Tmdb => id.id.clone(),
            Database::Imdb => match self.find(id)?.tv_results.into_iter().next() {
                Some(show) => show.id.to_string(),
                None => {
                    return Err(MetadataError::new(
                        ErrorKind::NotFound,
                        format!("No show found for {id}"),
                    ));
                }
            },
        };
        self.http
            .get_json::<TvDetails>(
                &format!("tv/{tmdb_id}"),
                &[("append_to_response", "alternative_titles,external_ids")],
                false,
                &|| format!("looking up show {id}"),
            )
            .map(|details| details.to_domain_model())
    }

    fn fetch_episode_groups(&self, show: &CanonicalShow) -> MetadataResult<Vec<EpisodeGroup>> {
        let Some(tmdb_id) = &show.tmdb_id else {
            return Err(required("TMDb ID is required to fetch episode groups."));
        };
        let summaries: Results<EpisodeGroupSummary> =
            self.http
                .get_json(&format!("tv/{tmdb_id}/episode_groups"), &[], false, &|| {
                    format!("fetching episode groups of '{}'", show.title)
                })?;
        // Each group's episodes take one more call, so fetch only orderings that can stand in for seasons, most
        // trusted first, plus a couple of absolute orderings for absolute-numbered releases ("One Piece - 1071").
        // Story-arc orderings are skipped.
        let typed: Vec<(&EpisodeGroupSummary, EpisodeGroupType)> = summaries
            .results
            .iter()
            .filter_map(|summary| dto::episode_group_type(summary.kind).map(|kind| (summary, kind)))
            .collect();
        let rank = |kind: EpisodeGroupType| SEASON_LIKE_TYPES.iter().position(|&like| like == kind);
        let mut season_like: Vec<_> = typed
            .iter()
            .filter(|(_, kind)| rank(*kind).is_some())
            .copied()
            .collect();
        season_like.sort_by_key(|&(_, kind)| rank(kind));
        season_like.truncate(MAX_EPISODE_GROUP_LOOKUPS);
        let absolute = typed
            .iter()
            .filter(|(_, kind)| *kind == EpisodeGroupType::Absolute)
            .take(MAX_ABSOLUTE_GROUP_LOOKUPS)
            .copied();
        season_like
            .into_iter()
            .chain(absolute)
            .map(|(summary, kind)| {
                self.http
                    .get_json::<EpisodeGroupDto>(
                        &format!("tv/episode_group/{}", summary.id),
                        &[],
                        false,
                        &|| {
                            format!(
                                "fetching episode group '{}' of '{}'",
                                summary.name, show.title
                            )
                        },
                    )
                    .map(|group| group.to_domain_model(show, kind))
            })
            .collect()
    }
}

fn required(message: &str) -> MetadataError {
    MetadataError::new(ErrorKind::IllegalArgument, message)
}

/// [result] with the aliases of its record, and its confidence recomputed over every title it now has. A show's
/// season titles leave out its own titles, which name it as a whole whatever season a tag gives them.
fn with_aliases(
    result: MediaSearchResult,
    aliases: &AlternativeTitles,
    query: &str,
) -> MediaSearchResult {
    if aliases.titles.is_empty() {
        return result;
    }
    let mut enriched = match result {
        MediaSearchResult::Movie(mut movie) => {
            movie.alternative_titles = aliases.titles.clone();
            MediaSearchResult::Movie(movie)
        }
        MediaSearchResult::TvShow(mut show, _) => {
            show.alternative_titles = aliases.titles.clone();
            let seasons = dto::without_own_titles(
                &aliases.season_titles,
                &show.title,
                show.original_title.as_deref(),
            );
            MediaSearchResult::TvShow(show, seasons)
        }
    };
    let confidence = enriched
        .all_titles()
        .iter()
        .map(|title| calculate_title_confidence(query, title))
        .reduce(double::max)
        .expect("a result has its own title");
    match &mut enriched {
        MediaSearchResult::Movie(result) | MediaSearchResult::TvShow(result, _) => {
            result.match_confidence = confidence
        }
    }
    enriched
}

impl MetadataProvider for TmdbProvider {
    fn id(&self) -> &str {
        "tmdb"
    }

    fn supported_ids(&self) -> &[&str] {
        &["tmdbid", "imdbid"]
    }

    fn search(&self, title: &str, _year: Option<&str>) -> MetadataResult<Vec<MediaSearchResult>> {
        let found = self.http.get_json::<Results<MediaItem>>(
            "search/multi",
            // Every movie and show, adult-rated ones included.
            &[("query", title), ("include_adult", "true"), ("page", "1")],
            false,
            &|| format!("searching for '{title}'"),
        );
        self.http.catching(found.map(|found| {
            found
                .results
                .iter()
                .filter_map(|item| item.to_domain_model(title))
                .collect()
        }))
    }

    fn search_movies(&self, title: &str, year: &str) -> MetadataResult<Vec<MediaSearchResult>> {
        // `year` matches a release in any country, not only the primary one, so a film whose TMDB date is its
        // premiere is still found by the year of a later release.
        let found = self.http.get_json::<Results<MovieItem>>(
            "search/movie",
            &[
                ("query", title),
                ("year", year),
                ("include_adult", "true"),
                ("page", "1"),
            ],
            false,
            &|| format!("searching for '{title}' ({year})"),
        );
        self.http.catching(found.map(|found| {
            found
                .results
                .iter()
                .map(|item| item.to_domain_model(title))
                .collect()
        }))
    }

    fn with_alternative_titles(
        &self,
        results: Vec<MediaSearchResult>,
        title: &str,
        cache: &mut dyn AliasCache,
        with_external_ids: bool,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        self.http.catching(self.look_up_alternative_titles(
            results,
            title,
            cache,
            with_external_ids,
        ))
    }

    /// One request brings the record with what a search result gets in extra calls: its alternative titles and its
    /// IMDb ID. An IMDb ID is first found among TMDB's movies.
    fn movie(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        self.http.catching(self.movie_by_id(id))
    }

    /// As [movie](TmdbProvider::movie), with the titles the show's seasons have of their own.
    fn show(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        self.http.catching(self.show_by_id(id))
    }

    fn season(&self, show: &CanonicalShow, season: i32) -> MetadataResult<CanonicalSeason> {
        let fetched = match &show.tmdb_id {
            None => Err(required("TMDb ID is required to fetch season details.")),
            Some(tmdb_id) => self
                .http
                .get_json::<Season>(
                    &format!("tv/{tmdb_id}/season/{season}"),
                    &[],
                    false,
                    &|| format!("fetching season {season} of '{}'", show.title),
                )
                .map(|found| found.to_domain_model(show)),
        };
        self.http.catching(fetched)
    }

    fn episode_groups(&self, show: &CanonicalShow) -> MetadataResult<Vec<EpisodeGroup>> {
        self.http.catching(self.fetch_episode_groups(show))
    }

    /// Search results carry no external IDs, so this is one extra call for the winning match.
    fn external_ids(&self, media: &CanonicalMedia) -> MetadataResult<ExternalIds> {
        let (kind, tmdb_id, title) = match media {
            CanonicalMedia::Movie(movie) => ("movie", &movie.tmdb_id, &movie.title),
            CanonicalMedia::TvShow(show) => ("tv", &show.tmdb_id, &show.title),
        };
        let fetched = match tmdb_id {
            None => Err(required("TMDb ID is required to fetch external IDs.")),
            Some(tmdb_id) => self
                .http
                .get_json::<ExternalIdsDto>(
                    &format!("{kind}/{tmdb_id}/external_ids"),
                    &[],
                    false,
                    &|| format!("fetching external IDs of '{title}'"),
                )
                .map(|ids| ids.to_domain_model()),
        };
        self.http.catching(fetched)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::NoAliasCache;
    use crate::data::tmdb::{
        HttpRequest, HttpResponse, Source, TmdbCredentials, TmdbTimeouts, Transport, TransportError,
    };
    use crate::domain::model::{CanonicalMovie, SearchResult};

    const KEY: &str = "secret-key";

    /// Answers every request with a web page, whose error names the request's URL in its cause.
    struct WebPage;

    impl Transport for WebPage {
        fn get(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            Ok(HttpResponse {
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                body: b"<html>busy</html>".to_vec(),
            })
        }
    }

    /// Fails every request with a message that names its URL.
    struct NoRoute;

    impl Transport for NoRoute {
        fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            Err(TransportError::Failed(format!(
                "no route to {}",
                request.url()
            )))
        }
    }

    fn provider(transport: Box<dyn Transport>) -> TmdbProvider {
        let credentials = TmdbCredentials {
            api_key: Some(KEY.to_string()),
            access_token: None,
            source: Source::User,
        };
        TmdbProvider::new(TmdbHttp::new(
            credentials,
            TmdbTimeouts::default(),
            transport,
        ))
    }

    /// What each call of the provider that reads a body fails with, by its name.
    fn failures(transport: fn() -> Box<dyn Transport>) -> Vec<(&'static str, MetadataError)> {
        let tmdb = || provider(transport());
        let show = CanonicalShow {
            title: "Show".to_string(),
            year: None,
            imdb_id: None,
            tmdb_id: Some("1".to_string()),
        };
        let movie = CanonicalMedia::Movie(CanonicalMovie {
            title: "Movie".to_string(),
            year: None,
            imdb_id: None,
            tmdb_id: Some("2".to_string()),
        });
        let id = |database, id: &str| MediaId {
            database,
            id: id.to_string(),
            from_title: false,
        };
        let aliases = |with_external_ids| {
            let result = MediaSearchResult::Movie(SearchResult {
                title: "Movie".to_string(),
                tmdb_id: Some("2".to_string()),
                ..SearchResult::default()
            });
            tmdb()
                .with_alternative_titles(
                    vec![result],
                    "Query",
                    &mut NoAliasCache,
                    with_external_ids,
                )
                .unwrap_err()
        };
        vec![
            ("search", tmdb().search("Query", None).unwrap_err()),
            (
                "search_movies",
                tmdb().search_movies("Query", "2010").unwrap_err(),
            ),
            ("alternative titles", aliases(false)),
            ("alternative titles with IDs", aliases(true)),
            ("movie", tmdb().movie(&id(Database::Tmdb, "2")).unwrap_err()),
            (
                "movie by IMDb ID",
                tmdb().movie(&id(Database::Imdb, "tt2")).unwrap_err(),
            ),
            ("show", tmdb().show(&id(Database::Tmdb, "1")).unwrap_err()),
            (
                "show by IMDb ID",
                tmdb().show(&id(Database::Imdb, "tt1")).unwrap_err(),
            ),
            ("season", tmdb().season(&show, 1).unwrap_err()),
            ("episode groups", tmdb().episode_groups(&show).unwrap_err()),
            ("external IDs", tmdb().external_ids(&movie).unwrap_err()),
        ]
    }

    /// `--verbose` prints an error with its cause, so no call may let the key through in either.
    #[test]
    fn no_failure_shows_the_api_key() {
        let mut all = failures(|| Box::new(WebPage));
        all.extend(failures(|| Box::new(NoRoute)));
        all.push((
            "verify_credentials",
            provider(Box::new(NoRoute))
                .verify_credentials()
                .unwrap_err(),
        ));
        for (call, error) in all {
            assert_eq!(error.kind(), ErrorKind::Redacted, "{call}: {error:?}");
            assert!(!format!("{error:?}").contains(KEY), "{call}: {error:?}");
        }
    }
}
