//! The command line against Kotlin's: `testdata/cli/kotlin.json`, recorded from the Kotlin binary by
//! `testdata/cli/record.py`, holds what it printed and its exit status for each command line of
//! `testdata/cli/cases.json`. Here the same command lines go through the Rust command, which must print the same
//! lines on each stream and exit the same way. The recording ran in `rust/`, where cargo runs this test, so the
//! relative paths of the argument files and the missing sources mean the same here.
//!
//! The Rust command gets the Kotlin binary's version. The Kotlin binary checked its built-in key with the real TMDB; here a fake TMDB accepts only the built-in key of
//! the test build. Nothing else is asked: the sources don't exist.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use plexify::app::Build;
use plexify::cli::{self, Io};
use plexify::data::tmdb::{HttpRequest, HttpResponse, TmdbTimeouts, Transport, TransportError};
use support::{assert_no_failures, export};

const BUILT_IN_KEY: &str = "built-in-test-key";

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
        let (status, body) = if built_in {
            (
                200,
                r#"{"success":true,"status_code":1,"status_message":"Success."}"#,
            )
        } else {
            (
                401,
                r#"{"success":false,"status_code":7,"status_message":"Invalid API key."}"#,
            )
        };
        Ok(HttpResponse {
            status,
            headers: vec![(
                "Content-Type".to_string(),
                "application/json;charset=utf-8".to_string(),
            )],
            body: body.as_bytes().to_vec(),
        })
    }
}

struct Run {
    status: i32,
    stdout: String,
    stderr: String,
}

fn run(version: &'static str, args: &[String], env: Vec<(String, String)>) -> Run {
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
        build: Build {
            version,
            tmdb_api_key: BUILT_IN_KEY,
            tmdb_access_token: "",
        },
        transport: Box::new(|| Box::new(CredentialCheck)),
        timeouts: TmdbTimeouts {
            retry_delay: Box::new(|_| {}),
            ..TmdbTimeouts::default()
        },
        stdout: sink(&stdout),
        stderr: sink(&stderr),
    };
    let status = cli::main(args, io);
    let (stdout, stderr) = (stdout.borrow().clone(), stderr.borrow().clone());
    Run {
        status,
        stdout,
        stderr,
    }
}

#[test]
fn every_command_line_prints_and_exits_as_the_kotlin_binary_did() {
    let recorded = export("cli/kotlin.json");
    // The Kotlin binary's version: its length moves the tabs of a line that prints it.
    let version: &'static str = recorded["version"].as_str().unwrap().to_string().leak();
    let cases = recorded["cases"].as_array().expect("an array of cases");
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases {
        if case["os"]
            .as_str()
            .is_some_and(|os| os != std::env::consts::OS)
        {
            continue;
        }
        checked += 1;
        let args: Vec<String> = case["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap().to_string())
            .collect();
        let env: Vec<(String, String)> = case["env"]
            .as_object()
            .map(|env| {
                env.iter()
                    .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let run = run(version, &args, env);
        let expected = (
            case["exit"].as_i64().unwrap() as i32,
            case["stdout"].as_str().unwrap(),
            case["stderr"].as_str().unwrap(),
        );
        if (run.status, run.stdout.as_str(), run.stderr.as_str()) != expected {
            failures.push(format!(
                "{} {args:?}\n  Kotlin: exit {}, stdout {:?}, stderr {:?}\n  Rust:   exit {}, stdout {:?}, stderr {:?}",
                case["name"].as_str().unwrap(),
                expected.0,
                expected.1,
                expected.2,
                run.status,
                run.stdout,
                run.stderr
            ));
        }
    }
    assert!(checked > 100, "only {checked} cases checked");
    assert_no_failures("command lines", checked, &failures);
}

#[test]
fn the_cases_cover_every_option_name() {
    let recorded = export("cli/kotlin.json");
    let all_args: Vec<&str> = recorded["cases"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|case| case["args"].as_array().unwrap())
        .map(|arg| arg.as_str().unwrap())
        .collect();
    for name in [
        "--tmdb-api-key",
        "--tmdb-access-token",
        "-m",
        "--mode",
        "-o",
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
        "-tc",
        "--template-custom",
        "-v",
        "--version",
        "-h",
        "--help",
    ] {
        assert!(
            all_args
                .iter()
                .any(|arg| *arg == name || arg.starts_with(&format!("{name}="))),
            "no case uses {name}"
        );
    }
}
