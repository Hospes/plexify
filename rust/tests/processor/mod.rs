//! What the processor tests share (Kotlin: `ProcessorTestSupport.kt` and `Fixtures.kt`): a fake TMDB, an organizer
//! that records what it was given, and runs of the processor over empty files in a fresh temporary folder, with its
//! output captured.

#![allow(dead_code)] // each test file uses a part

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use plexify::core::processor::{MediaProcessor, Overrides, Stats};
use plexify::core::repository::MetadataRepository;
use plexify::data::{ErrorKind, MetadataError, MetadataProvider, MetadataResult};
use plexify::domain::metadata_service::MetadataService;
use plexify::domain::model::{
    CanonicalEpisode, CanonicalMedia, CanonicalSeason, CanonicalShow, Database, EpisodeGroup,
    ExternalIds, MediaId, MediaSearchResult, ParsedMediaInfo, SearchResult, SeasonTitles,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::files::fs::{MediaFileSystem, PlatformFileSystem, random_hex};
use plexify::files::organizer::{
    DefaultFileOrganizer, FileOrganizer, LibraryMedia, OperationMode, OrganizeOutcome,
};
use plexify::logging::Log;

// --- Search results as a provider returns them: a full match unless the confidence says otherwise ---

pub fn movie_result(title: &str, year: Option<&str>, tmdb_id: &str) -> MediaSearchResult {
    movie_result_with(title, year, tmdb_id, 100.0, &[])
}

pub fn movie_result_with(
    title: &str,
    year: Option<&str>,
    tmdb_id: &str,
    match_confidence: f64,
    alternative_titles: &[&str],
) -> MediaSearchResult {
    MediaSearchResult::Movie(SearchResult {
        title: title.to_string(),
        year: year.map(str::to_string),
        tmdb_id: Some(tmdb_id.to_string()),
        provider: "TMDb".to_string(),
        match_confidence,
        alternative_titles: strings(alternative_titles),
        ..SearchResult::default()
    })
}

pub fn show_result(title: &str, year: Option<&str>, tmdb_id: &str) -> MediaSearchResult {
    show_result_with(title, year, tmdb_id, ShowExtras::default())
}

/// The optional parts of a show result.
pub struct ShowExtras<'a> {
    pub match_confidence: f64,
    pub original_title: Option<&'a str>,
    pub alternative_titles: &'a [&'a str],
    pub season_titles: &'a [(&'a str, i32)],
}

impl Default for ShowExtras<'_> {
    fn default() -> Self {
        ShowExtras {
            match_confidence: 100.0,
            original_title: None,
            alternative_titles: &[],
            season_titles: &[],
        }
    }
}

pub fn show_result_with(
    title: &str,
    year: Option<&str>,
    tmdb_id: &str,
    extras: ShowExtras<'_>,
) -> MediaSearchResult {
    MediaSearchResult::TvShow(
        SearchResult {
            title: title.to_string(),
            year: year.map(str::to_string),
            tmdb_id: Some(tmdb_id.to_string()),
            provider: "TMDb".to_string(),
            match_confidence: extras.match_confidence,
            original_title: extras.original_title.map(str::to_string),
            alternative_titles: strings(extras.alternative_titles),
            ..SearchResult::default()
        },
        SeasonTitles::from_pairs(
            extras
                .season_titles
                .iter()
                .map(|(title, season)| (title.to_string(), *season)),
        ),
    )
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

/// An error of the kind Kotlin's `IllegalStateException` stands for.
pub fn illegal_state(message: &str) -> MetadataError {
    MetadataError::new(ErrorKind::IllegalState, message)
}

/// A season's episode numbers: `(season, first..=last)`.
pub type Seasons = Vec<(i32, std::ops::RangeInclusive<i32>)>;

/// A show's episode groups, as the fake TMDB answers them.
pub type EpisodeGroupsOf = Box<dyn Fn(&CanonicalShow) -> Vec<EpisodeGroup>>;

/// Kotlin's `FakeTmdb`: seasons by show ID, each listing its episode numbers; anything else is a 404. IMDb IDs are
/// "tt" + TMDB ID. Fetching one of [failing_seasons] ("showId:season") fails the first [season_failures] times, then
/// loads it. [episode_groups_of] gives a show's episode groups; the first [episode_group_failures] lookups fail.
/// [movies_by_year] answers the search with a year, empty for any other year; [year_search_failure] fails it.
/// [results_by_title] answers the general search for those titles instead of [results]. A lookup by ID finds any of
/// these results, or of [id_records], by its TMDB ID or "tt" + TMDB ID; [id_lookup_failure] fails it. Looking up the
/// external IDs of one of [failing_external_ids] (TMDB IDs) fails the first [external_id_failures] times; the records
/// in [without_imdb_id] have no IMDb ID.
pub struct FakeTmdb {
    pub results: Vec<MediaSearchResult>,
    pub seasons: Vec<(String, Seasons)>,
    pub failing_seasons: Vec<String>,
    pub season_failures: usize,
    pub episode_groups_of: EpisodeGroupsOf,
    pub episode_group_failures: usize,
    pub movies_by_year: Vec<(String, Vec<MediaSearchResult>)>,
    pub year_search_failure: Option<MetadataError>,
    pub results_by_title: Vec<(String, Vec<MediaSearchResult>)>,
    pub id_records: Vec<MediaSearchResult>,
    pub id_lookup_failure: Option<MetadataError>,
    pub failing_external_ids: Vec<String>,
    pub external_id_failures: usize,
    pub without_imdb_id: Vec<String>,
    pub calls: RefCell<Calls>,
}

/// What the fake TMDB was asked, in order.
#[derive(Debug, Default, Clone)]
pub struct Calls {
    pub season_fetches: Vec<String>,
    pub episode_group_fetches: Vec<String>,
    pub external_id_lookups: Vec<String>,
    pub year_searches: Vec<String>,
    pub searched_titles: Vec<String>,
    pub id_lookups: Vec<String>,
}

impl Default for FakeTmdb {
    fn default() -> Self {
        FakeTmdb {
            results: Vec::new(),
            seasons: Vec::new(),
            failing_seasons: Vec::new(),
            season_failures: usize::MAX,
            episode_groups_of: Box::new(|_| Vec::new()),
            episode_group_failures: 0,
            movies_by_year: Vec::new(),
            year_search_failure: None,
            results_by_title: Vec::new(),
            id_records: Vec::new(),
            id_lookup_failure: None,
            failing_external_ids: Vec::new(),
            external_id_failures: usize::MAX,
            without_imdb_id: Vec::new(),
            calls: RefCell::new(Calls::default()),
        }
    }
}

impl FakeTmdb {
    pub fn new(results: Vec<MediaSearchResult>) -> FakeTmdb {
        FakeTmdb {
            results,
            ..FakeTmdb::default()
        }
    }

    /// Seasons of one show: `seasons("8864", [(1, 1..=28)])`.
    pub fn with_seasons(mut self, show: &str, seasons: Seasons) -> FakeTmdb {
        self.seasons.push((show.to_string(), seasons));
        self
    }

    pub fn calls(&self) -> Calls {
        self.calls.borrow().clone()
    }

    fn look_up(&self, id: &MediaId, show: bool) -> MetadataResult<MediaSearchResult> {
        self.calls.borrow_mut().id_lookups.push(id.to_string());
        if let Some(failure) = &self.id_lookup_failure {
            return Err(failure.clone());
        }
        let known = self
            .results
            .iter()
            .chain(self.results_by_title.iter().flat_map(|(_, found)| found))
            .chain(self.movies_by_year.iter().flat_map(|(_, found)| found))
            .chain(&self.id_records);
        let found = known
            .filter(|result| result.is_show() == show)
            .find(|result| {
                let tmdb_id = result.common().tmdb_id.as_deref().unwrap_or("null");
                match id.database {
                    Database::Tmdb => tmdb_id == id.id,
                    Database::Imdb => format!("tt{tmdb_id}") == id.id,
                }
            });
        let Some(found) = found else {
            return Err(MetadataError::new(
                ErrorKind::NotFound,
                format!("HTTP 404 looking up {id}"),
            ));
        };
        let mut found = found.clone();
        match &mut found {
            MediaSearchResult::Movie(result) | MediaSearchResult::TvShow(result, _) => {
                if id.database == Database::Imdb {
                    result.imdb_id = Some(id.id.clone());
                }
                result.match_confidence = 0.0;
            }
        }
        Ok(found)
    }
}

/// The fake TMDB, shared with the test that reads what it was asked.
pub struct SharedTmdb(pub Rc<FakeTmdb>);

impl MetadataProvider for SharedTmdb {
    fn id(&self) -> &str {
        "tmdb"
    }

    fn supported_ids(&self) -> &[&str] {
        &["tmdbid", "imdbid"]
    }

    fn search(&self, title: &str, _year: Option<&str>) -> MetadataResult<Vec<MediaSearchResult>> {
        let fake = &self.0;
        fake.calls
            .borrow_mut()
            .searched_titles
            .push(title.to_string());
        Ok(fake
            .results_by_title
            .iter()
            .find(|(known, _)| known == title)
            .map_or_else(|| fake.results.clone(), |(_, found)| found.clone()))
    }

    fn search_movies(&self, _title: &str, year: &str) -> MetadataResult<Vec<MediaSearchResult>> {
        let fake = &self.0;
        fake.calls.borrow_mut().year_searches.push(year.to_string());
        if let Some(failure) = &fake.year_search_failure {
            return Err(failure.clone());
        }
        Ok(fake
            .movies_by_year
            .iter()
            .find(|(known, _)| known == year)
            .map(|(_, found)| found.clone())
            .unwrap_or_default())
    }

    fn movie(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        self.0.look_up(id, false)
    }

    fn show(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        self.0.look_up(id, true)
    }

    fn season(&self, show: &CanonicalShow, season: i32) -> MetadataResult<CanonicalSeason> {
        let fake = &self.0;
        let tmdb_id = show.tmdb_id.as_deref().unwrap_or("null");
        let key = format!("{tmdb_id}:{season}");
        let fetches = {
            let mut calls = fake.calls.borrow_mut();
            calls.season_fetches.push(key.clone());
            calls
                .season_fetches
                .iter()
                .filter(|fetched| **fetched == key)
                .count()
        };
        if fake.failing_seasons.contains(&key) && fetches <= fake.season_failures {
            return Err(illegal_state("TMDB rate limit reached (HTTP 429)"));
        }
        let episodes = fake
            .seasons
            .iter()
            .find(|(id, _)| id == tmdb_id)
            .and_then(|(_, seasons)| seasons.iter().find(|(number, _)| *number == season))
            .map(|(_, episodes)| episodes.clone());
        let Some(episodes) = episodes else {
            return Err(MetadataError::new(
                ErrorKind::NotFound,
                format!("HTTP 404 fetching season {season}"),
            ));
        };
        Ok(CanonicalSeason {
            show: show.clone(),
            season_number: season,
            episodes: episodes
                .map(|episode| CanonicalEpisode {
                    show: show.clone(),
                    season,
                    episode,
                    title: format!("Episode {episode}"),
                    last_episode: None,
                })
                .collect(),
        })
    }

    fn episode_groups(&self, show: &CanonicalShow) -> MetadataResult<Vec<EpisodeGroup>> {
        let fake = &self.0;
        let fetches = {
            let mut calls = fake.calls.borrow_mut();
            calls
                .episode_group_fetches
                .push(show.tmdb_id.clone().expect("a TMDB ID"));
            calls.episode_group_fetches.len()
        };
        if fetches <= fake.episode_group_failures {
            return Err(illegal_state("HTTP 503 fetching episode groups"));
        }
        Ok((fake.episode_groups_of)(show))
    }

    fn external_ids(&self, media: &CanonicalMedia) -> MetadataResult<ExternalIds> {
        let fake = &self.0;
        let tmdb_id = match media {
            CanonicalMedia::Movie(movie) => movie.tmdb_id.clone(),
            CanonicalMedia::TvShow(show) => show.tmdb_id.clone(),
        }
        .expect("a TMDB ID");
        let lookups = {
            let mut calls = fake.calls.borrow_mut();
            calls.external_id_lookups.push(tmdb_id.clone());
            calls
                .external_id_lookups
                .iter()
                .filter(|looked_up| **looked_up == tmdb_id)
                .count()
        };
        if fake.failing_external_ids.contains(&tmdb_id) && lookups <= fake.external_id_failures {
            return Err(illegal_state(&format!(
                "HTTP 503 fetching external IDs of {tmdb_id}"
            )));
        }
        Ok(ExternalIds {
            imdb_id: (!fake.without_imdb_id.contains(&tmdb_id)).then(|| format!("tt{tmdb_id}")),
        })
    }
}

/// What the recording organizer saw.
#[derive(Default)]
pub struct Recorded {
    /// The media each file is filed as, by its name.
    pub organized: HashMap<String, LibraryMedia>,
    /// The delegate's outcome for each file, by its path: names alone repeat across folders. A failure is kept as its
    /// message.
    pub outcomes: HashMap<String, Result<OrganizeOutcome, String>>,
}

/// Records the media each file is filed as (Kotlin: `RecordingOrganizer`). With a delegate, that organizer decides
/// the outcome (and its path); without one, every file is organized at the library's root.
pub struct RecordingOrganizer {
    pub delegate: Option<Box<dyn FileOrganizer>>,
    pub recorded: Rc<RefCell<Recorded>>,
}

impl RecordingOrganizer {
    pub fn new() -> RecordingOrganizer {
        RecordingOrganizer {
            delegate: None,
            recorded: Rc::default(),
        }
    }

    /// Through the real organizer with [strategy], without overwrite.
    pub fn real(strategy: NamingStrategy) -> RecordingOrganizer {
        RecordingOrganizer::with(Box::new(DefaultFileOrganizer::new(
            strategy,
            false,
            Box::new(PlatformFileSystem),
        )))
    }

    pub fn with(delegate: Box<dyn FileOrganizer>) -> RecordingOrganizer {
        RecordingOrganizer {
            delegate: Some(delegate),
            recorded: Rc::default(),
        }
    }
}

impl FileOrganizer for RecordingOrganizer {
    fn organize(
        &mut self,
        source: &Path,
        destination_root: &Path,
        media: &LibraryMedia,
        parsed: &ParsedMediaInfo,
        mode: OperationMode,
        is_test_mode: bool,
    ) -> io::Result<OrganizeOutcome> {
        let mut recorded = self.recorded.borrow_mut();
        recorded
            .organized
            .insert(plexify::files::path::name(source), media.clone());
        let Some(delegate) = &mut self.delegate else {
            return Ok(OrganizeOutcome::Organized(destination_root.to_path_buf()));
        };
        let outcome =
            delegate.organize(source, destination_root, media, parsed, mode, is_test_mode);
        recorded.outcomes.insert(
            source.to_string_lossy().into_owned(),
            match &outcome {
                Ok(outcome) => Ok(outcome.clone()),
                Err(error) => Err(error.to_string()),
            },
        );
        outcome
    }
}

/// How [run_processor] runs.
pub struct Options {
    pub naming_strategy: NamingStrategy,
    pub overrides: Overrides,
    /// A folder in the temporary directory to process instead of the directory itself.
    pub dir_name: Option<String>,
    pub verbose: bool,
    pub organizer: RecordingOrganizer,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            naming_strategy: NamingStrategy::Jellyfin,
            overrides: Overrides::default(),
            dir_name: None,
            verbose: false,
            organizer: RecordingOrganizer::new(),
        }
    }
}

/// A processor run: [output] is every line it printed, with the run's temporary folders as `<source>` and
/// `<library>`, so it reads the same on every platform and run. [source] is the folder processed.
pub struct ProcessorRun {
    pub stats: Stats,
    pub output: Vec<String>,
    pub recorded: Rc<RefCell<Recorded>>,
    pub source: PathBuf,
}

impl ProcessorRun {
    /// The organizer's outcome for [file_name], a name as passed to [run_processor] ("Show/Season 01/Show - S01E01.mkv").
    pub fn outcome_of(&self, file_name: &str) -> Option<Result<OrganizeOutcome, String>> {
        let path = file_name
            .split('/')
            .fold(self.source.clone(), |parent, segment| parent.join(segment));
        self.recorded
            .borrow()
            .outcomes
            .get(&*path.to_string_lossy())
            .cloned()
    }

    pub fn episode_of(&self, file_name: &str) -> Option<CanonicalEpisode> {
        match self.recorded.borrow().organized.get(file_name) {
            Some(LibraryMedia::Episode(episode)) => Some(episode.clone()),
            _ => None,
        }
    }

    pub fn show_of(&self, file_name: &str) -> Option<String> {
        self.episode_of(file_name)
            .and_then(|episode| episode.show.tmdb_id)
    }

    pub fn movie_of(&self, file_name: &str) -> Option<String> {
        match self.recorded.borrow().organized.get(file_name) {
            Some(LibraryMedia::Movie(movie)) => movie.tmdb_id.clone(),
            _ => None,
        }
    }

    /// The output with the counts line the CLI ends with, as the transcripts give it.
    pub fn transcript(&self) -> Vec<String> {
        let mut lines = self.output.clone();
        lines.push(format!(
            "Done: {} organized, {} skipped, {} failed.",
            self.stats.organized(),
            self.stats.skipped(),
            self.stats.failed()
        ));
        lines
    }
}

/// A fresh temporary folder: `<temp>/<prefix>-<number>`, as Kotlin names it.
pub fn temporary_root(prefix: &str) -> PathBuf {
    let number =
        u64::from_str_radix(&format!("{}{}", random_hex(), random_hex()), 16).expect("hex digits");
    std::env::temp_dir().join(format!("{prefix}-{number}"))
}

/// A processor over [provider], as the run builds it.
pub fn processor(
    provider: Box<dyn MetadataProvider>,
    naming_strategy: NamingStrategy,
    organizer: Box<dyn FileOrganizer>,
    overrides: Overrides,
) -> MediaProcessor {
    MediaProcessor::new(
        MetadataRepository::new(MetadataService::new(vec![provider], naming_strategy)),
        organizer,
        overrides,
    )
}

/// A log that keeps every line.
pub fn captured(verbose: bool) -> (Log, Rc<RefCell<Vec<String>>>) {
    let lines = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&lines);
    let log = Log::new(verbose, move |line| {
        sink.borrow_mut().push(line.to_string())
    });
    (log, lines)
}

/// Deletes the files a run was given, their folders, the source folder and [root], each on its own, as Kotlin does: a
/// delete removes only a file or an empty folder, so a run in test mode that wrote anything there fails the test.
fn delete_one_by_one(root: &Path, dir: &Path, files: &[PathBuf]) {
    let longer_than_dir = |folder: &PathBuf| folder.as_os_str().len() > dir.as_os_str().len();
    let mut folders: Vec<PathBuf> = files
        .iter()
        .flat_map(|file| {
            file.ancestors()
                .skip(1)
                .map(Path::to_path_buf)
                .take_while(longer_than_dir)
        })
        .collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.as_os_str().len()));
    folders.dedup();
    // The source folder and the folders above it, up to [root], without its `.` parts: Linux can't delete "a/.".
    let dir: PathBuf = dir.components().collect();
    let source_folders = dir
        .ancestors()
        .take_while(|folder| *folder != root)
        .map(Path::to_path_buf);
    for path in files
        .iter()
        .chain(&folders)
        .cloned()
        .chain(source_folders)
        .chain([root.to_path_buf()])
    {
        PlatformFileSystem
            .delete(&path)
            .unwrap_or_else(|error| panic!("deleting {}: {error}", path.display()));
    }
}

/// [line] as the transcripts give it: the run's temporary folders as `<library>` and `<source>`, and `/` between the
/// parts of a path. Kotlin prints that on Windows too, where Rust prints `\`.
pub fn printed(line: &str, library: &Path, source: &Path) -> String {
    let line = line
        .replace(&*library.to_string_lossy(), "<library>")
        .replace(&*source.to_string_lossy(), "<source>");
    if cfg!(windows) {
        line.replace('\\', "/")
    } else {
        line
    }
}

/// Processes empty files with these names, which may lead through folders ("Show/Season 01/Show - S01E01.mkv"), from a
/// fresh temporary directory (or a folder [Options::dir_name] in it), with a fresh processor, in test mode, into the
/// folder "library" of that directory (Kotlin: `runProcessor`).
pub fn run_processor(
    provider: Box<dyn MetadataProvider>,
    file_names: &[&str],
    options: Options,
) -> ProcessorRun {
    let root = temporary_root("plexify-processor-test");
    let dir = options
        .dir_name
        .as_ref()
        .map_or_else(|| root.clone(), |name| root.join(name));
    let library = root.join("library");
    // Without its `.` parts: on Linux `create_dir_all` can't make "a/b/." when "a/b" doesn't exist yet.
    fs::create_dir_all(dir.components().collect::<PathBuf>()).expect("the source folder");
    let files: Vec<PathBuf> = file_names
        .iter()
        .map(|name| {
            name.split('/')
                .fold(dir.clone(), |parent, segment| parent.join(segment))
        })
        .collect();
    for file in &files {
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).expect("the file's folder");
        }
        fs::write(file, "").expect("the file");
    }
    let recorded = Rc::clone(&options.organizer.recorded);
    let mut processor = processor(
        provider,
        options.naming_strategy,
        Box::new(options.organizer),
        options.overrides,
    );
    let (log, lines) = captured(options.verbose);
    processor.process(&log, &dir, &library, OperationMode::Hardlink, true);
    delete_one_by_one(&root, &dir, &files);

    // The library first: the source folder contains it, or is it (dir_name "library").
    let output = lines
        .borrow()
        .iter()
        .map(|line| printed(line, &library, &dir))
        .collect();
    ProcessorRun {
        stats: processor.stats(),
        output,
        recorded,
        source: dir,
    }
}
