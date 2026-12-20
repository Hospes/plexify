//! Processes source paths: each media file parsed, matched and organized, and reported once (Kotlin:
//! `MediaProcessor.kt` and `FileOutcome.kt`).

use std::io;
use std::path::{Path, PathBuf};

use super::describe_episode;
use super::episode_resolver::{EpisodeResolver, Resolution};
use super::match_search::MatchSearch;
use super::movie_matcher::{MovieMatch, MovieMatcher};
use super::repository::MetadataRepository;
use super::show_matcher::ShowMatcher;
use super::state::ShowStates;
use crate::data::MetadataError;
use crate::domain::matching::ranker::MatchRanker;
use crate::domain::model::{Episode, Movie, ParsedMediaInfo, or_null};
use crate::domain::parser;
use crate::files::fs::{FileKind, MediaFileSystem, PlatformFileSystem};
use crate::files::organizer::{FileOrganizer, LibraryMedia, OperationMode, OrganizeOutcome};
use crate::files::path::{name, parent};
use crate::files::walk::walk_files;
use crate::kotlin::text;
use crate::logging::Log;

const SUPPORTED_EXTENSIONS: [&str; 9] = [
    "mkv", "mp4", "avi", "mov", "wmv", "m4v", "mpg", "mpeg", "flv",
];

/// What became of one file, or of a source path that couldn't be processed. The processor prints each outcome as one
/// status line and counts it in its [`Stats`], so every file is counted exactly once.
#[derive(Debug)]
pub enum FileOutcome {
    /// Moved or hardlinked to the target (in test mode, would be). `replaced`: a different file there was replaced.
    Organized { target: PathBuf, replaced: bool },
    /// The file already is at the target, or is a hardlink of it: nothing was touched. Counted as skipped.
    AlreadyInPlace(PathBuf),
    /// Left alone for the reason given: no match, no such episode or season, a target taken, not a media file.
    Skipped(String),
    /// A lookup, the organizing or the source itself failed, as the reason says. The error is an unexpected one,
    /// which verbose mode prints in full.
    Failed {
        reason: String,
        error: Option<io::Error>,
    },
}

/// The run's counts so far. Only [count](Stats::count) changes them, once for each [`FileOutcome`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    organized: u32,
    skipped: u32,
    failed: u32,
}

impl Stats {
    pub fn organized(&self) -> u32 {
        self.organized
    }

    pub fn skipped(&self) -> u32 {
        self.skipped
    }

    pub fn failed(&self) -> u32 {
        self.failed
    }

    fn count(&mut self, outcome: &FileOutcome) {
        match outcome {
            FileOutcome::Organized { .. } => self.organized += 1,
            FileOutcome::AlreadyInPlace(_) | FileOutcome::Skipped(_) => self.skipped += 1,
            FileOutcome::Failed { .. } => self.failed += 1,
        }
    }
}

/// What the user set on the command line, over what file names say.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    pub title: Option<String>,
    pub season: Option<i32>,
    pub year: Option<String>,
    pub episode_offset: Option<i32>,
}

pub struct MediaProcessor {
    metadata: MetadataRepository,
    organizer: Box<dyn FileOrganizer>,
    overrides: Overrides,
    stats: Stats,
    search: MatchSearch,
    // What the run decided about each show key: the season its title names, its release seasons' shows, notices.
    show_states: ShowStates,
    episode_resolver: EpisodeResolver,
}

impl MediaProcessor {
    pub fn new(
        metadata: MetadataRepository,
        organizer: Box<dyn FileOrganizer>,
        overrides: Overrides,
    ) -> MediaProcessor {
        let search = MatchSearch::new(MatchRanker::new(overrides.year.clone()));
        MediaProcessor {
            metadata,
            organizer,
            overrides,
            stats: Stats::default(),
            search,
            show_states: ShowStates::default(),
            episode_resolver: EpisodeResolver::default(),
        }
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Processes [source], a media file or a folder of them, into the library at [destination].
    pub fn process(
        &mut self,
        log: &Log,
        source: &Path,
        destination: &Path,
        mode: OperationMode,
        is_test_mode: bool,
    ) {
        let file_system = PlatformFileSystem;
        let kind = match file_system.kind(source) {
            Ok(kind) => kind,
            Err(error) => return self.source_failed(log, error.to_string()),
        };
        let Some(kind) = kind else {
            return self.source_failed(
                log,
                format!("Source path does not exist: {}", text_of(source)),
            );
        };
        match kind {
            FileKind::DanglingLink => self.source_failed(
                log,
                format!(
                    "Source is a broken symlink, its target doesn't exist or can't be reached: {}",
                    text_of(source)
                ),
            ),
            FileKind::Directory => {
                let mut unreadable = false;
                let files = {
                    let stats = &mut self.stats;
                    walk_files(
                        source,
                        &file_system,
                        // Not counted as skipped: its files are all walked at the other path.
                        &mut |path, original| {
                            log.log(&format!(
                                "Warning: Skipping {}: it leads to {}, already walked",
                                text_of(path),
                                text_of(original)
                            ))
                        },
                        &mut |path, error| {
                            let reason = format!("Can't read {} ({error})", text_of(path));
                            log.log(&format!("Error: {reason}"));
                            stats.count(&FileOutcome::Failed {
                                reason,
                                error: None,
                            });
                            unreadable = true;
                        },
                    )
                };
                let media_files: Vec<PathBuf> = files
                    .into_iter()
                    .filter(|file| is_supported(file))
                    .collect();

                if media_files.is_empty() {
                    // After a read error, "nothing found" would be misleading: there may well be media in it.
                    if !unreadable {
                        log.log(&format!(
                            "No supported media files found in: {}",
                            text_of(source)
                        ));
                    }
                    return;
                }

                log.log(&format!(
                    "Processing directory: {} ({} media files)",
                    text_of(source),
                    media_files.len()
                ));
                for (index, media_file) in media_files.iter().enumerate() {
                    self.process_file(log, media_file, destination, mode, is_test_mode);
                    if index < media_files.len() - 1 {
                        log.debug("---"); // Separator for clarity between files
                    }
                }
            }
            FileKind::RegularFile => {
                if is_supported(source) {
                    self.process_file(log, source, destination, mode, is_test_mode);
                } else {
                    self.source_skipped(
                        log,
                        format!(
                            "File is not a supported media type, skipping: {}",
                            text_of(source)
                        ),
                    );
                }
            }
            FileKind::Other => self.source_failed(
                log,
                format!(
                    "Source is not a regular file or directory: {}",
                    text_of(source)
                ),
            ),
        }
    }

    fn process_file(
        &mut self,
        log: &Log,
        source: &Path,
        destination: &Path,
        mode: OperationMode,
        is_test_mode: bool,
    ) {
        let log = log.indent();
        log.debug(&format!("Processing: {}", text_of(source)));
        let parent_dir = parent(source);
        let parent_name = parent_dir.as_deref().map(name);
        let grandparent_name = parent_dir.as_deref().and_then(parent).as_deref().map(name);
        let parsed = parser::parse(
            &name(source),
            parent_name.as_deref(),
            grandparent_name.as_deref(),
        );
        let log = log.indent();
        let overrides = &self.overrides;
        let parsed = parsed.with_overrides(
            overrides.title.as_deref(),
            overrides.season,
            overrides.year.as_deref(),
            overrides.episode_offset,
        );
        let outcome = match parsed {
            ParsedMediaInfo::Movie(movie) => {
                self.process_movie(&log, source, destination, mode, movie, is_test_mode)
            }
            ParsedMediaInfo::Episode(episode) => {
                self.process_episode(&log, source, destination, mode, episode, is_test_mode)
            }
        };
        self.report(&log, source, destination, outcome);
    }

    fn process_movie(
        &mut self,
        log: &Log,
        source: &Path,
        destination: &Path,
        mode: OperationMode,
        parsed: Movie,
        is_test_mode: bool,
    ) -> FileOutcome {
        log.debug(&format!(
            "Parsed as Movie: Title='{}', Year='{}'",
            parsed.title,
            or_null(parsed.year.as_ref())
        ));

        let matcher = MovieMatcher {
            metadata: &self.metadata,
            search: &self.search,
            title_override: self.overrides.title.as_deref(),
            year_override: self.overrides.year.as_deref(),
        };
        let movie = match matcher.find(log, &parsed) {
            Err(error) => return lookup_failed(error),
            Ok(MovieMatch::Found(movie)) => movie,
            Ok(MovieMatch::NoResults) => {
                return FileOutcome::Skipped(format!("no metadata found for '{}'", parsed.title));
            }
            Ok(MovieMatch::NoConfidentMatch) => {
                return FileOutcome::Skipped(format!("no confident match for '{}'", parsed.title));
            }
        };

        log.debug(&format!("Found match: {movie}"));
        self.organize(
            source,
            destination,
            &LibraryMedia::Movie(movie),
            &ParsedMediaInfo::Movie(parsed),
            mode,
            is_test_mode,
        )
    }

    fn process_episode(
        &mut self,
        log: &Log,
        source: &Path,
        destination: &Path,
        mode: OperationMode,
        parsed: Episode,
        is_test_mode: bool,
    ) -> FileOutcome {
        log.debug(&format!(
            "Parsed as TV Show: Show='{}', Season: {}, Episode: {}",
            parsed.show_title,
            or_null(parsed.season),
            parsed.episode
        ));

        // Step 1: Find the candidate shows, best first.
        let mut matcher = ShowMatcher {
            metadata: &self.metadata,
            search: &self.search,
            show_states: &mut self.show_states,
            title_override: self.overrides.title.as_deref(),
            year_override: self.overrides.year.as_deref(),
        };
        let found = match matcher.find(log, parsed) {
            Ok(found) => found,
            Err(error) => return lookup_failed(error),
        };
        let Some(best) = found.shows.first() else {
            return FileOutcome::Skipped(format!(
                "no confident match for show '{}'",
                found.parsed.show_title
            ));
        };
        log.debug(&format!("Found show: {best}"));

        // Step 2: Find the season and the episode.
        let resolution = self.episode_resolver.resolve(
            log,
            &self.metadata,
            &mut self.show_states,
            source,
            &found.parsed,
            &found.shows,
            &found.key,
        );
        let episode = match resolution {
            Err(error) => return lookup_failed(error),
            Ok(Resolution::Found(episode)) => episode,
            Ok(Resolution::Skipped(reason)) => return FileOutcome::Skipped(reason),
        };

        log.debug(&format!("Found episode: {}", describe_episode(&episode)));
        self.organize(
            source,
            destination,
            &LibraryMedia::Episode(episode),
            &ParsedMediaInfo::Episode(found.parsed),
            mode,
            is_test_mode,
        )
    }

    fn organize(
        &mut self,
        source: &Path,
        destination: &Path,
        media: &LibraryMedia,
        parsed: &ParsedMediaInfo,
        mode: OperationMode,
        is_test_mode: bool,
    ) -> FileOutcome {
        match self
            .organizer
            .organize(source, destination, media, parsed, mode, is_test_mode)
        {
            Ok(OrganizeOutcome::Organized(target)) => FileOutcome::Organized {
                target,
                replaced: false,
            },
            Ok(OrganizeOutcome::Replaced(target)) => FileOutcome::Organized {
                target,
                replaced: true,
            },
            Ok(OrganizeOutcome::AlreadyInPlace(target)) => FileOutcome::AlreadyInPlace(target),
            Ok(OrganizeOutcome::TargetExists(target)) => {
                FileOutcome::Skipped(format!("target already exists: {}", text_of(&target)))
            }
            Ok(OrganizeOutcome::TakenInThisRun { path, claimed_by }) => {
                FileOutcome::Skipped(format!(
                    "same target as {} earlier in this run: {}",
                    name(&claimed_by),
                    text_of(&path)
                ))
            }
            Err(error) => FileOutcome::Failed {
                reason: error.to_string(),
                error: Some(error),
            },
        }
    }

    /// Prints [outcome] as [source]'s status line and counts it: the one place a file's outcome is reported.
    fn report(&mut self, log: &Log, source: &Path, destination: &Path, outcome: FileOutcome) {
        let file = name(source);
        match &outcome {
            FileOutcome::Organized { target, replaced } => {
                let relative = relative_to(&text_of(target), &text_of(destination));
                if *replaced {
                    log.status(&format!("✓ {file} → {relative} (replaced existing file)"));
                    log.debug(&format!("Replaced: {}", text_of(target)));
                } else {
                    log.status(&format!("✓ {file} → {relative}"));
                    log.debug(&format!("Organized at: {}", text_of(target)));
                }
            }
            FileOutcome::AlreadyInPlace(target) => log.status(&format!(
                "= {file} — already in the library: {}",
                text_of(target)
            )),
            FileOutcome::Skipped(reason) => log.status(&format!("✗ {file} — {reason}")),
            FileOutcome::Failed { reason, error } => {
                log.status(&format!("✗ {file} — {reason}"));
                // Kotlin prints the exception's stack trace to standard error here; Rust has none to print, so it
                // prints the error and its causes (an accepted difference, see MIGRATION.md).
                if let Some(error) = error
                    && log.is_verbose()
                {
                    crate::kotlin::console::eprintln(&error.to_string());
                    let mut cause = std::error::Error::source(error);
                    while let Some(found) = cause {
                        crate::kotlin::console::eprintln(&format!("Caused by: {found}"));
                        cause = found.source();
                    }
                }
            }
        }
        self.stats.count(&outcome);
    }

    /// A source path, or a path in a source folder, that failed: an `Error:` line naming it, counted as a failed file.
    fn source_failed(&mut self, log: &Log, reason: String) {
        log.log(&format!("Error: {reason}"));
        self.stats.count(&FileOutcome::Failed {
            reason,
            error: None,
        });
    }

    /// A source path left alone: a `Warning:` line naming it, counted as a skipped file.
    fn source_skipped(&mut self, log: &Log, reason: String) {
        log.log(&format!("Warning: {reason}"));
        self.stats.count(&FileOutcome::Skipped(reason));
    }
}

/// The lookup itself failed (a search, a season fetch or an IMDb lookup timed out, or hit an HTTP or network error),
/// so the file is a failure, not a miss.
fn lookup_failed(error: MetadataError) -> FileOutcome {
    FileOutcome::Failed {
        reason: error.message().to_string(),
        error: None,
    }
}

fn is_supported(file: &Path) -> bool {
    let file_name = name(file);
    let extension = match file_name.rfind('.') {
        Some(dot) => &file_name[dot + 1..],
        None => "",
    };
    SUPPORTED_EXTENSIONS.contains(&text::lowercase(extension).as_str())
}

/// The path as Kotlin's `Path.toString()` prints it.
pub fn text_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

const PATH_SEPARATORS: [char; 2] = ['/', '\\'];

/// [full] relative to [root], for showing a library path without the destination prefix. Falls back to the full path
/// when it is not under [root] (Kotlin: `Path.relativeTo`).
pub fn relative_to(full: &str, root: &str) -> String {
    let base = root.trim_end_matches(PATH_SEPARATORS);
    let Some(rest) = full.strip_prefix(base).filter(|_| !base.is_empty()) else {
        return full.to_string();
    };
    // "/library-old/x" is not under "/library": the root must end at a separator.
    if !rest.starts_with(PATH_SEPARATORS) {
        return full.to_string();
    }
    let rest = rest.trim_start_matches(PATH_SEPARATORS);
    if rest.is_empty() {
        full.to_string()
    } else {
        rest.to_string()
    }
}
