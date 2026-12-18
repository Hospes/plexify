//! Asks the metadata providers a naming template needs (Kotlin: `MetadataService`): TMDB first, others only when the
//! template uses an ID they supply.

use crate::data::{AliasCache, ErrorKind, MetadataError, MetadataProvider, MetadataResult};
use crate::domain::model::{
    CanonicalMedia, CanonicalSeason, CanonicalShow, EpisodeGroup, ExternalIds, MediaId,
    MediaSearchResult,
};
use crate::domain::naming::strategy::NamingStrategy;
use crate::kotlin::text;
use crate::logging::Log;

/// The template placeholder (lowercased, as `required_metadata_fields` reports it) for the IMDb ID.
const IMDB_ID: &str = "imdbid";

pub struct MetadataService {
    providers: Vec<Box<dyn MetadataProvider>>,
    naming_strategy: NamingStrategy,
}

impl MetadataService {
    pub fn new(
        providers: Vec<Box<dyn MetadataProvider>>,
        naming_strategy: NamingStrategy,
    ) -> MetadataService {
        MetadataService {
            providers,
            naming_strategy,
        }
    }

    /// True when the naming template names the IMDb ID, so a match needs it ([get_external_ids]).
    pub fn needs_imdb_id(&self) -> bool {
        self.naming_strategy.needs_imdb_id()
    }

    /// Results from every active provider. Fails with a provider's error (timeout, HTTP error, network error) when
    /// nothing came back and a provider failed: no results then says nothing about the title, and the caller reports
    /// it. Errors from a provider are only logged when another one returned results.
    pub fn search(
        &self,
        log: &Log,
        title: &str,
        year: Option<&str>,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        self.search_all(log, |provider| provider.search(title, year))
    }

    /// Movies with a release in [year], from every active provider; fails as [search](MetadataService::search) does.
    pub fn search_movies(
        &self,
        log: &Log,
        title: &str,
        year: &str,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        self.search_all(log, |provider| provider.search_movies(title, year))
    }

    /// [results] of a search for [title], each provider's with the aliases it looks up for them, through [cache].
    /// When the template names the IMDb ID, a lookup brings the record's external IDs too where the same request
    /// can, for [cache] to keep. Fails when a provider's lookups failed: its missing alias may be the match.
    pub fn with_alternative_titles(
        &self,
        results: Vec<MediaSearchResult>,
        title: &str,
        cache: &mut dyn AliasCache,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        // A result names its provider as the provider styles itself ("TMDb" for "tmdb"), so a provider whose results
        // name it otherwise than its id, case aside, gets no lookups. A search lists each provider's results
        // together, so grouping keeps their order.
        let providers = self.resolve_active_providers();
        let mut groups: Vec<(String, Vec<MediaSearchResult>)> = Vec::new();
        for result in results {
            let provider = text::lowercase(&result.common().provider);
            match groups.iter_mut().find(|(id, _)| *id == provider) {
                Some((_, found)) => found.push(result),
                None => groups.push((provider, vec![result])),
            }
        }
        let mut with_aliases = Vec::new();
        for (provider_id, found) in groups {
            // `associateBy` keeps the last provider of an id.
            let provider = providers
                .iter()
                .rev()
                .find(|provider| text::lowercase(provider.id()) == provider_id);
            match provider {
                Some(provider) => with_aliases.extend(provider.with_alternative_titles(
                    found,
                    title,
                    cache,
                    self.needs_imdb_id(),
                )?),
                None => with_aliases.extend(found),
            }
        }
        Ok(with_aliases)
    }

    fn search_all(
        &self,
        log: &Log,
        query: impl Fn(&dyn MetadataProvider) -> MetadataResult<Vec<MediaSearchResult>>,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        let log = log.indent();
        let active = self.resolve_active_providers();
        if active.is_empty() {
            log.log("No active metadata providers available.");
            return Ok(Vec::new());
        }
        let outcomes: Vec<(
            &dyn MetadataProvider,
            MetadataResult<Vec<MediaSearchResult>>,
        )> = active
            .into_iter()
            .map(|provider| (provider, query(provider)))
            .collect();
        let results: Vec<MediaSearchResult> = outcomes
            .iter()
            .flat_map(|(_, outcome)| outcome.iter().flatten().cloned())
            .collect();
        if results.is_empty()
            && let Some(failure) = outcomes
                .iter()
                .find_map(|(_, outcome)| outcome.as_ref().err())
        {
            return Err(failure.clone());
        }
        for (provider, outcome) in &outcomes {
            match outcome {
                Ok(found) => log.debug(&format!(
                    "Found {} results from {}",
                    found.len(),
                    provider.id()
                )),
                Err(error) => log.log(&format!("Error({}): {}", provider.id(), error.message())),
            }
        }
        Ok(results)
    }

    /// The movie [id] names, from the first provider that has it; `None` when none has. Fails as
    /// [get_season](MetadataService::get_season) does.
    pub fn find_movie(&self, log: &Log, id: &MediaId) -> MetadataResult<Option<MediaSearchResult>> {
        self.find_by_id(log, |provider| provider.movie(id))
    }

    /// The show [id] names, as [find_movie](MetadataService::find_movie) does a movie.
    pub fn find_show(&self, log: &Log, id: &MediaId) -> MetadataResult<Option<MediaSearchResult>> {
        self.find_by_id(log, |provider| provider.show(id))
    }

    fn find_by_id(
        &self,
        log: &Log,
        lookup: impl Fn(&dyn MetadataProvider) -> MetadataResult<MediaSearchResult>,
    ) -> MetadataResult<Option<MediaSearchResult>> {
        let log = log.indent();
        let mut failure: Option<MetadataError> = None;
        for provider in self.resolve_active_providers() {
            match lookup(provider) {
                Ok(found) => return Ok(Some(found)),
                // The caller reports a failed lookup with the file it fails, and a missing record as a miss.
                Err(error) => {
                    log.debug(&format!("{}: {}", provider.id(), error.message()));
                    if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::Unsupported) {
                        failure.get_or_insert(error);
                    }
                }
            }
        }
        failure.map_or(Ok(None), Err)
    }

    /// The season from the first provider that has it. A season the providers report as nonexistent (HTTP 404) comes
    /// back empty. Fails when it could not be fetched (timeout, rate limit, network error), which says nothing about
    /// whether the show has that season; the caller reports the error.
    pub fn get_season(
        &self,
        log: &Log,
        show: &CanonicalShow,
        season: i32,
    ) -> MetadataResult<CanonicalSeason> {
        let log = log.indent();
        let mut not_found = false;
        let mut failure: Option<MetadataError> = None;
        for provider in self.resolve_active_providers() {
            match provider.season(show, season) {
                Ok(found) => {
                    log.debug(&format!("Season {season} fetched from {}", provider.id()));
                    return Ok(found);
                }
                // A missing season is routine (split-cour anime): the episode-group fallback or the per-file outcome
                // line reports it, as the caller does a failed fetch.
                Err(error) => {
                    log.debug(&format!("{}: {}", provider.id(), error.message()));
                    match error.kind() {
                        ErrorKind::NotFound => not_found = true,
                        ErrorKind::Unsupported => {}
                        _ => {
                            failure.get_or_insert(error);
                        }
                    }
                }
            }
        }
        if let Some(failure) = failure {
            return Err(failure);
        }
        if not_found {
            Ok(CanonicalSeason {
                show: show.clone(),
                season_number: season,
                episodes: Vec::new(),
            })
        } else {
            Err(MetadataError::new(
                ErrorKind::IllegalState,
                "No metadata provider can fetch seasons.",
            ))
        }
    }

    /// Alternative orderings of the show's episodes, from the first provider that has any; empty when none has.
    /// Fails as [get_season](MetadataService::get_season) does when a lookup failed and no provider had any.
    pub fn get_episode_groups(
        &self,
        log: &Log,
        show: &CanonicalShow,
    ) -> MetadataResult<Vec<EpisodeGroup>> {
        let log = log.indent();
        let mut failure: Option<MetadataError> = None;
        for provider in self.resolve_active_providers() {
            match provider.episode_groups(show) {
                Ok(groups) => {
                    if !groups.is_empty() {
                        log.debug(&format!(
                            "{} episode group(s) fetched from {}",
                            groups.len(),
                            provider.id()
                        ));
                        return Ok(groups);
                    }
                }
                // The caller reports a failed lookup with the file it fails.
                Err(error) => {
                    log.debug(&format!("{}: {}", provider.id(), error.message()));
                    if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::Unsupported) {
                        failure.get_or_insert(error);
                    }
                }
            }
        }
        failure.map_or(Ok(Vec::new()), Err)
    }

    /// IMDb ID of a matched movie or show, from the first provider that supplies one; `None` when none has one
    /// (HTTP 404, or a record without it). `None` without a lookup when the naming template doesn't use it
    /// (Jellyfin's doesn't). Fails as [get_season](MetadataService::get_season) does when a lookup failed and no
    /// provider had the ID: the template names the folder by it, so leaving it out would file the title apart from
    /// the next run's files.
    pub fn get_external_ids(
        &self,
        log: &Log,
        media: &CanonicalMedia,
    ) -> MetadataResult<Option<ExternalIds>> {
        if !self.needs_imdb_id() {
            return Ok(None);
        }
        let log = log.indent();
        let mut failure: Option<MetadataError> = None;
        let providers = self.resolve_active_providers();
        for provider in providers
            .into_iter()
            .filter(|provider| provider.supported_ids().contains(&IMDB_ID))
        {
            match provider.external_ids(media) {
                Ok(ids) => {
                    if let Some(imdb_id) = &ids.imdb_id {
                        log.debug(&format!(
                            "External IDs fetched from {}: imdb={imdb_id}",
                            provider.id()
                        ));
                        return Ok(Some(ids));
                    }
                    log.debug(&format!("{}: no IMDb ID", provider.id()));
                }
                // The caller reports a failed lookup with the file it fails.
                Err(error) => {
                    log.debug(&format!("{}: {}", provider.id(), error.message()));
                    if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::Unsupported) {
                        failure.get_or_insert(error);
                    }
                }
            }
        }
        failure.map_or(Ok(None), Err)
    }

    /// TMDB, or the first provider without it, plus every other provider that supplies an ID the template uses.
    fn resolve_active_providers(&self) -> Vec<&dyn MetadataProvider> {
        let required = self.naming_strategy.required_metadata_fields();
        let Some(primary) = self
            .providers
            .iter()
            .position(|provider| provider.id() == "tmdb")
            .or((!self.providers.is_empty()).then_some(0))
        else {
            return Vec::new();
        };
        let mut selected = vec![primary];
        for (index, provider) in self.providers.iter().enumerate() {
            if !selected.contains(&index)
                && provider
                    .supported_ids()
                    .iter()
                    .any(|id| required.iter().any(|field| field == id))
            {
                selected.push(index);
            }
        }
        selected
            .into_iter()
            .map(|index| self.providers[index].as_ref())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::domain::model::SearchResult;

    /// A provider that answers every search the same way.
    struct Fixed {
        id: &'static str,
        supported: Vec<&'static str>,
        answer: MetadataResult<Vec<MediaSearchResult>>,
    }

    impl MetadataProvider for Fixed {
        fn id(&self) -> &str {
            self.id
        }
        fn supported_ids(&self) -> &[&str] {
            &self.supported
        }
        fn search(
            &self,
            _title: &str,
            _year: Option<&str>,
        ) -> MetadataResult<Vec<MediaSearchResult>> {
            self.answer.clone()
        }
    }

    fn movie(title: &str, provider: &str) -> MediaSearchResult {
        MediaSearchResult::Movie(SearchResult {
            title: title.to_string(),
            provider: provider.to_string(),
            ..SearchResult::default()
        })
    }

    fn captured(verbose: bool) -> (Log, Rc<RefCell<Vec<String>>>) {
        let lines = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&lines);
        (
            Log::new(verbose, move |line| {
                sink.borrow_mut().push(line.to_string())
            }),
            lines,
        )
    }

    fn service(strategy: NamingStrategy) -> MetadataService {
        let failed = MetadataError::new(ErrorKind::Timeout, "TMDB request timed out");
        MetadataService::new(
            vec![
                Box::new(Fixed {
                    id: "imdb",
                    supported: vec!["imdbid"],
                    answer: Err(failed),
                }),
                Box::new(Fixed {
                    id: "tmdb",
                    supported: vec!["tmdbid"],
                    answer: Ok(vec![movie("Dune", "TMDb")]),
                }),
            ],
            strategy,
        )
    }

    #[test]
    fn a_failed_provider_is_logged_when_another_one_found_results() {
        let (log, lines) = captured(false);
        let found = service(NamingStrategy::Plex).search(&log, "Dune", None);
        assert_eq!(found, Ok(vec![movie("Dune", "TMDb")]));
        assert_eq!(
            *lines.borrow(),
            ["  -> Error(imdb): TMDB request timed out"]
        );

        let (log, lines) = captured(true);
        service(NamingStrategy::Plex)
            .search(&log, "Dune", None)
            .unwrap();
        assert_eq!(
            *lines.borrow(),
            [
                "  -> Found 1 results from tmdb",
                "  -> Error(imdb): TMDB request timed out"
            ]
        );
    }

    #[test]
    fn tmdb_comes_first_and_others_only_when_the_template_uses_their_ids() {
        let (log, lines) = captured(true);
        service(NamingStrategy::Jellyfin)
            .search(&log, "Dune", None)
            .unwrap();
        assert_eq!(*lines.borrow(), ["  -> Found 1 results from tmdb"]);
    }
}
