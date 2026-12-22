//! The command line against Kotlin's: `testdata/cli/kotlin.json`, recorded from the Kotlin binary by
//! `testdata/cli/record.py`, holds what it printed and its exit status for each command line of
//! `testdata/cli/cases.json`. Here the same command lines go through the Rust command. A run must print the same lines
//! and exit the same way: its header names every option it read. A command line Kotlin rejects must be rejected with
//! the same status, but the help and the errors are clap's, in its own words. The recording ran in `rust/`, where
//! cargo runs this test, so the missing sources mean the same here.
//!
//! The Rust command gets the Kotlin binary's version. The Kotlin binary checked its built-in key with the real TMDB;
//! here a fake TMDB accepts only the built-in key of the test build. Nothing else is asked: the sources don't exist.
//!
//! A raw case is a Windows command line as it is typed, which the C runtime splits (and expands wildcards in): those
//! run the built binary itself.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use plexify::app::{Build, TMDB_ATTRIBUTION};
use plexify::cli::{self, Io};
use plexify::data::tmdb::{HttpRequest, HttpResponse, TmdbTimeouts, Transport, TransportError};
use serde_json::Value;
use support::{assert_no_failures, export};

const BUILT_IN_KEY: &str = "built-in-test-key";

const OPTION_NAMES: [&str; 25] = [
    "--tmdb-api-key",
    "--tmdb-access-token",
    "-m",
    "--mode",
    "-o",
    "--overwrite",
    "--test",
    "--verbose",
    "-t",
    "--title",
    "-s",
    "--season",
    "--episode-offset",
    "-y",
    "--year",
    "-tp",
    "--template-plex",
    "-tj",
    "--template-jellyfin",
    "-tc",
    "--template-custom",
    "-v",
    "--version",
    "-h",
    "--help",
];

const HOW_TO_SET_TMDB_KEY: &str = "Get a free key at https://www.themoviedb.org/settings/api and set TMDB_API_ACCESS_TOKEN (or pass --tmdb-access-token).";

fn response(status: u16, body: &str) -> HttpResponse {
    HttpResponse {
        status,
        headers: vec![(
            "Content-Type".to_string(),
            "application/json;charset=utf-8".to_string(),
        )],
        body: body.as_bytes().to_vec(),
    }
}

/// Answers the credential check: 200 for the built-in key, 401 for any other.
struct CredentialCheck;

impl Transport for CredentialCheck {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        assert_eq!(
            request.path, "authentication",
            "only the credential check is asked"
        );
        let built_in = request
            .query
            .iter()
            .any(|(name, value)| name == "api_key" && value == BUILT_IN_KEY);
        Ok(if built_in {
            response(
                200,
                r#"{"success":true,"status_code":1,"status_message":"Success."}"#,
            )
        } else {
            response(
                401,
                r#"{"success":false,"status_code":7,"status_message":"Invalid API key."}"#,
            )
        })
    }
}

/// Answers every request the same way.
struct Always(fn() -> Result<HttpResponse, TransportError>);

impl Transport for Always {
    fn get(&self, _: &HttpRequest) -> Result<HttpResponse, TransportError> {
        (self.0)()
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Run {
    status: i32,
    stdout: String,
    stderr: String,
}

fn run(
    build: Build,
    transport: Box<dyn Transport>,
    args: &[&str],
    env: Vec<(String, String)>,
) -> Run {
    let stdout = Rc::new(RefCell::new(String::new()));
    let stderr = Rc::new(RefCell::new(String::new()));
    let sink = |buffer: &Rc<RefCell<String>>| {
        let buffer = Rc::clone(buffer);
        Rc::new(move |line: &str| {
            let mut buffer = buffer.borrow_mut();
            buffer.push_str(line);
            buffer.push('\n');
        })
    };
    let io = Io {
        env: Box::new(move |name| {
            env.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }),
        build,
        transport: Box::new(move || transport),
        timeouts: TmdbTimeouts {
            retry_delay: Box::new(|_| {}),
            ..TmdbTimeouts::default()
        },
        stdout: sink(&stdout),
        stderr: sink(&stderr),
    };
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let status = cli::main(&args, io);
    let (stdout, stderr) = (stdout.borrow().clone(), stderr.borrow().clone());
    Run {
        status,
        stdout,
        stderr,
    }
}

fn build(version: &'static str, key: &'static str) -> Build {
    Build {
        version,
        tmdb_api_key: key,
        tmdb_access_token: "",
    }
}

/// The recorded cases for this system, with the Kotlin binary's version.
fn recorded() -> (&'static str, Vec<Value>) {
    let recorded = export("cli/kotlin.json");
    let version: &'static str = recorded["version"].as_str().unwrap().to_string().leak();
    let cases = recorded["cases"]
        .as_array()
        .expect("an array of cases")
        .iter()
        .filter(|case| {
            case["os"]
                .as_str()
                .is_none_or(|os| os == std::env::consts::OS)
        })
        .cloned()
        .collect();
    (version, cases)
}

fn expected(case: &Value) -> Run {
    Run {
        status: case["exit"].as_i64().unwrap() as i32,
        stdout: case["stdout"].as_str().unwrap().to_string(),
        stderr: case["stderr"].as_str().unwrap().to_string(),
    }
}

/// How [actual] falls short of what the Kotlin binary did, if it does.
fn difference(case: &Value, actual: &Run) -> Option<String> {
    let expected = expected(case);
    let same = if expected.stderr.starts_with("Usage: ") {
        // Each value Kotlin calls no integer or no mode; clap stops at the first one it finds.
        let bad_values: Vec<&str> = expected
            .stderr
            .lines()
            .filter_map(|line| {
                let (_, problem) = line.split_once("invalid value for -")?.1.split_once(": ")?;
                problem.strip_suffix(" is not a valid integer").or_else(|| {
                    problem
                        .strip_prefix("invalid choice: ")?
                        .split(". (")
                        .next()
                })
            })
            .collect();
        actual.status == expected.status
            && actual.stdout.is_empty()
            && actual.stderr.starts_with("error: ")
            && (bad_values.is_empty()
                || bad_values
                    .iter()
                    .any(|value| actual.stderr.contains(&format!("'{value}'"))))
    } else if expected.stdout.starts_with("Usage: ") {
        actual.status == 0 && actual.stdout.contains("Usage: ") && actual.stderr.is_empty()
    } else {
        *actual == expected
    };
    (!same).then(|| {
        format!(
            "{} {}\n  Kotlin: {expected:?}\n  Rust:   {actual:?}",
            case["name"].as_str().unwrap(),
            if case["raw"].is_null() {
                &case["args"]
            } else {
                &case["raw"]
            }
        )
    })
}

#[test]
fn every_command_line_is_read_as_the_kotlin_binary_read_it() {
    let (version, cases) = recorded();
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases.iter().filter(|case| case["raw"].is_null()) {
        checked += 1;
        let args: Vec<&str> = case["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect();
        let env: Vec<(String, String)> = case["env"]
            .as_object()
            .map(|env| {
                env.iter()
                    .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let actual = run(
            build(version, BUILT_IN_KEY),
            Box::new(CredentialCheck),
            &args,
            env,
        );
        failures.extend(difference(case, &actual));
    }
    assert!(checked > 60, "only {checked} cases checked");
    assert_no_failures("command lines", checked, &failures);
}

#[test]
fn the_help_names_every_option_and_credits_tmdb() {
    for name in ["-h", "--help"] {
        let help = run(
            build("1", ""),
            Box::new(CredentialCheck),
            &[name],
            vec![("TMDB_API_KEY".to_string(), "secret-key".to_string())],
        );
        assert_eq!((help.status, help.stderr.as_str()), (0, ""));
        for option in OPTION_NAMES
            .iter()
            .filter(|name| !["-tc", "--template-custom"].contains(name))
        {
            assert!(help.stdout.contains(option), "{option} is missing");
        }
        assert!(!help.stdout.contains("--template-custom"), "it was removed");
        assert!(!help.stdout.contains("secret-key"), "the help shows a key");
        // The help is wrapped, so compare it word by word.
        let words: Vec<&str> = help.stdout.split_whitespace().collect();
        assert!(words.join(" ").ends_with(TMDB_ATTRIBUTION));
    }
}

/// A wildcard gives all the files it matches: these two are the source and the destination.
#[cfg(windows)]
#[test]
fn a_wildcard_on_windows_gives_every_match() {
    let run = |pattern: &str| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_plexify"))
            .arg("--test")
            .arg(pattern)
            // No request leaves this computer: nothing listens there.
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .output()
            .expect("the binary runs");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let one_path = "the destination is missing";
    assert!(run("../testdata/cli/files/g*.txt").contains(one_path));
    let two_paths = run("../testdata/cli/files/e*.txt");
    assert!(!two_paths.contains(one_path), "{two_paths}");
    assert!(two_paths.contains("TMDB"), "{two_paths}");
}

#[test]
fn a_misspelled_option_is_an_error_even_when_it_starts_with_the_flag_for_the_version_or_the_help() {
    for typo in [
        "-verbose",
        "-overwrite",
        "--versio",
        "-hardlink",
        "-help",
        "--hel",
    ] {
        let actual = run(
            build("1", BUILT_IN_KEY),
            Box::new(CredentialCheck),
            &[typo, "missing-source", "missing-dest"],
            Vec::new(),
        );
        assert_eq!((actual.status, actual.stdout.as_str()), (1, ""), "{typo}");
    }
}

/// The binary splits a Windows command line as msvcrt does, wildcards expanded (src/kotlin/args.rs). The raw cases
/// are usage errors, so the binary's own key and TMDB don't matter.
#[cfg(windows)]
#[test]
fn every_raw_windows_command_line_is_split_as_the_kotlin_binary_split_it() {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let (_, cases) = recorded();
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases.iter().filter(|case| !case["raw"].is_null()) {
        checked += 1;
        let output = Command::new(env!("CARGO_BIN_EXE_plexify"))
            .raw_arg(case["raw"].as_str().unwrap())
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env_remove("TMDB_API_KEY")
            .env_remove("TMDB_API_ACCESS_TOKEN")
            .output()
            .expect("the binary runs");
        let text = |bytes: &[u8]| {
            String::from_utf8(bytes.to_vec())
                .unwrap()
                .replace("\r\n", "\n")
        };
        let actual = Run {
            status: output.status.code().unwrap(),
            stdout: text(&output.stdout),
            stderr: text(&output.stderr),
        };
        let expected = expected(case);
        assert!(
            expected.stdout.is_empty() && expected.status == 1,
            "a raw case must be a usage error: {case}"
        );
        failures.extend(difference(case, &actual));
    }
    assert!(checked >= 10, "only {checked} raw cases checked");
    assert_no_failures("raw command lines", checked, &failures);
}

#[test]
fn the_cases_cover_every_option_name() {
    let recorded = export("cli/kotlin.json");
    let all_args: Vec<&str> = recorded["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|case| case["args"].as_array())
        .flatten()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    for name in OPTION_NAMES {
        assert!(
            all_args
                .iter()
                .any(|arg| *arg == name || arg.starts_with(&format!("{name}="))),
            "no case uses {name}"
        );
    }
}

// What the run says when it can't start (Kotlin: `App.verifiedTmdbProvider`). The Kotlin binary always has a key and
// the real TMDB, so these come from App.kt's text.

fn plain_run(build: Build, transport: Box<dyn Transport>, env: Vec<(String, String)>) -> Run {
    run(build, transport, &["missing-source", "missing-dest"], env)
}

fn failed(message: &str) -> Run {
    Run {
        status: 1,
        stdout: String::new(),
        stderr: format!("{message}\n"),
    }
}

#[test]
fn a_build_without_a_key_and_no_user_credentials_cannot_start() {
    let actual = plain_run(build("1", ""), Box::new(CredentialCheck), Vec::new());
    assert_eq!(
        actual,
        failed(&format!(
            "No TMDB credentials, and this build has no built-in key. {HOW_TO_SET_TMDB_KEY}"
        ))
    );
}

#[test]
fn a_rejected_built_in_key_says_it_may_have_been_revoked() {
    let actual = plain_run(
        build("1", "revoked-key"),
        Box::new(CredentialCheck),
        Vec::new(),
    );
    assert_eq!(
        actual,
        failed(&format!(
            "TMDB rejected the built-in API key (HTTP 401); it may have been revoked. {HOW_TO_SET_TMDB_KEY}"
        ))
    );
}

#[test]
fn rejected_user_credentials_suggest_the_built_in_key_only_when_there_is_one() {
    let env = vec![("TMDB_API_ACCESS_TOKEN".to_string(), "wrong".to_string())];
    let rejected = "TMDB rejected your credentials (HTTP 401). Check --tmdb-access-token / TMDB_API_ACCESS_TOKEN and --tmdb-api-key / TMDB_API_KEY";
    assert_eq!(
        plain_run(
            build("1", BUILT_IN_KEY),
            Box::new(CredentialCheck),
            env.clone()
        ),
        failed(&format!(
            "{rejected}, or unset them to use the built-in key."
        ))
    );
    assert_eq!(
        plain_run(build("1", ""), Box::new(CredentialCheck), env),
        failed(&format!("{rejected}."))
    );
}

#[test]
fn a_credential_check_with_no_answer_says_tmdb_is_unreachable() {
    let unreachable = "TMDB is unreachable; check your connection (and proxy) and run again.";
    assert_eq!(
        plain_run(
            build("1", BUILT_IN_KEY),
            Box::new(Always(|| Err(TransportError::Timeout))),
            Vec::new()
        ),
        failed(&format!(
            "TMDB request timed out verifying credentials. {unreachable}"
        ))
    );
    assert_eq!(
        plain_run(
            build("1", BUILT_IN_KEY),
            Box::new(Always(|| Err(TransportError::Failed(
                "connection refused".to_string()
            )))),
            Vec::new()
        ),
        failed(&format!(
            "TMDB request failed verifying credentials: connection refused. {unreachable}"
        ))
    );
}

#[test]
fn a_credential_check_that_fails_otherwise_leaves_the_errors_to_the_files() {
    let actual = plain_run(
        build("1", BUILT_IN_KEY),
        Box::new(Always(|| Ok(response(500, "{}")))),
        Vec::new(),
    );
    assert_eq!(
        actual,
        Run {
            status: 1,
            stdout:
                "Plexify 1 | mode: HARDLINK | template: Jellyfin | destination: missing-dest\n---\n\
                     Error: Source path does not exist: missing-source\n---\n\
                     Done: 0 organized, 0 skipped, 1 failed.\n"
                    .to_string(),
            stderr: String::new(),
        }
    );
}
