//! The run's only way to the metadata providers, and what it keeps of their answers (Kotlin: `MetadataRepository.kt`
//! and `MetadataCache.kt`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use super::state::{ShowIdentity, ShowKey, TmdbRecord, identity, record};
use crate::data::{AliasCache, AliasLookup, MetadataResult};
use crate::domain::metadata_service::MetadataService;
use crate::domain::model::{
    AlternativeTitles, CanonicalMedia, CanonicalMovie, CanonicalSeason, CanonicalShow,
    EpisodeGroup, ExternalIds, MediaId, MediaSearchResult,
};
use crate::logging::Log;

/// What lookups answered, by key, for the run (Kotlin: `LookupCache`). A `None` answer is kept too; a failed lookup is
/// not, so the next caller tries again.
#[derive(Debug)]
pub struct LookupCache<K, V> {
    values: HashMap<K, V>,
}

impl<K, V> Default for LookupCache<K, V> {
    fn default() -> Self {
        LookupCache {
            values: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash, V: Clone> LookupCache<K, V> {
    /// The value kept for [key] (then [on_hit] is called), else [lookup]'s, kept when it succeeds.
    pub fn get_or_put<E>(
        &mut self,
        key: K,
        on_hit: impl FnOnce(),
        lookup: impl FnOnce() -> Result<V, E>,
    ) -> Result<V, E> {
        if let Some(value) = self.values.get(&key) {
            let value = value.clone();
            on_hit();
            return Ok(value);
        }
        let value = lookup()?;
        self.values.insert(key, value.clone());
        Ok(value)
    }

    fn get(&self, key: &K) -> Option<V> {
        self.values.get(key).cloned()
    }

    fn insert(&mut self, key: K, value: V) {
        self.values.insert(key, value);
    }

    fn put_if_absent(&mut self, key: K, value: V) {
        self.values.entry(key).or_insert(value);
    }
}

/// A search as it is cached: the exact query and year, so only the same search is answered from the cache.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SearchKey {
    title: String,
    year: Option<String>,
}

impl SearchKey {
    fn new(title: &str, year: Option<&str>) -> SearchKey {
        SearchKey {
            title: title.to_string(),
            year: year.map(str::to_string),
        }
    }
}

/// The ID a record is looked up by, as the record is cached: whether the path named it by title doesn't matter.
fn lookup_key(id: &MediaId) -> MediaId {
    MediaId {
        from_title: false,
        ..id.clone()
    }
}

/// An in-memory cache of what the providers answered during one run. Only [`MetadataRepository`] uses it.
#[derive(Debug, Default)]
struct MetadataCache {
    shows: HashMap<ShowKey, Vec<CanonicalShow>>,
    unmatched_shows: HashSet<ShowKey>,
    seasons: HashMap<(ShowIdentity, i32), CanonicalSeason>,
    episode_groups: HashMap<ShowIdentity, Vec<EpisodeGroup>>,
    external_ids: LookupCache<TmdbRecord, Option<ExternalIds>>,
    searches: LookupCache<SearchKey, Vec<MediaSearchResult>>,
    movie_searches: LookupCache<SearchKey, Vec<MediaSearchResult>>,
    aliases: LookupCache<TmdbRecord, AlternativeTitles>,
    movie_records: LookupCache<MediaId, Option<MediaSearchResult>>,
    show_records: LookupCache<MediaId, Option<MediaSearchResult>>,
}

/// The run's only way to the metadata providers: it asks [service](MetadataService) and keeps what the run reuses. A
/// failed lookup (timeout, HTTP or network error) is never kept, so the next file tries again; what the providers
/// answered is, including "no such season" (an empty season), "no IMDb ID", "no results" and "no such record".
pub struct MetadataRepository {
    service: MetadataService,
    cache: RefCell<MetadataCache>,
}

impl MetadataRepository {
    pub fn new(service: MetadataService) -> MetadataRepository {
        MetadataRepository {
            service,
            cache: RefCell::new(MetadataCache::default()),
        }
    }

    /// The results of a search for [title] and [year], searched once per run: only the exact same query and year are
    /// answered from the cache.
    pub fn search(
        &self,
        log: &Log,
        title: &str,
        year: Option<&str>,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        let key = SearchKey::new(title, year);
        if let Some(found) = self.cache.borrow().searches.get(&key) {
            search_hit(log, title, year);
            return Ok(found);
        }
        let found = self.service.search(log, title, year)?;
        self.cache.borrow_mut().searches.insert(key, found.clone());
        Ok(found)
    }

    /// The movies a search for [title] with a release in [year] found, searched once per run as
    /// [search](MetadataRepository::search) is.
    pub fn search_movies(
        &self,
        log: &Log,
        title: &str,
        year: &str,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        let key = SearchKey::new(title, Some(year));
        if let Some(found) = self.cache.borrow().movie_searches.get(&key) {
            search_hit(log, title, Some(year));
            return Ok(found);
        }
        let found = self.service.search_movies(log, title, year)?;
        self.cache
            .borrow_mut()
            .movie_searches
            .insert(key, found.clone());
        Ok(found)
    }

    /// [results] with their aliases, as the service looks them up. Each record's aliases are fetched once per run and
    /// kept as TMDB answered them (a 404 as none); which results get aliases is still decided per search. The
    /// external IDs a lookup brought with the aliases are kept for [with_imdb_id](MetadataRepository::movie_with_imdb_id).
    pub fn with_alternative_titles(
        &self,
        log: &Log,
        results: Vec<MediaSearchResult>,
        title: &str,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        let mut cache = RepositoryAliasCache {
            cache: &self.cache,
            log,
        };
        self.service
            .with_alternative_titles(results, title, &mut cache)
    }

    /// The movie [id] names, or `None` when no provider has it; looked up once per ID and run. The IMDb ID it comes
    /// with is kept.
    pub fn find_movie(&self, log: &Log, id: &MediaId) -> MetadataResult<Option<MediaSearchResult>> {
        let key = lookup_key(id);
        if let Some(found) = self.cache.borrow().movie_records.get(&key) {
            record_hit(log, id);
            return Ok(found);
        }
        let found = self.service.find_movie(log, id)?;
        self.keep_imdb_id(found.as_ref());
        self.cache
            .borrow_mut()
            .movie_records
            .insert(key, found.clone());
        Ok(found)
    }

    /// The show [id] names, or `None` when no provider has it; looked up once per ID and run, as a movie is.
    pub fn find_show(&self, log: &Log, id: &MediaId) -> MetadataResult<Option<MediaSearchResult>> {
        let key = lookup_key(id);
        if let Some(found) = self.cache.borrow().show_records.get(&key) {
            record_hit(log, id);
            return Ok(found);
        }
        let found = self.service.find_show(log, id)?;
        self.keep_imdb_id(found.as_ref());
        self.cache
            .borrow_mut()
            .show_records
            .insert(key, found.clone());
        Ok(found)
    }

    // Only an IMDb ID the record came with: a record without one may be an answer that left the external IDs out, so
    // "none" is left to the lookup with_imdb_id makes, as for a search result.
    fn keep_imdb_id(&self, found: Option<&MediaSearchResult>) {
        let Some(found) = found else { return };
        let (Some(record), Some(imdb_id)) = (record(found), &found.common().imdb_id) else {
            return;
        };
        self.cache.borrow_mut().external_ids.put_if_absent(
            record,
            Some(ExternalIds {
                imdb_id: Some(imdb_id.clone()),
            }),
        );
    }

    /// The shows a lookup for [key] matched, best first; empty when it matched none; `None` when [key] hasn't been
    /// looked up yet, or its lookup failed.
    pub fn cached_shows(&self, key: &ShowKey) -> Option<Vec<CanonicalShow>> {
        let cache = self.cache.borrow();
        cache
            .shows
            .get(key)
            .cloned()
            .or_else(|| cache.unmatched_shows.contains(key).then(Vec::new))
    }

    /// Keeps the shows a lookup for [key] matched, best first; the runner-ups back the episode lookup up.
    pub fn put_shows(&self, key: &ShowKey, shows: Vec<CanonicalShow>) {
        self.cache.borrow_mut().shows.insert(key.clone(), shows);
    }

    /// The lookup for [key] succeeded but matched no show, so later files of the show don't repeat it (and its
    /// output).
    pub fn mark_show_unmatched(&self, key: &ShowKey) {
        self.cache.borrow_mut().unmatched_shows.insert(key.clone());
    }

    /// The whole season (one API call), fetched once per show and season; empty when the providers report it as
    /// nonexistent. A failed fetch is not kept.
    pub fn season(
        &self,
        log: &Log,
        show: &CanonicalShow,
        season: i32,
    ) -> MetadataResult<CanonicalSeason> {
        let key = (identity(show), season);
        let cached = self.cache.borrow().seasons.get(&key).cloned();
        if let Some(cached) = cached {
            if !cached.episodes.is_empty() {
                log.debug(&format!(
                    "Cache HIT for S{season} ({} episodes loaded)",
                    cached.episodes.len()
                ));
            }
            return Ok(cached);
        }
        log.debug(&format!(
            "Cache MISS for season: S{season}. Fetching from providers..."
        ));
        let found = self.service.get_season(log, show, season)?;
        self.cache.borrow_mut().seasons.insert(key, found.clone());
        Ok(found)
    }

    /// True when the providers reported the season as nonexistent (a failed fetch is not kept).
    pub fn is_season_missing(&self, show: &CanonicalShow, season: i32) -> bool {
        self.cache
            .borrow()
            .seasons
            .get(&(identity(show), season))
            .is_some_and(|cached| cached.episodes.is_empty())
    }

    /// The show's episode groups, fetched once per show; empty when it has none. A failed lookup is not kept.
    pub fn episode_groups(
        &self,
        log: &Log,
        show: &CanonicalShow,
    ) -> MetadataResult<Vec<EpisodeGroup>> {
        let key = identity(show);
        if let Some(cached) = self.cache.borrow().episode_groups.get(&key) {
            return Ok(cached.clone());
        }
        let found = self.service.get_episode_groups(log, show)?;
        self.cache
            .borrow_mut()
            .episode_groups
            .insert(key, found.clone());
        Ok(found)
    }

    /// The movie with the IMDb ID that search results don't carry, looked up once per TMDB record and run (not at all
    /// when the template doesn't name it, or a request for the record brought it); "no IMDb ID" is kept too. A failed
    /// lookup fails the file, and is tried again for the next one.
    pub fn movie_with_imdb_id(
        &self,
        log: &Log,
        movie: CanonicalMovie,
    ) -> MetadataResult<CanonicalMovie> {
        let found = self.imdb_id(
            log,
            movie.imdb_id.as_deref(),
            movie.tmdb_id.as_deref(),
            false,
            || CanonicalMedia::Movie(movie.clone()),
        )?;
        Ok(match found {
            Some(imdb_id) => CanonicalMovie {
                imdb_id: Some(imdb_id),
                ..movie
            },
            None => movie,
        })
    }

    /// The show with its IMDb ID, looked up as a movie's is; a season of episodes costs one call.
    pub fn show_with_imdb_id(
        &self,
        log: &Log,
        show: CanonicalShow,
    ) -> MetadataResult<CanonicalShow> {
        let found = self.imdb_id(
            log,
            show.imdb_id.as_deref(),
            show.tmdb_id.as_deref(),
            true,
            || CanonicalMedia::TvShow(show.clone()),
        )?;
        Ok(match found {
            Some(imdb_id) => CanonicalShow {
                imdb_id: Some(imdb_id),
                ..show
            },
            None => show,
        })
    }

    /// The IMDb ID the media lacks, from the cache or the providers; `None` when it has one already, none is known, or
    /// the template doesn't name it.
    fn imdb_id(
        &self,
        log: &Log,
        imdb_id: Option<&str>,
        tmdb_id: Option<&str>,
        is_show: bool,
        media: impl FnOnce() -> CanonicalMedia,
    ) -> MetadataResult<Option<String>> {
        let Some(tmdb_id) = tmdb_id else {
            return Ok(None);
        };
        if imdb_id.is_some() || !self.service.needs_imdb_id() {
            return Ok(None);
        }
        let record = TmdbRecord {
            is_show,
            id: tmdb_id.to_string(),
        };
        let cached = self.cache.borrow().external_ids.get(&record);
        let ids = match cached {
            Some(ids) => ids,
            None => {
                let ids = self.service.get_external_ids(log, &media())?;
                self.cache
                    .borrow_mut()
                    .external_ids
                    .insert(record, ids.clone());
                ids
            }
        };
        Ok(ids.and_then(|ids| ids.imdb_id))
    }
}

fn search_hit(log: &Log, title: &str, year: Option<&str>) {
    let year = year.map_or(String::new(), |year| format!(" ({year})"));
    log.indent()
        .debug(&format!("Cache HIT for search: '{title}'{year}"));
}

fn record_hit(log: &Log, id: &MediaId) {
    log.indent().debug(&format!("Cache HIT for {id}"));
}

/// The provider's alias lookups through the run's cache: each record's aliases as its lookup answered them, with the
/// external IDs the same request brought.
struct RepositoryAliasCache<'a> {
    cache: &'a RefCell<MetadataCache>,
    log: &'a Log,
}

impl AliasCache for RepositoryAliasCache<'_> {
    fn get_or_fetch(
        &mut self,
        result: &MediaSearchResult,
        fetch: &mut dyn FnMut() -> MetadataResult<AliasLookup>,
    ) -> MetadataResult<AlternativeTitles> {
        let Some(record) = record(result) else {
            return fetch().map(|found| found.aliases);
        };
        if let Some(aliases) = self.cache.borrow().aliases.get(&record) {
            self.log.indent().debug(&format!(
                "Cache HIT for alternative titles of '{}'",
                result.common().title
            ));
            return Ok(aliases);
        }
        let found = fetch()?;
        let mut cache = self.cache.borrow_mut();
        if let Some(ids) = found.external_ids {
            cache.external_ids.put_if_absent(record.clone(), Some(ids));
        }
        cache.aliases.insert(record, found.aliases.clone());
        Ok(found.aliases)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{ErrorKind, MetadataError};

    fn ids(imdb_id: &str) -> Option<ExternalIds> {
        Some(ExternalIds {
            imdb_id: Some(imdb_id.to_string()),
        })
    }

    #[test]
    fn cache_looks_up_each_key_once_including_misses() {
        let mut cache: LookupCache<&str, Option<ExternalIds>> = LookupCache::default();
        let mut lookups = 0;
        for _ in 0..3 {
            let found = cache.get_or_put::<MetadataError>(
                "breaking bad",
                || {},
                || {
                    lookups += 1;
                    Ok(ids("tt0903747"))
                },
            );
            assert_eq!(found, Ok(ids("tt0903747")));
        }
        for _ in 0..3 {
            let found = cache.get_or_put::<MetadataError>(
                "matrix",
                || {},
                || {
                    lookups += 1;
                    Ok(None)
                },
            );
            assert_eq!(found, Ok(None));
        }
        assert_eq!(lookups, 2);
    }

    #[test]
    fn cache_looks_a_failed_lookup_up_again() {
        let mut cache: LookupCache<&str, Option<ExternalIds>> = LookupCache::default();
        let mut lookups = 0;
        for _ in 0..2 {
            let found = cache.get_or_put(
                "breaking bad",
                || {},
                || {
                    lookups += 1;
                    Err(MetadataError::new(ErrorKind::IllegalState, "HTTP 503"))
                },
            );
            assert_eq!(found.unwrap_err().kind(), ErrorKind::IllegalState);
        }
        let found = cache.get_or_put::<MetadataError>(
            "breaking bad",
            || {},
            || {
                lookups += 1;
                Ok(ids("tt0903747"))
            },
        );
        assert_eq!(found, Ok(ids("tt0903747")));
        let found = cache.get_or_put::<MetadataError>(
            "breaking bad",
            || {},
            || {
                lookups += 1;
                Ok(None)
            },
        );
        assert_eq!(found, Ok(ids("tt0903747")));
        assert_eq!(lookups, 3);
    }
}
