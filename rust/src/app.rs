//! The command's run once its options are read (Kotlin: `App.run` and `verifiedTmdbProvider`). [`crate::cli`] reads
//! the command line.

use std::path::PathBuf;
use std::rc::Rc;

use crate::core::processor::{MediaProcessor, Overrides, Stats, text_of};
use crate::core::repository::MetadataRepository;
use crate::data::ErrorKind;
use crate::data::tmdb::{Source, TmdbCredentials, TmdbHttp, TmdbProvider, TmdbTimeouts, Transport};
use crate::domain::metadata_service::MetadataService;
use crate::domain::naming::strategy::NamingStrategy;
use crate::files::fs::PlatformFileSystem;
use crate::files::organizer::{DefaultFileOrganizer, OperationMode};
use crate::kotlin::text;
use crate::logging::Log;

/// Required by the TMDB API terms of use, section 3.
pub const TMDB_ATTRIBUTION: &str = "This product uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.";

const HOW_TO_SET_TMDB_KEY: &str = "Get a free key at https://www.themoviedb.org/settings/api and set TMDB_API_ACCESS_TOKEN (or pass --tmdb-access-token).";

pub const EXIT_OK: i32 = 0;

/// A file or source path failed. Invalid arguments exit with 1 too, as does a run that can't start (missing or
/// rejected TMDB credentials): either way, something needs looking at.
pub const EXIT_FAILED: i32 = 1;

/// What the build baked in (Kotlin: `BuildConfig`; see build.rs).
#[derive(Debug, Clone, Copy)]
pub struct Build {
    pub version: &'static str,
    pub tmdb_api_key: &'static str,
    pub tmdb_access_token: &'static str,
}

impl Build {
    pub const THIS: Build = Build {
        version: env!("PLEXIFY_VERSION"),
        tmdb_api_key: env!("PLEXIFY_TMDB_API_KEY"),
        tmdb_access_token: env!("PLEXIFY_TMDB_API_ACCESS_TOKEN"),
    };

    fn has_tmdb_key(&self) -> bool {
        !is_blank(self.tmdb_api_key) || !is_blank(self.tmdb_access_token)
    }
}

fn is_blank(value: &str) -> bool {
    text::trim(value).is_empty()
}

/// The command line, read (Kotlin: `App`'s options and arguments).
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub tmdb_api_key: Option<String>,
    pub tmdb_access_token: Option<String>,
    pub sources: Vec<PathBuf>,
    pub destination: PathBuf,
    pub mode: OperationMode,
    pub overwrite: bool,
    pub test_mode: bool,
    pub verbose: bool,
    pub title: Option<String>,
    pub season: Option<i32>,
    pub episode_offset: Option<i32>,
    pub year: Option<i32>,
    pub template: NamingStrategy,
}

/// A run that can't start, with what to do about it (Kotlin: the `CliktError` that `run` throws).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fatal(pub String);

/// What the run needs from outside, so tests can give their own.
pub struct Environment {
    pub build: Build,
    pub transport: Box<dyn FnOnce() -> Box<dyn Transport>>,
    pub timeouts: TmdbTimeouts,
    /// Where the run's own lines go (Kotlin: Clikt's `echo`).
    pub echo: Rc<dyn Fn(&str)>,
    /// Where the pipeline's lines go (Kotlin: `LoggingContext`'s `println`).
    pub output: Rc<dyn Fn(&str)>,
}

/// Runs the command: checks the TMDB credentials, processes every source and prints the totals. The exit status, or
/// the reason the run couldn't start.
pub fn run(options: &Options, environment: Environment) -> Result<i32, Fatal> {
    let Environment {
        build,
        transport,
        timeouts,
        echo,
        output,
    } = environment;
    let provider = verified_tmdb_provider(options, &build, transport, timeouts)?;
    let template = options.template;
    let organizer =
        DefaultFileOrganizer::new(template, options.overwrite, Box::new(PlatformFileSystem));
    let metadata =
        MetadataRepository::new(MetadataService::new(vec![Box::new(provider)], template));
    let overrides = Overrides {
        title: options.title.clone(),
        season: options.season,
        year: options.year.map(|year| year.to_string()),
        episode_offset: options.episode_offset,
    };
    let mut processor = MediaProcessor::new(metadata, Box::new(organizer), overrides);

    echo(&format!(
        "Plexify {} | mode: {}{} | template: {} | destination: {}",
        build.version,
        mode_name(options.mode),
        if options.overwrite {
            " (overwrite)"
        } else {
            ""
        },
        template.name(),
        text_of(&options.destination)
    ));
    let overrides: Vec<String> = [
        options
            .title
            .as_ref()
            .map(|title| format!("title='{title}'")),
        options.season.map(|season| format!("season={season}")),
        options
            .episode_offset
            .map(|offset| format!("episode-offset={offset}")),
        options.year.map(|year| format!("year={year}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !overrides.is_empty() {
        echo(&format!("Overrides: {}", overrides.join(", ")));
    }
    if options.test_mode {
        echo("!!! RUNNING IN TEST MODE (DRY RUN) - NO FILES WILL BE MODIFIED !!!");
    }
    if options.verbose {
        echo(&format!("Template: {}", describe_template(template)));
    }
    echo("---");
    for source in &options.sources {
        let sink = Rc::clone(&output);
        let log = Log::new(options.verbose, move |line| sink(line));
        processor.process(
            &log,
            source,
            &options.destination,
            options.mode,
            options.test_mode,
        );
    }
    echo("---");
    let stats = processor.stats();
    echo(&format!(
        "Done: {} organized, {} skipped, {} failed.",
        stats.organized(),
        stats.skipped(),
        stats.failed()
    ));
    Ok(exit_status(stats))
}

/// [`EXIT_FAILED`] when any file or source path failed, [`EXIT_OK`] otherwise. Skipped files aren't failures.
pub fn exit_status(stats: Stats) -> i32 {
    if stats.failed() > 0 {
        EXIT_FAILED
    } else {
        EXIT_OK
    }
}

/// The Kotlin enum constant's name.
pub fn mode_name(mode: OperationMode) -> &'static str {
    match mode {
        OperationMode::Move => "MOVE",
        OperationMode::Hardlink => "HARDLINK",
    }
}

/// What Kotlin's `NamingStrategy.toString()` gives.
pub fn describe_template(template: NamingStrategy) -> String {
    format!(
        "{} [\n    movieFolderTemplate='{}',\n    movieFileTemplate='{}',\n    tvShowFolderTemplate='{}',\n    \
         seasonFolderTemplate='{}',\n    episodeFileTemplate='{}'\n]",
        template.name(),
        template.movie_folder_template(),
        template.movie_file_template(),
        template.tv_show_folder_template(),
        template.season_folder_template(),
        template.episode_file_template()
    )
}

/// TMDB is the only metadata source, so the run fails up front when there are no credentials, TMDB rejects them, or
/// TMDB doesn't answer (timeout, no connection), with what to do about it, instead of a miss, an HTTP 401 or a wait
/// for the timeouts on every file. Other failures (an HTTP error) are left to the per-file errors, since they say
/// nothing about the credentials.
fn verified_tmdb_provider(
    options: &Options,
    build: &Build,
    transport: Box<dyn FnOnce() -> Box<dyn Transport>>,
    timeouts: TmdbTimeouts,
) -> Result<TmdbProvider, Fatal> {
    let credentials = TmdbCredentials::resolve(
        options.tmdb_api_key.as_deref(),
        options.tmdb_access_token.as_deref(),
        build.tmdb_api_key,
        build.tmdb_access_token,
    );
    // No user credentials and nothing built in: a build made without local.properties.
    let Some(credentials) = credentials else {
        return Err(Fatal(format!(
            "No TMDB credentials, and this build has no built-in key. {HOW_TO_SET_TMDB_KEY}"
        )));
    };
    let source = credentials.source;
    let provider = TmdbProvider::new(TmdbHttp::new(credentials, timeouts, transport()));
    let Err(error) = provider.verify_credentials() else {
        return Ok(provider);
    };
    match error.kind() {
        ErrorKind::CredentialsRejected => Err(Fatal(match source {
            Source::User => format!(
                "TMDB rejected your credentials (HTTP 401). Check --tmdb-access-token / TMDB_API_ACCESS_TOKEN and \
                 --tmdb-api-key / TMDB_API_KEY{}",
                if build.has_tmdb_key() {
                    ", or unset them to use the built-in key."
                } else {
                    "."
                }
            ),
            Source::BuiltIn => format!(
                "TMDB rejected the built-in API key (HTTP 401); it may have been revoked. {HOW_TO_SET_TMDB_KEY}"
            ),
        })),
        ErrorKind::Timeout | ErrorKind::Connection => Err(Fatal(format!(
            "{}. TMDB is unreachable; check your connection (and proxy) and run again.",
            error.message()
        ))),
        _ => Ok(provider),
    }
}
