//! The command line (Kotlin: `App`'s options and arguments). clap reads it, and [`crate::app`] runs the command.

use std::rc::Rc;

use clap::error::ErrorKind;
use clap::{CommandFactory, FromArgMatches, Parser};

use crate::app::{self, Build, EXIT_FAILED, EXIT_OK, Environment, Options, TMDB_ATTRIBUTION};
use crate::data::tmdb::{TmdbTimeouts, Transport};
use crate::domain::naming::strategy::NamingStrategy;
use crate::files::organizer::OperationMode;
use crate::files::path::path;

/// Organizes movies and TV shows into a library for Plex or Jellyfin.
#[derive(Debug, Parser)]
#[command(
    name = "plexify",
    disable_version_flag = true,
    disable_help_flag = true,
    args_override_self = true,
    override_usage = "plexify [OPTIONS] <SOURCE>... <DESTINATION>",
    after_help = TMDB_ATTRIBUTION
)]
struct Args {
    /// One or more sources, the files and folders to organize, then the destination: the root folder of the library,
    /// which is created when missing.
    // One list, as clap takes no option between the values of two positional arguments (`a --test b library`).
    #[arg(required_unless_present_any = ["version", "help"], value_name = "PATH")]
    paths: Vec<String>,

    /// How files get into the library.
    #[arg(
        short,
        long,
        value_enum,
        ignore_case = true,
        default_value = "HARDLINK"
    )]
    mode: OperationMode,

    /// Replace a different file already at the target path instead of skipping it. A file that already is the target
    /// (or a hardlink to it) is never touched.
    #[arg(short, long)]
    overwrite: bool,

    /// Perform a dry run without any actual file operations.
    #[arg(long)]
    test: bool,

    /// Show detailed pipeline logs (parsing, cache, providers, match scoring).
    #[arg(long)]
    verbose: bool,

    /// Override the title parsed from filenames. Applies to every file in this run; use when release names are too
    /// cryptic to detect the correct title.
    #[arg(short, long, allow_hyphen_values = true)]
    title: Option<String>,

    /// Override the season number parsed from filenames. Applies to every TV episode in this run (ignored for
    /// movies); use when the season only appears as a bare folder name like '2'.
    #[arg(short, long, value_name = "N", allow_negative_numbers = true)]
    season: Option<i32>,

    /// Add N to every episode number parsed from filenames (negative values subtract). Applies to every TV episode in
    /// this run; combine with -s for releases split differently from TMDB, e.g. '-s 1 --episode-offset 12' files
    /// 'Show S2 [01]' as S01E13.
    #[arg(long, value_name = "N", allow_negative_numbers = true)]
    episode_offset: Option<i32>,

    /// Override the release year parsed from filenames. Applies to every file in this run; use when metadata search
    /// matches the wrong year.
    #[arg(short, long, allow_negative_numbers = true)]
    year: Option<i32>,

    /// Name files for Jellyfin (the default). Short: -tj
    #[arg(long)]
    template_jellyfin: bool,

    /// Name files for Plex. Short: -tp
    #[arg(long)]
    template_plex: bool,

    /// Custom templates were removed. The option stays to say so.
    #[arg(long, hide = true, num_args = 0..=1, allow_hyphen_values = true)]
    template_custom: Option<Option<String>>,

    /// Your TMDB API key (v3). Overrides the built-in key. Env: TMDB_API_KEY
    #[arg(long, value_name = "KEY", allow_hyphen_values = true)]
    tmdb_api_key: Option<String>,

    /// Your TMDB API Read Access Token. Overrides the built-in key; preferred over --tmdb-api-key. Env:
    /// TMDB_API_ACCESS_TOKEN
    #[arg(long, value_name = "TOKEN", allow_hyphen_values = true)]
    tmdb_access_token: Option<String>,

    /// Print version
    // Flags of their own, this one and the next: clap's would answer the typos `-verbose` and `-hardlink` with the
    // version or the help and status 0, not with an error.
    #[arg(short, long)]
    version: bool,

    /// Print help
    #[arg(short, long)]
    help: bool,
}

/// The short names with two letters, which clap doesn't have: to it, `-tp` is the title "p", for every file.
const TWO_LETTER_NAMES: [(&str, &str); 3] = [
    ("-tp", "--template-plex"),
    ("-tj", "--template-jellyfin"),
    ("-tc", "--template-custom"),
];

/// [args] with each of the [`TWO_LETTER_NAMES`] written out, except where it is an option's value (`-t -tp`) or
/// comes after `--`.
fn with_long_names(command: &clap::Command, args: &[String]) -> Vec<String> {
    let mut is_value = false;
    let mut options_ended = false;
    args.iter()
        .map(|arg| {
            if options_ended || std::mem::take(&mut is_value) {
                return arg.clone();
            }
            let (name, value) = match arg.find('=') {
                Some(equals) => arg.split_at(equals),
                None => (arg.as_str(), ""),
            };
            if let Some((_, long)) = TWO_LETTER_NAMES.iter().find(|(short, _)| *short == name) {
                return format!("{long}{value}");
            }
            options_ended = arg == "--";
            is_value = takes_next_as_value(command, arg);
            arg.clone()
        })
        .collect()
}

/// Whether the argument after [arg] is its value: [arg] is the long name of an option with a value, or short names of
/// which the last has one (`-ot`).
fn takes_next_as_value(command: &clap::Command, arg: &str) -> bool {
    let has_value = |option: &clap::Arg| option.get_action().takes_values();
    let mut options = command.get_arguments();
    if let Some(long) = arg.strip_prefix("--") {
        return options.any(|option| option.get_long() == Some(long) && has_value(option));
    }
    let Some(names) = arg.strip_prefix('-') else {
        return false;
    };
    // The first option with a value takes the rest of the argument, or the next one when nothing is left.
    let first_with_value = names.char_indices().find(|&(_, name)| {
        command
            .get_arguments()
            .any(|option| option.get_short() == Some(name) && has_value(option))
    });
    first_with_value.is_some_and(|(index, name)| index + name.len_utf8() == names.len())
}

/// An environment variable's value by its name.
pub type Env = Box<dyn Fn(&str) -> Option<String>>;

/// What the command needs from outside, so tests can give their own.
pub struct Io {
    pub env: Env,
    pub build: Build,
    pub transport: Box<dyn FnOnce() -> Box<dyn Transport>>,
    pub timeouts: TmdbTimeouts,
    /// A line for standard output, without its line break.
    pub stdout: Rc<dyn Fn(&str)>,
    /// A line for standard error, without its line break.
    pub stderr: Rc<dyn Fn(&str)>,
}

/// What the command line asks for.
enum Request {
    Run(Options),
    Version,
    /// With the text to print.
    Help(String),
}

/// Reads [args] (without the program's name); [env] gives an environment variable's value.
fn parse(args: &[String], env: &Env) -> Result<Request, clap::Error> {
    let mut command = Args::command();
    let args = with_long_names(&command, args);
    let program = [command.get_name().to_string()];
    let matches = command.try_get_matches_from_mut(program.into_iter().chain(args))?;
    let args = Args::from_arg_matches(&matches)?;
    if args.help {
        return Ok(Request::Help(command.render_help().to_string()));
    }
    if args.version {
        return Ok(Request::Version);
    }
    if args.template_custom.is_some() {
        return Err(command.error(
            ErrorKind::UnknownArgument,
            "custom templates were removed; use --template-jellyfin (the default) or --template-plex",
        ));
    }
    let Some((destination, sources @ [_, ..])) = args.paths.split_last() else {
        return Err(command.error(
            ErrorKind::MissingRequiredArgument,
            "the destination is missing: give at least one source, then the destination",
        ));
    };
    Ok(Request::Run(Options {
        tmdb_api_key: args.tmdb_api_key.or_else(|| env("TMDB_API_KEY")),
        tmdb_access_token: args
            .tmdb_access_token
            .or_else(|| env("TMDB_API_ACCESS_TOKEN")),
        sources: sources.iter().map(|source| path(source)).collect(),
        // On Windows, `"D:\Library\"` arrives with its closing quote: the backslash escapes it.
        destination: path(destination.strip_suffix('"').unwrap_or(destination)),
        mode: args.mode,
        overwrite: args.overwrite,
        test_mode: args.test,
        verbose: args.verbose,
        title: args.title,
        season: args.season,
        episode_offset: args.episode_offset,
        year: args.year,
        // With both, Jellyfin wins, as in Kotlin.
        template: if args.template_plex && !args.template_jellyfin {
            NamingStrategy::Plex
        } else {
            NamingStrategy::Jellyfin
        },
    }))
}

/// Runs the command line [args] (without the program's name) and returns the exit status (Kotlin: `App.main`).
pub fn main(args: &[String], io: Io) -> i32 {
    let options = match parse(args, &io.env) {
        Ok(Request::Run(options)) => options,
        Ok(Request::Version) => {
            (io.stdout)(&format!("Plexify version {}", io.build.version));
            return EXIT_OK;
        }
        Ok(Request::Help(text)) => {
            (io.stdout)(text.trim_end());
            return EXIT_OK;
        }
        Err(error) => {
            (io.stderr)(error.render().to_string().trim_end());
            // clap's own status is 2.
            return EXIT_FAILED;
        }
    };
    let environment = Environment {
        build: io.build,
        transport: io.transport,
        timeouts: io.timeouts,
        output: io.stdout,
    };
    match app::run(&options, environment) {
        Ok(status) => status,
        Err(fatal) => {
            (io.stderr)(&fatal.0);
            EXIT_FAILED
        }
    }
}
