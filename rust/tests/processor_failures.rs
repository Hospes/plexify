//! How the processor counts files whose lookups or sources fail (Kotlin's `core` tests `SearchFailureTest`,
//! `SeasonFailureTest`, `EpisodeGroupFailureTest`, `ExternalIdsFailureTest`, `AliasLookupFailureTest`, `TmdbOutageTest`,
//! `LookupCancellationTest`, `SourceFailureTest`, `DanglingSourceTest`, `RelativePathTest` and the Linux
//! `UnsupportedSourceTest`), scenario for scenario.

mod files;
mod processor;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use plexify::core::processor::{Overrides, Stats, relative_to};
use plexify::data::tmdb::{
    HttpRequest, HttpResponse, Source, TmdbCredentials, TmdbHttp, TmdbProvider, TmdbTimeouts,
    Transport, TransportError,
};
use plexify::data::{ErrorKind, MetadataError, MetadataProvider, MetadataResult};
use plexify::domain::model::{
    CanonicalEpisode, CanonicalShow, EpisodeGroup, EpisodeGroupPart, EpisodeGroupType,
    MediaSearchResult,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::files::organizer::{LibraryMedia, OperationMode};
use processor::{
    FakeTmdb, Options, ProcessorRun, RecordingOrganizer, SharedTmdb, captured, illegal_state,
    movie_result, processor, run_processor, show_result, temporary_root,
};

/// Kotlin's `processSource`: processes these source paths as given, with a fresh processor and a provider that finds
/// nothing.
fn process_source(sources: &[PathBuf], is_test_mode: bool) -> Stats {
    let mut processor = processor(
        Box::new(SharedTmdb(Rc::new(FakeTmdb::new(Vec::new())))),
        NamingStrategy::Jellyfin,
        Box::new(RecordingOrganizer::new()),
        Overrides::default(),
    );
    let (log, _) = captured(false);
    let library = std::env::temp_dir().join("plexify-library");
    for source in sources {
        processor.process(
            &log,
            source,
            &library,
            OperationMode::Hardlink,
            is_test_mode,
        );
    }
    processor.stats()
}

/// A run with the Plex template.
fn plex() -> Options {
    Options {
        naming_strategy: NamingStrategy::Plex,
        ..Options::default()
    }
}

/// The lines of the files that failed, trimmed.
fn failure_lines(run: &ProcessorRun) -> Vec<String> {
    run.output
        .iter()
        .filter(|line| line.trim_start().starts_with('✗'))
        .map(|line| line.trim().to_string())
        .collect()
}

// --- The real TMDB provider over a fake transport (Kotlin: `mockProvider`) ---

/// Answers each request with [handler].
struct FnTransport<F>(F);

impl<F: Fn(&HttpRequest) -> Result<HttpResponse, TransportError>> Transport for FnTransport<F> {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        (self.0)(request)
    }
}

/// The real provider, with a user's API key, and [handler] answering its requests in place of TMDB. A request that
/// Kotlin's handler leaves waiting (`awaitCancellation()`) times out at once here.
fn mock_provider(
    timeouts: TmdbTimeouts,
    handler: impl Fn(&HttpRequest) -> Result<HttpResponse, TransportError> + 'static,
) -> Box<dyn MetadataProvider> {
    let credentials = TmdbCredentials {
        api_key: Some("secret-key".to_string()),
        access_token: None,
        source: Source::User,
    };
    let http = TmdbHttp::new(credentials, timeouts, Box::new(FnTransport(handler)));
    Box::new(TmdbProvider::new(http))
}

fn respond_json(body: &str, status: u16) -> Result<HttpResponse, TransportError> {
    Ok(HttpResponse {
        status,
        headers: vec![("Content-Type".to_string(), "application/json".to_string())],
        body: body.as_bytes().to_vec(),
    })
}

/// The path as Kotlin's `encodedPath` gives it: "/3/search/multi".
fn encoded_path(request: &HttpRequest) -> String {
    format!("/3/{}", request.encoded_path())
}

fn query(request: &HttpRequest) -> Option<&str> {
    request
        .query
        .iter()
        .find(|(name, _)| name == "query")
        .map(|(_, value)| value.as_str())
}

// --- SearchFailureTest ---

/// A provider that only searches, answering every search with [search].
struct SearchingTmdb {
    search: fn() -> MetadataResult<Vec<MediaSearchResult>>,
    searches: Rc<Cell<usize>>,
}

impl SearchingTmdb {
    fn new(search: fn() -> MetadataResult<Vec<MediaSearchResult>>) -> SearchingTmdb {
        SearchingTmdb {
            search,
            searches: Rc::default(),
        }
    }
}

impl MetadataProvider for SearchingTmdb {
    fn id(&self) -> &str {
        "tmdb"
    }

    fn supported_ids(&self) -> &[&str] {
        &["tmdbid"]
    }

    fn search(&self, _title: &str, _year: Option<&str>) -> MetadataResult<Vec<MediaSearchResult>> {
        self.searches.set(self.searches.get() + 1);
        (self.search)()
    }
}

fn timed_out() -> MetadataResult<Vec<MediaSearchResult>> {
    Err(MetadataError::new(
        ErrorKind::Timeout,
        "TMDB request timed out searching",
    ))
}

fn server_error() -> MetadataResult<Vec<MediaSearchResult>> {
    Err(illegal_state("HTTP 503 searching for 'Ghosts'"))
}

/// Processes empty files with these names, from a fresh temporary directory, with a fresh processor whose organizer
/// files nothing (Kotlin's `NoOpOrganizer` is the recording organizer without a delegate).
fn run(provider: SearchingTmdb, file_names: &[&str]) -> Stats {
    run_processor(Box::new(provider), file_names, Options::default()).stats
}

#[test]
fn a_movie_whose_search_times_out_counts_as_failed() {
    let stats = run(
        SearchingTmdb::new(timed_out),
        &["Dune.Part.Two.2024.1080p.WEB-DL.mkv"],
    );

    assert_eq!(1, stats.failed());
    assert_eq!(0, stats.skipped());
}

#[test]
fn episodes_whose_show_search_times_out_count_as_failed_and_search_again() {
    let provider = SearchingTmdb::new(timed_out);
    let searches = Rc::clone(&provider.searches);

    let stats = run(
        provider,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
    );

    assert_eq!(2, stats.failed());
    assert_eq!(0, stats.skipped());
    // A timeout says nothing about the show, so it is not cached as a miss.
    assert_eq!(2, searches.get());
}

#[test]
fn a_movie_whose_search_fails_with_an_http_error_counts_as_failed() {
    let stats = run(
        SearchingTmdb::new(server_error),
        &["Dune.Part.Two.2024.1080p.WEB-DL.mkv"],
    );

    assert_eq!(1, stats.failed());
    assert_eq!(0, stats.skipped());
}

#[test]
fn episodes_whose_show_search_fails_with_an_http_error_count_as_failed_and_search_again() {
    let provider = SearchingTmdb::new(server_error);
    let searches = Rc::clone(&provider.searches);

    let stats = run(
        provider,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
    );

    assert_eq!(2, stats.failed());
    assert_eq!(0, stats.skipped());
    // A failed search says nothing about the show, so it is not cached as a miss.
    assert_eq!(2, searches.get());
}

#[test]
fn a_search_with_no_results_is_still_skipped() {
    let stats = run(
        SearchingTmdb::new(|| Ok(Vec::new())),
        &["Dune.Part.Two.2024.1080p.WEB-DL.mkv"],
    );

    assert_eq!(0, stats.failed());
    assert_eq!(1, stats.skipped());
}

// --- SeasonFailureTest ---

fn ghosts() -> Vec<MediaSearchResult> {
    vec![show_result("Ghosts", Some("2021"), "1")]
}

/// Runs [fake] over these files; the fake stays readable afterwards.
fn run_shared(
    fake: FakeTmdb,
    file_names: &[&str],
    options: Options,
) -> (ProcessorRun, Rc<FakeTmdb>) {
    let fake = Rc::new(fake);
    let run = run_processor(Box::new(SharedTmdb(Rc::clone(&fake))), file_names, options);
    (run, fake)
}

#[test]
fn episodes_of_a_season_that_fails_to_load_count_as_failed_and_fetch_it_again() {
    let provider = FakeTmdb {
        failing_seasons: vec!["1:4".to_string()],
        ..FakeTmdb::new(ghosts())
    }
    .with_seasons("1", vec![(4, 1..=8)]);

    let (run, provider) = run_shared(
        provider,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
        Options::default(),
    );

    assert_eq!(2, run.stats.failed());
    assert_eq!(0, run.stats.skipped());
    // A failed fetch says nothing about the season, so it is not cached as empty.
    assert_eq!(vec!["1:4", "1:4"], provider.calls().season_fetches);
}

#[test]
fn a_season_that_loads_on_a_later_file_is_used_for_it() {
    let provider = FakeTmdb {
        failing_seasons: vec!["1:4".to_string()],
        season_failures: 1,
        ..FakeTmdb::new(ghosts())
    }
    .with_seasons("1", vec![(4, 1..=8)]);

    let (run, provider) = run_shared(
        provider,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
        Options::default(),
    );

    // Files are processed in name order: E01 gets the failed fetch, E02 the one that loads.
    assert_eq!(1, run.stats.failed());
    assert_eq!(1, run.stats.organized());
    assert!(run.episode_of("Ghosts.S04E01.1080p.WEB.mkv").is_none());
    assert!(run.episode_of("Ghosts.S04E02.1080p.WEB.mkv").is_some());
    assert_eq!(vec!["1:4", "1:4"], provider.calls().season_fetches);
}

#[test]
fn a_missing_season_is_still_skipped() {
    let provider = FakeTmdb::new(ghosts()).with_seasons("1", vec![(1, 1..=8)]);

    let (run, _) = run_shared(
        provider,
        &["Ghosts.S04E01.1080p.WEB.mkv"],
        Options::default(),
    );

    assert_eq!(0, run.stats.failed());
    assert_eq!(1, run.stats.skipped());
}

// --- EpisodeGroupFailureTest ---

// TMDB keeps both cours in one 24-episode season; the release numbers the second cour as season 2.
const GATE_FILES: [&str; 2] = ["Gate.S02E01.1080p.WEB.mkv", "Gate.S02E02.1080p.WEB.mkv"];

fn gate() -> FakeTmdb {
    FakeTmdb::new(vec![show_result("Gate", Some("2015"), "1")]).with_seasons("1", vec![(1, 1..=24)])
}

fn cours(show: &CanonicalShow) -> Vec<EpisodeGroup> {
    let episodes: Vec<CanonicalEpisode> = (1..=24)
        .map(|episode| CanonicalEpisode {
            show: show.clone(),
            season: 1,
            episode,
            title: format!("Episode {episode}"),
            last_episode: None,
        })
        .collect();
    vec![EpisodeGroup {
        name: "TV Cours".to_string(),
        kind: EpisodeGroupType::Production,
        parts: vec![
            EpisodeGroupPart {
                name: "Cour 1".to_string(),
                order: 1,
                episodes: episodes[..12].to_vec(),
            },
            EpisodeGroupPart {
                name: "Cour 2".to_string(),
                order: 2,
                episodes: episodes[12..].to_vec(),
            },
        ],
    }]
}

#[test]
fn episodes_whose_episode_groups_fail_to_load_count_as_failed_and_fetch_them_again() {
    let provider = FakeTmdb {
        episode_groups_of: Box::new(cours),
        episode_group_failures: usize::MAX,
        ..gate()
    };

    let (run, provider) = run_shared(provider, &GATE_FILES, Options::default());

    assert_eq!(2, run.stats.failed());
    assert_eq!(0, run.stats.skipped());
    // A failed lookup says nothing about the show's groups, so it is not cached as "no groups".
    assert_eq!(vec!["1", "1"], provider.calls().episode_group_fetches);
}

#[test]
fn episode_groups_that_load_on_a_later_file_are_used_for_it() {
    let provider = FakeTmdb {
        episode_groups_of: Box::new(cours),
        episode_group_failures: 1,
        ..gate()
    };

    let (run, _) = run_shared(provider, &GATE_FILES, Options::default());

    // Kotlin: files come in directory order, which only Windows keeps alphabetical, so either one may be first.
    assert_eq!(1, run.stats.failed());
    assert_eq!(1, run.stats.organized());
    let recorded = run.recorded.borrow();
    let organized: Vec<&LibraryMedia> = recorded.organized.values().collect();
    assert_eq!(1, organized.len());
    let LibraryMedia::Episode(episode) = organized[0] else {
        panic!("not an episode: {:?}", organized[0]);
    };
    assert_eq!(1, episode.season);
}

#[test]
fn a_show_without_episode_groups_is_looked_up_once_and_its_episodes_skipped() {
    let (run, provider) = run_shared(gate(), &GATE_FILES, Options::default());

    assert_eq!(0, run.stats.failed());
    assert_eq!(2, run.stats.skipped());
    assert_eq!(vec!["1"], provider.calls().episode_group_fetches);
}

// --- ExternalIdsFailureTest ---
// The Plex template tags a folder with the IMDb ID, so a file whose IMDb lookup failed can't be named: filed without
// the tag, it would start a second folder for the title next to the tagged one a later run files into.

const EPISODE_1: &str = "Ghosts.S04E01.1080p.WEB.mkv";
const EPISODE_2: &str = "Ghosts.S04E02.1080p.WEB.mkv";

fn ghosts_with_seasons(fake: FakeTmdb) -> FakeTmdb {
    fake.with_seasons("1", vec![(4, 1..=8)])
}

fn with_imdb_id(mut result: MediaSearchResult, imdb_id: &str) -> MediaSearchResult {
    match &mut result {
        MediaSearchResult::Movie(common) | MediaSearchResult::TvShow(common, _) => {
            common.imdb_id = Some(imdb_id.to_string());
        }
    }
    result
}

fn show_imdb_id(run: &ProcessorRun, file_name: &str) -> Option<String> {
    run.episode_of(file_name)
        .and_then(|episode| episode.show.imdb_id)
}

#[test]
fn episodes_whose_show_imdb_lookup_fails_count_as_failed_and_look_it_up_again() {
    let provider = ghosts_with_seasons(FakeTmdb {
        failing_external_ids: vec!["1".to_string()],
        ..FakeTmdb::new(ghosts())
    });

    let (run, provider) = run_shared(provider, &[EPISODE_1, EPISODE_2], plex());

    assert_eq!(2, run.stats.failed());
    assert_eq!(0, run.stats.organized());
    // A failed lookup says nothing about the show's IMDb ID, so it is not cached as missing.
    assert_eq!(vec!["1", "1"], provider.calls().external_id_lookups);
}

#[test]
fn an_imdb_id_that_loads_on_a_later_file_is_used_for_it() {
    let provider = ghosts_with_seasons(FakeTmdb {
        failing_external_ids: vec!["1".to_string()],
        external_id_failures: 1,
        ..FakeTmdb::new(ghosts())
    });

    let (run, _) = run_shared(provider, &[EPISODE_1, EPISODE_2], plex());

    assert_eq!(1, run.stats.failed());
    assert_eq!(1, run.stats.organized());
    assert!(run.episode_of(EPISODE_1).is_none());
    assert_eq!(Some("tt1".to_string()), show_imdb_id(&run, EPISODE_2));
}

#[test]
fn a_show_tmdb_has_no_imdb_id_for_is_filed_without_one_and_looked_up_once() {
    let provider = ghosts_with_seasons(FakeTmdb {
        without_imdb_id: vec!["1".to_string()],
        ..FakeTmdb::new(ghosts())
    });

    let (run, provider) = run_shared(provider, &[EPISODE_1, EPISODE_2], plex());

    assert_eq!(2, run.stats.organized());
    assert_eq!(None, show_imdb_id(&run, EPISODE_1));
    assert_eq!(vec!["1"], provider.calls().external_id_lookups);
}

#[test]
fn versions_of_a_movie_whose_imdb_lookup_fails_count_as_failed() {
    let matrix = movie_result("The Matrix", Some("1999"), "603");
    let provider = FakeTmdb {
        failing_external_ids: vec!["603".to_string()],
        ..FakeTmdb::new(vec![matrix])
    };

    let (run, provider) = run_shared(
        provider,
        &[
            "The.Matrix.1999.1080p.BluRay.mkv",
            "The.Matrix.1999.2160p.BluRay.mkv",
        ],
        plex(),
    );

    assert_eq!(2, run.stats.failed());
    assert!(run.recorded.borrow().organized.is_empty());
    assert_eq!(vec!["603", "603"], provider.calls().external_id_lookups);
}

#[test]
fn a_show_found_by_the_tmdb_id_in_its_path_with_its_imdb_id_needs_no_lookup_that_could_fail() {
    let folder = "Ghosts (2021) [tmdbid-1]/Season 04";
    let shows = ghosts()
        .into_iter()
        .map(|show| with_imdb_id(show, "tt1"))
        .collect();
    let provider = ghosts_with_seasons(FakeTmdb {
        failing_external_ids: vec!["1".to_string()],
        ..FakeTmdb::new(shows)
    });

    let (run, provider) = run_shared(
        provider,
        &[
            &format!("{folder}/{EPISODE_1}"),
            &format!("{folder}/{EPISODE_2}"),
        ],
        plex(),
    );

    assert_eq!(2, run.stats.organized());
    assert_eq!(Some("tt1".to_string()), show_imdb_id(&run, EPISODE_2));
    let calls = provider.calls();
    assert_eq!(vec!["tmdb-1"], calls.id_lookups);
    assert!(calls.external_id_lookups.is_empty());
    assert!(calls.searched_titles.is_empty());
}

#[test]
fn a_show_found_by_the_tmdb_id_in_its_path_without_an_imdb_id_fails_the_same_way() {
    let folder = "Ghosts (2021) [tmdbid-1]/Season 04";
    let provider = ghosts_with_seasons(FakeTmdb {
        failing_external_ids: vec!["1".to_string()],
        ..FakeTmdb::new(ghosts())
    });

    let (run, provider) = run_shared(
        provider,
        &[
            &format!("{folder}/{EPISODE_1}"),
            &format!("{folder}/{EPISODE_2}"),
        ],
        plex(),
    );

    assert_eq!(2, run.stats.failed());
    // The record answered, so the next file takes it from the cache. It came without an IMDb ID, which says nothing
    // about whether the show has one, so the ID is looked up; that lookup failed, wasn't cached, and is made again.
    let calls = provider.calls();
    assert_eq!(vec!["tmdb-1"], calls.id_lookups);
    assert_eq!(vec!["1", "1"], calls.external_id_lookups);
    assert!(calls.searched_titles.is_empty());
}

#[test]
fn a_runner_up_show_whose_imdb_lookup_fails_fails_the_file() {
    // The best match lacks the season, which the runner-up has.
    let shows = vec![
        show_result("Ghosts", Some("2019"), "1"),
        processor::show_result_with(
            "Ghosts",
            Some("2021"),
            "2",
            processor::ShowExtras {
                match_confidence: 90.0,
                ..processor::ShowExtras::default()
            },
        ),
    ];
    let provider = FakeTmdb {
        failing_external_ids: vec!["2".to_string()],
        ..FakeTmdb::new(shows)
    }
    .with_seasons("1", vec![(1, 1..=6)])
    .with_seasons("2", vec![(4, 1..=8)]);

    let (run, _) = run_shared(provider, &[EPISODE_1], plex());

    assert_eq!(1, run.stats.failed());
    assert!(run.recorded.borrow().organized.is_empty());
}

// --- AliasLookupFailureTest ---
// A search whose deciding alias lookup fails with an HTTP error, through the real provider (issue #136): the file
// fails, as for any failed search, instead of being skipped as "no match" with its show cached as a miss.

#[test]
fn episodes_whose_show_search_fails_on_an_alias_lookup_count_as_failed_and_look_it_up_again() {
    let searches = Rc::new(RefCell::new(Vec::<String>::new()));
    let alias_lookups = Rc::new(Cell::new(0));
    let (searched, looked_up) = (Rc::clone(&searches), Rc::clone(&alias_lookups));
    let timeouts = TmdbTimeouts {
        retry_delay: Box::new(|_| {}),
        ..TmdbTimeouts::default()
    };
    let provider = mock_provider(timeouts, move |request| {
        match encoded_path(request).as_str() {
            "/3/search/multi" => {
                searched
                    .borrow_mut()
                    .push(query(request).unwrap_or_default().to_string());
                respond_json(
                    r#"{"results": [{"media_type": "tv", "id": 1, "name": "Black Seraph", "original_name": "Black Seraph", "first_air_date": "2000-10-03"}]}"#,
                    200,
                )
            }
            "/3/tv/1/alternative_titles" => {
                looked_up.set(looked_up.get() + 1);
                respond_json(r#"{"success":false,"status_code":11}"#, 500)
            }
            other => panic!("Unexpected request {other}"),
        }
    });

    let run = run_processor(
        provider,
        &[
            "Dark.Angel.S01E01.1080p.WEB.mkv",
            "Dark.Angel.S01E02.1080p.WEB.mkv",
        ],
        Options::default(),
    );

    assert_eq!(2, run.stats.failed());
    assert_eq!(0, run.stats.skipped());
    // A failed search says nothing about the show, so it is not cached as a miss, and neither is the failed alias
    // lookup: the second episode looks it up again. The search itself answered, so it comes from the cache.
    assert_eq!(1, searches.borrow().len());
    assert_eq!(2, alias_lookups.get());
    assert_eq!(
        vec![
            "✗ Dark.Angel.S01E01.1080p.WEB.mkv — HTTP 500 fetching alternative titles of 'Black Seraph'",
            "✗ Dark.Angel.S01E02.1080p.WEB.mkv — HTTP 500 fetching alternative titles of 'Black Seraph'",
        ],
        failure_lines(&run)
    );
}

/// TMDB for "[05] デスノート (2006)": the film by its original title, two films that don't resemble it, and the show, which
/// only an alias names; the show's alias lookup answers with [aliases] and [status].
fn death_note(aliases: &'static str, status: u16) -> Box<dyn MetadataProvider> {
    mock_provider(outage_timeouts(), move |request| {
        match encoded_path(request).as_str() {
            "/3/search/multi" => respond_json(
                r#"{"results": [
                    {"media_type": "movie", "id": 16007, "title": "Death Note", "original_title": "デスノート", "release_date": "2006-06-17"},
                    {"media_type": "movie", "id": 1, "title": "Death Note: L", "original_title": "L", "release_date": "2008-02-09"},
                    {"media_type": "movie", "id": 2, "title": "Death Note: Light", "original_title": "Light", "release_date": "2016-10-29"},
                    {"media_type": "movie", "id": 3, "title": "Death Note: Relight", "original_title": "Relight", "release_date": "2007-08-31"},
                    {"media_type": "tv", "id": 13916, "name": "Death Note", "original_name": "DEATH NOTE", "first_air_date": "2006-10-04"}
                ]}"#,
                200,
            ),
            "/3/tv/13916/alternative_titles" => respond_json(aliases, status),
            other => panic!("Unexpected request {other}"),
        }
    })
}

#[test]
fn a_numbered_name_may_be_a_shows_by_an_alias() {
    let aliases =
        r#"{"id": 13916, "results": [{"iso_3166_1": "JP", "title": "デスノート", "type": ""}]}"#;

    let run = run_processor(
        death_note(aliases, 200),
        &["[05] デスノート (2006).mkv"],
        Options::default(),
    );

    assert_eq!(1, run.stats.skipped(), "{:?}", run.output);
}

#[test]
fn a_numbered_name_fails_when_the_aliases_of_the_shows_cant_be_looked_up() {
    let run = run_processor(
        death_note(r#"{"success":false,"status_code":11}"#, 500),
        &["[05] デスノート (2006).mkv"],
        Options::default(),
    );

    assert_eq!(1, run.stats.failed(), "{:?}", run.output);
}

// --- TmdbOutageTest ---
// A TMDB that stops answering mid-run, through the real provider: the run must not wait it out for every file. Kotlin
// caps each test at 5 s of real time; here a request that gets no answer times out at once, so the request counts
// alone show the run doesn't wait out a timeout per file.

fn outage_timeouts() -> TmdbTimeouts {
    TmdbTimeouts {
        connect_millis: 200,
        request_millis: 200,
        retries: 0,
        optional_request_millis: 200,
        unreachable_after: 3,
        retry_delay: Box::new(|_| {}),
    }
}

fn show_json(id: i32, name: &str, original_name: &str) -> String {
    format!(
        r#"{{"results": [{{"media_type": "tv", "id": {id}, "name": "{name}", "original_name": "{original_name}", "first_air_date": "2019-04-06"}}]}}"#
    )
}

#[test]
fn when_tmdb_stops_answering_only_the_first_files_wait_and_every_file_counts_as_failed() {
    let requests = Rc::new(Cell::new(0));
    let counted = Rc::clone(&requests);
    let provider = mock_provider(outage_timeouts(), move |_| {
        counted.set(counted.get() + 1);
        Err(TransportError::Timeout)
    });
    let file_names: Vec<String> = (1..=10)
        .map(|episode| format!("Ghosts.S04E{episode:02}.1080p.WEB.mkv"))
        .chain(["Dune.Part.Two.2024.1080p.WEB-DL.mkv".to_string()])
        .collect();
    let file_names: Vec<&str> = file_names.iter().map(String::as_str).collect();

    let run = run_processor(provider, &file_names, Options::default());

    assert_eq!(3, requests.get());
    assert_eq!(11, run.stats.failed());
    assert_eq!(0, run.stats.skipped());
    assert_eq!(0, run.stats.organized());
}

#[test]
fn episodes_of_a_season_looked_up_before_the_outage_are_still_organized() {
    let requests = Rc::new(Cell::new(0));
    let counted = Rc::clone(&requests);
    let provider = mock_provider(outage_timeouts(), move |request| {
        counted.set(counted.get() + 1);
        let path = encoded_path(request);
        if path.ends_with("search/multi") && query(request) == Some("ghosts") {
            respond_json(&show_json(1, "Ghosts", "Ghosts"), 200)
        } else if path.ends_with("tv/1/season/4") {
            let episodes: Vec<String> = (1..=10)
                .map(|episode| {
                    format!(
                        r#"{{"id": {episode}, "name": "Episode {episode}", "episode_number": {episode}, "season_number": 4}}"#
                    )
                })
                .collect();
            respond_json(
                &format!(
                    r#"{{"id": 14, "name": "Season 4", "season_number": 4, "episodes": [{}]}}"#,
                    episodes.join(",")
                ),
                200,
            )
        } else {
            Err(TransportError::Timeout)
        }
    });

    let run = run_processor(
        provider,
        &[
            "Ghosts.S04E01.1080p.WEB.mkv",
            "Ghosts.S04E02.1080p.WEB.mkv",
            "Ghosts.S04E03.1080p.WEB.mkv",
            "Severance.S02E01.1080p.WEB.mkv",
            "Severance.S02E02.1080p.WEB.mkv",
            "Silo.S02E01.1080p.WEB.mkv",
            "The.Bear.S03E01.1080p.WEB.mkv",
        ],
        Options::default(),
    );

    // Search and season for Ghosts, then three unanswered searches; The Bear isn't tried.
    assert_eq!(5, requests.get());
    for episode in 1..=3 {
        assert!(
            run.episode_of(&format!("Ghosts.S04E0{episode}.1080p.WEB.mkv"))
                .is_some()
        );
    }
    assert_eq!(3, run.stats.organized());
    assert_eq!(4, run.stats.failed());
    assert_eq!(0, run.stats.skipped());
}

#[test]
fn a_show_found_only_by_an_alias_whose_lookup_gets_no_answer_fails_instead_of_being_skipped() {
    let requests = Rc::new(Cell::new(0));
    let counted = Rc::clone(&requests);
    let provider = mock_provider(outage_timeouts(), move |request| {
        counted.set(counted.get() + 1);
        if encoded_path(request).ends_with("search/multi") {
            respond_json(&show_json(85937, "Demon Slayer", "鬼滅の刃"), 200)
        } else {
            Err(TransportError::Timeout)
        }
    });
    let file_names: Vec<String> = (1..=4)
        .map(|episode| format!("Kimetsu.no.Yaiba.S01E0{episode}.1080p.WEB.mkv"))
        .collect();
    let file_names: Vec<&str> = file_names.iter().map(String::as_str).collect();

    let run = run_processor(provider, &file_names, Options::default());

    // The failed search isn't cached as a miss, so every file looks the show up again. The search answered, so it
    // comes from the cache, and the alias lookup, which wasn't kept, waits out the short limit again. Optional
    // lookups that get no answer don't count toward TMDB being unreachable, so each file fails on its own timeout.
    assert_eq!(4, run.stats.failed());
    assert_eq!(0, run.stats.skipped());
    assert_eq!(5, requests.get());
    assert_eq!(
        (1..=4)
            .map(|episode| format!(
                "✗ Kimetsu.no.Yaiba.S01E0{episode}.1080p.WEB.mkv — TMDB request timed out fetching alternative titles of 'Demon Slayer'"
            ))
            .collect::<Vec<_>>(),
        failure_lines(&run)
    );
}

#[test]
fn alias_lookups_that_get_no_answer_do_not_stop_the_searches_that_answer() {
    let provider = mock_provider(outage_timeouts(), move |request| {
        let path = encoded_path(request);
        if path.ends_with("search/multi") && query(request) == Some("the matrix") {
            respond_json(
                r#"{"results": [{"media_type": "movie", "id": 603, "title": "The Matrix", "original_title": "The Matrix", "release_date": "1999-03-30"}]}"#,
                200,
            )
        } else if path.ends_with("search/multi") {
            respond_json(&show_json(85937, "Demon Slayer", "鬼滅の刃"), 200)
        } else {
            Err(TransportError::Timeout)
        }
    });

    // Three alias lookups in a row get no answer (a TMDB slower than their short timeout, not down): the film after
    // them is still searched and organized.
    let run = run_processor(
        provider,
        &[
            "Kimetsu.no.Yaiba.S01E01.1080p.WEB.mkv",
            "Kimetsu.no.Yaiba.S01E02.1080p.WEB.mkv",
            "Kimetsu.no.Yaiba.S01E03.1080p.WEB.mkv",
            "The.Matrix.1999.1080p.BluRay.x264-YTS.mkv",
        ],
        Options::default(),
    );

    assert_eq!(3, run.stats.failed());
    assert_eq!(1, run.stats.organized());
}

// --- LookupCancellationTest ---
// Skipped: a run cancelled during a season fetch counts no file as failed. Kotlin cancels the run's coroutine; the
// Rust client blocks, and Ctrl+C ends the process (MIGRATION.md, Phase 3).
// Skipped: a run cancelled during an IMDb lookup counts no file as failed, for the same reason.
// What has a Rust meaning is which request comes first after the search, the one Kotlin cancels during: checked below.

/// The path of the first request after the search, for one episode of a show TMDB finds.
fn first_request_after_the_search(naming_strategy: NamingStrategy) -> String {
    let requested = Rc::new(RefCell::new(Vec::<String>::new()));
    let recorded = Rc::clone(&requested);
    let timeouts = TmdbTimeouts {
        connect_millis: 5_000,
        request_millis: 5_000,
        retries: 0,
        optional_request_millis: 5_000,
        retry_delay: Box::new(|_| {}),
        ..TmdbTimeouts::default()
    };
    let provider = mock_provider(timeouts, move |request| {
        let path = encoded_path(request);
        if path.ends_with("search/multi") {
            return respond_json(&show_json(1, "Ghosts", "Ghosts"), 200);
        }
        recorded.borrow_mut().push(path);
        Err(TransportError::Timeout)
    });

    run_processor(
        provider,
        &["Ghosts.S04E01.1080p.WEB.mkv"],
        Options {
            naming_strategy,
            ..Options::default()
        },
    );

    let requested = requested.borrow();
    requested
        .first()
        .cloned()
        .expect("a request after the search")
}

#[test]
fn the_first_request_after_the_search_is_the_season_fetch() {
    let requested = first_request_after_the_search(NamingStrategy::Jellyfin);
    assert!(requested.ends_with("/season/4"), "requested {requested}");
}

// The Plex template looks the show's IMDb ID up before its season.
#[test]
fn the_first_request_after_the_search_is_the_imdb_lookup_with_the_plex_template() {
    let requested = first_request_after_the_search(NamingStrategy::Plex);
    assert!(
        requested.ends_with("/external_ids"),
        "requested {requested}"
    );
}

// --- SourceFailureTest ---

#[test]
fn a_missing_source_counts_as_failed() {
    for is_test_mode in [true, false] {
        let missing = temporary_root("plexify-missing").join("Movie (2020).mkv");
        let stats = process_source(&[missing], is_test_mode);
        assert_eq!(1, stats.failed(), "test mode: {is_test_mode}");
        assert_eq!(0, stats.skipped(), "test mode: {is_test_mode}");
    }
}

#[test]
fn a_source_that_can_t_be_examined_counts_as_failed() {
    // No file system accepts a name this long: Linux fails with ENAMETOOLONG, Windows with an invalid-name error.
    let stats = process_source(&[std::env::temp_dir().join("x".repeat(300))], true);
    assert_eq!(1, stats.failed());
    assert_eq!(0, stats.skipped());
}

#[test]
fn each_missing_source_counts_once() {
    let dir = temporary_root("plexify-missing");
    let stats = process_source(&[dir.join("a.mkv"), dir.join("b")], true);
    assert_eq!(2, stats.failed());
}

// --- DanglingSourceTest ---

#[test]
fn a_source_that_is_a_broken_symlink_counts_as_failed() {
    let root = files::TempRoot::new("plexify-dangling-source-test");
    let source = root.path().join("Inception.2010.1080p.mkv");
    if files::symlink(&source, "missing.mkv").is_none() {
        return;
    }
    let provider = Rc::new(FakeTmdb::new(Vec::new()));
    let organizer = RecordingOrganizer::new();
    let organized = Rc::clone(&organizer.recorded);
    let mut processor = processor(
        Box::new(SharedTmdb(Rc::clone(&provider))),
        NamingStrategy::Jellyfin,
        Box::new(organizer),
        Overrides::default(),
    );
    let (log, _) = captured(false);

    processor.process(
        &log,
        &source,
        &root.path().join("library"),
        OperationMode::Hardlink,
        true,
    );

    assert_eq!(1, processor.stats().failed());
    assert_eq!(0, processor.stats().skipped());
    assert!(provider.calls().searched_titles.is_empty());
    assert!(organized.borrow().organized.is_empty());
}

// --- RelativePathTest ---

#[test]
fn a_target_is_shown_without_the_library_it_is_in() {
    let episode = Path::new(
        "Breaking Bad (2008) [tmdbid-1396]/Season 01/Breaking Bad (2008) - S01E01 - Pilot.mkv",
    );
    for library in [
        "library",
        "library/",
        "/mnt/library",
        "./library",
        ".",
        "../library",
        "",
    ] {
        let library = Path::new(library);
        assert_eq!(
            relative_to(&library.join(episode), library),
            episode,
            "{library:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn a_target_is_shown_without_its_windows_library() {
    let target = Path::new(r"D:\Movies\Inception (2010)\Inception (2010).mkv");
    for library in [r"D:\Movies", r"D:\Movies\", "D:/Movies"] {
        assert_eq!(
            relative_to(target, Path::new(library)),
            Path::new(r"Inception (2010)\Inception (2010).mkv")
        );
    }
}

#[test]
fn a_path_that_is_not_in_the_library_is_shown_in_full() {
    for path in ["library-old/Movie.mkv", "other/Movie.mkv", "library"] {
        let path = Path::new(path);
        assert_eq!(relative_to(path, Path::new("library")), path);
    }
}

// --- UnsupportedSourceTest (Linux) ---

#[cfg(unix)]
mod unsupported_source {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    use plexify::files::fs::{MediaFileSystem, PlatformFileSystem};

    use super::{process_source, temporary_root};

    #[test]
    fn a_source_that_is_neither_a_file_nor_a_directory_counts_as_failed() {
        let stats = process_source(&[PathBuf::from("/dev/null")], true);
        assert_eq!(1, stats.failed());
        assert_eq!(0, stats.skipped());
    }

    #[test]
    fn a_source_that_can_t_be_examined_counts_as_failed() {
        with_locked_directory(|dir| {
            let source = dir.join("Movie (2020).mkv");
            // Not "doesn't exist".
            assert!(PlatformFileSystem.kind(&source).is_err());
            let stats = process_source(&[source], true);
            assert_eq!(1, stats.failed());
            assert_eq!(0, stats.skipped());
        });
    }

    #[test]
    fn a_source_directory_that_can_t_be_listed_counts_as_failed() {
        with_locked_directory(|dir| {
            let stats = process_source(&[dir.to_path_buf()], true);
            assert_eq!(1, stats.failed());
            assert_eq!(0, stats.skipped());
        });
    }

    #[test]
    fn a_directory_that_can_t_be_listed_inside_the_source_counts_as_failed() {
        with_locked_directory(|dir| {
            let stats = process_source(&[dir.parent().expect("a parent").to_path_buf()], true);
            assert_eq!(1, stats.failed());
            assert_eq!(0, stats.skipped());
        });
    }

    /// Runs [block] with a directory holding a movie that no one but root can list or enter, inside a directory of
    /// its own. Does nothing as root, who can read anything.
    fn with_locked_directory(block: impl FnOnce(&Path)) {
        let parent = temporary_root("plexify-locked");
        let dir = parent.join("Movie (2020)");
        let movie = dir.join("Movie (2020).mkv");
        fs::create_dir_all(&dir).expect("the folder");
        // A new folder belongs to the user the test runs as: uid 0 is root (Kotlin asks geteuid()).
        if fs::metadata(&parent).expect("the folder").uid() == 0 {
            let _ = fs::remove_dir_all(&parent);
            return;
        }
        fs::write(&movie, "").expect("the movie");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).expect("chmod 0");
        // Unlocked and removed before a failed assertion is passed on.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| block(&dir)));
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&parent);
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
    }
}
