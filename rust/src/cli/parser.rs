//! Reads Plexify's command line as Clikt 5.1.0 reads `App`'s (`parsers/ParserInternals.kt`, `parsers/
//! CommandLineParser.kt`, `internal/Finalization.kt`): the same tokens, values, errors and error order.
//!
//! 1. Every token is read first. An `@file` token is replaced by the file's tokens; a file that can't be read stops
//!    the parse at once.
//! 2. `-v`/`-h`, eager options, come next: the first one on the command line wins over every other error.
//! 3. Then every parse error and every value that doesn't convert, reported together.
//! 4. Then the check of the removed `-tc` option, only when there was no other error.

use super::argfile;
use super::suggest::suggestions;
use crate::app::Options;
use crate::domain::naming::strategy::NamingStrategy;
use crate::files::organizer::OperationMode;
use crate::files::path::path;
use crate::kotlin::text;

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run(Box<Options>),
    Version,
    Help,
}

/// A command line Clikt rejects: its errors, each printed on its own `Error:` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub Vec<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Param {
    TmdbApiKey,
    TmdbAccessToken,
    Mode,
    Overwrite,
    Test,
    Verbose,
    Title,
    Season,
    EpisodeOffset,
    Year,
    TemplatePlex,
    TemplateJellyfin,
    TemplateCustom,
    Version,
    Help,
}

struct Spec {
    param: Param,
    names: &'static [&'static str],
    takes_value: bool,
    hidden: bool,
    eager: bool,
    envvar: Option<&'static str>,
    /// The mutually exclusive template options.
    grouped: bool,
}

const fn spec(param: Param, names: &'static [&'static str], takes_value: bool) -> Spec {
    Spec {
        param,
        names,
        takes_value,
        hidden: false,
        eager: false,
        envvar: None,
        grouped: false,
    }
}

/// `App`'s options in the order Clikt registers them; `-h`/`--help` comes last, added when the parse starts.
const SPECS: [Spec; 15] = [
    Spec {
        envvar: Some("TMDB_API_KEY"),
        ..spec(Param::TmdbApiKey, &["--tmdb-api-key"], true)
    },
    Spec {
        envvar: Some("TMDB_API_ACCESS_TOKEN"),
        ..spec(Param::TmdbAccessToken, &["--tmdb-access-token"], true)
    },
    spec(Param::Mode, &["-m", "--mode"], true),
    spec(Param::Overwrite, &["-o", "--overwrite"], false),
    spec(Param::Test, &["--test"], false),
    spec(Param::Verbose, &["--verbose"], false),
    spec(Param::Title, &["-t", "--title"], true),
    spec(Param::Season, &["-s", "--season"], true),
    spec(Param::EpisodeOffset, &["--episode-offset"], true),
    spec(Param::Year, &["-y", "--year"], true),
    Spec {
        grouped: true,
        ..spec(Param::TemplatePlex, &["-tp", "--template-plex"], false)
    },
    Spec {
        grouped: true,
        ..spec(
            Param::TemplateJellyfin,
            &["-tj", "--template-jellyfin"],
            false,
        )
    },
    Spec {
        hidden: true,
        ..spec(Param::TemplateCustom, &["-tc", "--template-custom"], true)
    },
    Spec {
        eager: true,
        ..spec(Param::Version, &["-v", "--version"], false)
    },
    Spec {
        eager: true,
        ..spec(Param::Help, &["-h", "--help"], false)
    },
];

const REMOVED_CUSTOM_TEMPLATE: &str =
    "custom templates were removed; use --template-jellyfin (the default) or --template-plex";

fn find(name: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|spec| spec.names.contains(&name))
}

fn spec_of(param: Param) -> &'static Spec {
    SPECS.iter().find(|spec| spec.param == param).unwrap()
}

/// A name longer than two UTF-16 units, `-tp` included: such a token matches only as a whole.
fn is_long_name(name: &str) -> bool {
    text::utf16_len(name) > 2 && find(name).is_some()
}

/// Clikt's `splitOptionPrefix`: `""`, one of `- @ / +`, or two equal ones.
fn option_prefix(token: &str) -> &str {
    let mut chars = token.chars();
    let (Some(first), second) = (chars.next(), chars.next()) else {
        return "";
    };
    if text::utf16_len(token) < 2 || !"-@/+".contains(first) {
        ""
    } else if text::utf16_len(token) > 2 && second == Some(first) {
        &token[..2]
    } else {
        &token[..1]
    }
}

/// The prefixes of `App`'s option names.
fn is_known_prefix(prefix: &str) -> bool {
    prefix == "-" || prefix == "--"
}

#[derive(Debug, Clone)]
struct Invocation {
    param: Param,
    /// The name as the user wrote it, or the environment variable it came from.
    name: String,
    values: Vec<String>,
}

/// Reads [args]; [env] gives an environment variable's value. `Err` is what Clikt prints as a usage error.
pub fn parse(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<Command, UsageError> {
    let Tokens {
        invocations,
        arguments,
        errors,
    } = read_tokens(args)?;

    // Eager options: their own value-count errors, then the first one given.
    let eager: Vec<&Invocation> = in_first_appearance_order(&invocations)
        .into_iter()
        .filter(|invocation| spec_of(invocation.param).eager)
        .collect();
    let eager_errors: Vec<String> = first_count_error_per_option(&eager);
    if !eager_errors.is_empty() {
        return Err(UsageError(eager_errors));
    }
    if let Some(first) = eager.first() {
        return Ok(if first.param == Param::Version {
            Command::Version
        } else {
            Command::Help
        });
    }

    let mut errors = errors;
    let (sources, destination) = split_arguments(&arguments);
    if sources.is_empty() {
        errors.push("missing argument <source>".to_string());
    }
    if destination.is_none() {
        errors.push("missing argument <destination>".to_string());
    }

    let mut values = Values::default();
    let mut invoked: Vec<Param> = Vec::new();
    for invocation in &invocations {
        let spec = spec_of(invocation.param);
        if !spec.eager && !spec.grouped && !invoked.contains(&invocation.param) {
            invoked.push(invocation.param);
        }
    }
    let not_invoked = SPECS.iter().map(|spec| spec.param).filter(|param| {
        !invoked.contains(param) && !spec_of(*param).eager && !spec_of(*param).grouped
    });
    for param in invoked.clone().into_iter().chain(not_invoked) {
        let given: Vec<Invocation> = invocations
            .iter()
            .filter(|invocation| invocation.param == param)
            .cloned()
            .collect();
        if let Err(error) = finalize(param, given, env, &mut values) {
            errors.push(error);
        }
    }
    // The template group: its options' value-count errors, in the order they appear.
    let grouped: Vec<&Invocation> = in_first_appearance_order(&invocations)
        .into_iter()
        .filter(|invocation| spec_of(invocation.param).grouped)
        .collect();
    errors.extend(first_count_error_per_option(&grouped));
    if !errors.is_empty() {
        return Err(UsageError(errors));
    }

    if values.template_custom.is_some() {
        return Err(UsageError(vec![format!(
            "invalid value for --template-custom: {REMOVED_CUSTOM_TEMPLATE}"
        )]));
    }

    let invoked = |param: Param| {
        invocations
            .iter()
            .any(|invocation| invocation.param == param)
    };
    // The group's value is the last of its given options in declaration order, whatever the command line's order.
    let template = if invoked(Param::TemplateJellyfin) {
        NamingStrategy::Jellyfin
    } else if invoked(Param::TemplatePlex) {
        NamingStrategy::Plex
    } else {
        NamingStrategy::Jellyfin
    };
    let destination = destination.expect("checked above");
    Ok(Command::Run(Box::new(Options {
        tmdb_api_key: values.tmdb_api_key,
        tmdb_access_token: values.tmdb_access_token,
        sources: sources.iter().map(|source| path(source.as_str())).collect(),
        destination: path(destination.strip_suffix('"').unwrap_or(destination)),
        mode: values.mode.unwrap_or(OperationMode::Hardlink),
        overwrite: invoked(Param::Overwrite),
        test_mode: invoked(Param::Test),
        verbose: invoked(Param::Verbose),
        title: values.title,
        season: values.season,
        episode_offset: values.episode_offset,
        year: values.year,
        template,
    })))
}

/// The positional arguments: the last is the destination, all others are sources.
fn split_arguments(arguments: &[String]) -> (&[String], Option<&String>) {
    match arguments.len() {
        0 => (&[], None),
        1 => (arguments, None),
        n => (&arguments[..n - 1], arguments.last()),
    }
}

/// [invocations] grouped by option, each option where it first appears; each group keeps its own order.
fn in_first_appearance_order(invocations: &[Invocation]) -> Vec<&Invocation> {
    let mut params: Vec<Param> = Vec::new();
    for invocation in invocations {
        if !params.contains(&invocation.param) {
            params.push(invocation.param);
        }
    }
    params
        .into_iter()
        .flat_map(|param| {
            invocations
                .iter()
                .filter(move |invocation| invocation.param == param)
        })
        .collect()
}

/// Per option (in [invocations]' order), its first invocation with a value count the option doesn't take.
fn first_count_error_per_option(invocations: &[&Invocation]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut reported: Vec<Param> = Vec::new();
    for invocation in invocations {
        if reported.contains(&invocation.param) {
            continue;
        }
        if let Some(error) = count_error(invocation) {
            reported.push(invocation.param);
            errors.push(error);
        }
    }
    errors
}

fn count_error(invocation: &Invocation) -> Option<String> {
    let expected = usize::from(spec_of(invocation.param).takes_value);
    if invocation.values.len() == expected {
        return None;
    }
    Some(if expected == 0 {
        format!("option {} does not take a value", invocation.name)
    } else {
        format!("option {} requires a value", invocation.name)
    })
}

#[derive(Default)]
struct Values {
    tmdb_api_key: Option<String>,
    tmdb_access_token: Option<String>,
    mode: Option<OperationMode>,
    title: Option<String>,
    season: Option<i32>,
    episode_offset: Option<i32>,
    year: Option<i32>,
    template_custom: Option<String>,
}

/// An option's value from [given] (or its environment variable when it wasn't given): every invocation's value count
/// first, then every value converted, the last one kept. Its first error, if any.
fn finalize(
    param: Param,
    given: Vec<Invocation>,
    env: &dyn Fn(&str) -> Option<String>,
    values: &mut Values,
) -> Result<(), String> {
    let spec = spec_of(param);
    let invocations = if given.is_empty() {
        // The environment is read only for an option not on the command line; any value counts, "" included.
        match spec
            .envvar
            .and_then(|name| env(name).map(|value| (name, value)))
        {
            Some((name, value)) => vec![Invocation {
                param,
                name: name.to_string(),
                values: vec![value],
            }],
            None => Vec::new(),
        }
    } else {
        if let Some(error) = given.iter().find_map(count_error) {
            return Err(error);
        }
        given
    };
    let mut last: Option<String> = None;
    let mut converted: Vec<(String, String)> = Vec::new();
    for invocation in &invocations {
        if let Some(value) = invocation.values.first() {
            converted.push((invocation.name.clone(), value.clone()));
            last = Some(value.clone());
        }
    }
    let int = |convert: &mut dyn FnMut(i32)| -> Result<(), String> {
        for (name, value) in &converted {
            match text::to_int_or_null(value) {
                Some(number) => convert(number),
                None => {
                    return Err(format!(
                        "invalid value for {name}: {value} is not a valid integer"
                    ));
                }
            }
        }
        Ok(())
    };
    match param {
        Param::TmdbApiKey => values.tmdb_api_key = last,
        Param::TmdbAccessToken => values.tmdb_access_token = last,
        Param::Title => values.title = last,
        Param::TemplateCustom => values.template_custom = last,
        Param::Season => int(&mut |number| values.season = Some(number))?,
        Param::EpisodeOffset => int(&mut |number| values.episode_offset = Some(number))?,
        Param::Year => int(&mut |number| values.year = Some(number))?,
        Param::Mode => {
            for (name, value) in &converted {
                values.mode = Some(match text::lowercase(value).as_str() {
                    "move" => OperationMode::Move,
                    "hardlink" => OperationMode::Hardlink,
                    _ => {
                        return Err(format!(
                            "invalid value for {name}: invalid choice: {value}. (choose from MOVE, HARDLINK)"
                        ));
                    }
                });
            }
        }
        Param::Overwrite
        | Param::Test
        | Param::Verbose
        | Param::TemplatePlex
        | Param::TemplateJellyfin
        | Param::Version
        | Param::Help => {}
    }
    Ok(())
}

struct Tokens {
    invocations: Vec<Invocation>,
    arguments: Vec<String>,
    /// Unknown options, in the order of their tokens.
    errors: Vec<String>,
}

/// Clikt's `consumeTokens`. An argument file that can't be read is a usage error of its own.
fn read_tokens(args: &[String]) -> Result<Tokens, UsageError> {
    let mut tokens: Vec<String> = args.to_vec();
    let mut index = 0;
    let mut can_parse_options = true;
    let mut can_expand_files = true;
    let mut read = Tokens {
        invocations: Vec::new(),
        arguments: Vec::new(),
        errors: Vec::new(),
    };
    while index < tokens.len() {
        let token = tokens[index].clone();
        let prefix = option_prefix(&token);
        if can_expand_files && token.starts_with('@') && find(&token).is_none() {
            if let Some(argument) = token.strip_prefix("@@") {
                read.arguments.push(format!("@{argument}"));
                index += 1;
            } else {
                let inserted = argfile::tokens(&token[1..])
                    .map_err(|error| UsageError(vec![error.message()]))?;
                tokens.splice(index..=index, inserted);
            }
        } else if can_parse_options && token == "--" {
            index += 1;
            can_parse_options = false;
            can_expand_files = false;
        } else if can_parse_options
            && ((prefix.len() > 1 && is_known_prefix(prefix))
                || is_long_name(&token)
                || is_long_option_with_equals(prefix, &token))
        {
            index += read_long_option(&token, &tokens, index, &mut read);
        } else if can_parse_options
            && text::utf16_len(&token) >= 2
            && !prefix.is_empty()
            && is_known_prefix(prefix)
        {
            index += read_short_options(&token, &tokens, index, &mut read);
        } else {
            read.arguments.push(token);
            index += 1;
        }
    }
    Ok(read)
}

/// Clikt's `isLongOptionWithEquals`.
fn is_long_option_with_equals(prefix: &str, token: &str) -> bool {
    if !token.contains('=') || prefix.is_empty() {
        return false;
    }
    if prefix.len() > 1 {
        return true;
    }
    if is_long_name(text::substring_before(token, '=')) {
        return true;
    }
    find(&take_utf16(token, 2)).is_none()
}

/// The first [count] UTF-16 units of [s]; a character outside the BMP that would be cut stays out.
fn take_utf16(s: &str, count: usize) -> String {
    let mut taken = String::new();
    let mut units = 0;
    for c in s.chars() {
        units += c.len_utf16();
        if units > count {
            break;
        }
        taken.push(c);
    }
    taken
}

/// Clikt's `parseLongOpt`. The tokens it consumed.
fn read_long_option(token: &str, tokens: &[String], index: usize, read: &mut Tokens) -> usize {
    let (name, attached) = match token.find('=') {
        Some(equals) => (&token[..equals], Some(token[equals + 1..].to_string())),
        None => (token, None),
    };
    let Some(spec) = find(name) else {
        let candidates: Vec<&str> = SPECS
            .iter()
            .filter(|spec| !spec.hidden)
            .flat_map(|spec| spec.names.iter().copied())
            .collect();
        read.errors
            .push(no_such_option(name, &suggestions(name, &candidates)));
        return 1;
    };
    read_values(spec, name, attached, tokens, index, read)
}

/// Clikt's `parseShortOpt`: flags read one after another, up to an option that takes the rest of the token (or the
/// next token) as its value. An unknown letter makes the whole token an error, dropping the flags read before it.
fn read_short_options(token: &str, tokens: &[String], index: usize, read: &mut Tokens) -> usize {
    let mut flags = Vec::new();
    for (offset, c) in token.char_indices().skip(1) {
        // Kotlin reads the token one UTF-16 unit at a time, so a character outside the BMP is half a surrogate pair,
        // which prints as U+FFFD.
        let name = if c.len_utf16() == 2 {
            "-\u{fffd}".to_string()
        } else {
            format!("-{c}")
        };
        let Some(spec) = find(&name) else {
            let whole = format!("-{token}");
            let possibilities = if find(&whole).is_some() {
                vec![whole]
            } else {
                Vec::new()
            };
            read.errors.push(no_such_option(&name, &possibilities));
            return 1;
        };
        if spec.takes_value {
            let rest = &token[offset + c.len_utf8()..];
            let attached = (!rest.is_empty()).then(|| rest.to_string());
            read.invocations.append(&mut flags);
            return read_values(spec, &name, attached, tokens, index, read);
        }
        flags.push(Invocation {
            param: spec.param,
            name,
            values: Vec::new(),
        });
    }
    read.invocations.append(&mut flags);
    1
}

/// Clikt's `parseOptValues`: an attached value, else for an option that takes one, the next token, whatever it is.
fn read_values(
    spec: &Spec,
    name: &str,
    attached: Option<String>,
    tokens: &[String],
    index: usize,
    read: &mut Tokens,
) -> usize {
    let (values, consumed) = match attached {
        Some(value) => (vec![value], 1),
        None if spec.takes_value && index + 1 < tokens.len() => {
            (vec![tokens[index + 1].clone()], 2)
        }
        None => (Vec::new(), 1),
    };
    read.invocations.push(Invocation {
        param: spec.param,
        name: name.to_string(),
        values,
    });
    consumed
}

fn no_such_option(name: &str, possibilities: &[String]) -> String {
    match possibilities {
        [] => format!("no such option {name}"),
        [only] => format!("no such option {name}. Did you mean {only}?"),
        many => format!(
            "no such option {name}. (Possible options: {})",
            many.join(", ")
        ),
    }
}
