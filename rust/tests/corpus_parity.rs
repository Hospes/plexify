//! The pipeline against Kotlin's on the corpus: `testdata/corpus/`, written by the Kotlin test `CorpusExportTest`,
//! holds real release names run through Kotlin's parser, processor, `TmdbProvider` and organizer (in test mode)
//! against a hand-written TMDB, as `CorpusTest` and `RequestBudgetTest` run them. Here the same names go through the
//! Rust pipeline against the same TMDB, and each run must print the same lines (concise and verbose), send the same
//! requests in the same order, count the same, and file each name where Kotlin does.

mod processor;
mod support;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use plexify::data::tmdb::{
    HttpRequest, HttpResponse, Source, TmdbCredentials, TmdbHttp, TmdbProvider, TmdbTimeouts,
    Transport, TransportError,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::files::organizer::OrganizeOutcome;
use processor::{Options, ProcessorRun, RecordingOrganizer, run_processor};
use serde_json::{Value, json};
use support::export;

/// TMDB's body for a path it doesn't know, sent with HTTP 404.
const TMDB_NOT_FOUND: &str = r#"{"success":false,"status_code":34,"status_message":"The resource you requested could not be found."}"#;

// Parameters that never change what the fake TMDB answers (Kotlin: `TmdbResponder`).
const UNKEYED_PARAMETERS: [&str; 4] = ["api_key", "page", "include_adult", "external_source"];

/// Kotlin's `TmdbResponder`: answers each request by its path and parameters when the fixture has that key, else by
/// its path; anything else gets TMDB's 404, and is noted unless the fixture lists it as not found. Records every
/// request.
struct Responder {
    bodies: HashMap<String, String>,
    not_found: HashSet<String>,
    requests: RefCell<Vec<Value>>,
    unanswered: RefCell<Vec<String>>,
}

struct ResponderTransport(Rc<Responder>);

impl Transport for ResponderTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let responder = &self.0;
        let path = format!("/3/{}", request.encoded_path());
        let mut parameters = request.query.clone();
        parameters.sort_by(|a, b| a.0.cmp(&b.0));
        responder.requests.borrow_mut().push(json!({
            "path": path,
            "parameters": parameters.iter().map(|(name, value)| json!([name, value])).collect::<Vec<_>>(),
        }));
        let keyed: Vec<String> = parameters
            .iter()
            .filter(|(name, _)| !UNKEYED_PARAMETERS.contains(&name.as_str()))
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let key = if keyed.is_empty() {
            path.clone()
        } else {
            format!("{path}?{}", keyed.join("&"))
        };
        let body = responder
            .bodies
            .get(&key)
            .or_else(|| responder.bodies.get(&path));
        if body.is_none()
            && !responder.not_found.contains(&key)
            && !responder.not_found.contains(&path)
        {
            responder.unanswered.borrow_mut().push(key);
        }
        let (status, body) = match body {
            Some(body) => (200, body.clone()),
            None => (404, TMDB_NOT_FOUND.to_string()),
        };
        Ok(HttpResponse {
            status,
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: body.into_bytes(),
        })
    }
}

fn template(name: &str) -> NamingStrategy {
    match name {
        "Jellyfin" => NamingStrategy::Jellyfin,
        "Plex" => NamingStrategy::Plex,
        other => panic!("unknown template {other}"),
    }
}

fn lines(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("lines")
        .iter()
        .map(|line| line.as_str().expect("a line").to_string())
        .collect()
}

/// One run of [names] against [fixture], with a fresh processor and TMDB.
fn run(
    fixture: &Value,
    names: &[&str],
    strategy: NamingStrategy,
    verbose: bool,
) -> (ProcessorRun, Rc<Responder>) {
    let responder = Rc::new(Responder {
        bodies: fixture["bodies"]
            .as_object()
            .expect("bodies")
            .iter()
            .map(|(key, body)| (key.clone(), body.as_str().expect("a body").to_string()))
            .collect(),
        not_found: fixture["notFound"]
            .as_array()
            .expect("not found")
            .iter()
            .map(|key| key.as_str().expect("a key").to_string())
            .collect(),
        requests: RefCell::default(),
        unanswered: RefCell::default(),
    });
    let credentials = TmdbCredentials {
        api_key: None,
        access_token: Some("token".to_string()),
        source: Source::User,
    };
    let http = TmdbHttp::new(
        credentials,
        TmdbTimeouts {
            retry_delay: Box::new(|_| {}),
            ..TmdbTimeouts::default()
        },
        Box::new(ResponderTransport(Rc::clone(&responder))),
    );
    let provider = TmdbProvider::new(http);
    let run = run_processor(
        Box::new(provider),
        names,
        Options {
            naming_strategy: strategy,
            verbose,
            organizer: RecordingOrganizer::real(strategy),
            ..Options::default()
        },
    );
    (run, responder)
}

/// Where the file went, relative to the library, as `CorpusTest` describes it.
fn describe(run: &ProcessorRun, name: &str) -> String {
    match run.outcome_of(name) {
        None => "(not organized)".to_string(),
        Some(Err(message)) => format!("failed: {message}"),
        Some(Ok(outcome)) => {
            let relative = relative(&outcome.path().to_string_lossy());
            match outcome {
                OrganizeOutcome::Organized(_) => relative,
                OrganizeOutcome::AlreadyInPlace(_) => format!("AlreadyInPlace {relative}"),
                OrganizeOutcome::Replaced(_) => format!("Replaced {relative}"),
                OrganizeOutcome::TargetExists(_) => format!("TargetExists {relative}"),
                OrganizeOutcome::TakenInThisRun { .. } => format!("TakenInThisRun {relative}"),
            }
        }
    }
}

/// The path without the library it is in: `CorpusTest` strips `^(?:.*/)?plexify-processor-test-\d+/library/`.
fn relative(path: &str) -> String {
    let path = path.replace('\\', "/");
    const PREFIX: &str = "plexify-processor-test-";
    let mut search = 0;
    while let Some(found) = path[search..].find(PREFIX) {
        let start = search + found + PREFIX.len();
        let digits = path[start..].bytes().take_while(u8::is_ascii_digit).count();
        let rest = &path[start + digits..];
        if digits > 0
            && let Some(stripped) = rest.strip_prefix("/library/")
        {
            return stripped.to_string();
        }
        search = start;
    }
    path
}

#[test]
fn the_corpus_runs_match_kotlin() {
    let fixtures = export("corpus/tmdb.json");
    let runs = export("corpus/runs.json");
    let runs = runs["runs"].as_array().expect("runs");
    let mut failures: Vec<String> = Vec::new();
    for expected in runs {
        let label = format!(
            "{} ({}, {})",
            expected["name"].as_str().unwrap(),
            expected["template"].as_str().unwrap(),
            expected["fixture"].as_str().unwrap()
        );
        let fixture = &fixtures["fixtures"][expected["fixture"].as_str().unwrap()];
        let strategy = template(expected["template"].as_str().unwrap());
        let names = lines(&expected["files"]);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();

        for mode in ["concise", "verbose"] {
            let (run, responder) = run(fixture, &names, strategy, mode == "verbose");
            let unanswered = responder.unanswered.borrow();
            if !unanswered.is_empty() {
                failures.push(format!(
                    "{label}: requests the fixture has no answer for: {unanswered:?}"
                ));
            }
            diff_lines(
                &mut failures,
                &format!("{label} {mode}"),
                &lines(&expected[mode]),
                &run.output,
            );
            if mode == "concise" {
                continue;
            }
            let requests = responder.requests.borrow();
            let expected_requests = expected["requests"].as_array().expect("requests");
            if *requests != *expected_requests {
                let first = requests
                    .iter()
                    .zip(expected_requests)
                    .position(|(rust, kotlin)| rust != kotlin)
                    .unwrap_or(requests.len().min(expected_requests.len()));
                failures.push(format!(
                    "{label}: requests differ ({} in Rust, {} in Kotlin), first at {first}:\n  rust:   {}\n  kotlin: {}",
                    requests.len(),
                    expected_requests.len(),
                    requests.get(first).map_or("none".to_string(), Value::to_string),
                    expected_requests.get(first).map_or("none".to_string(), Value::to_string),
                ));
            }
            let stats = run.stats;
            let counts = format!(
                "{} organized, {} skipped, {} failed",
                stats.organized(),
                stats.skipped(),
                stats.failed()
            );
            if counts != expected["counts"] {
                failures.push(format!(
                    "{label}: counts {counts}, Kotlin {}",
                    expected["counts"]
                ));
            }
            for name in &names {
                let described = describe(&run, name);
                if described != expected["outcomes"][*name] {
                    failures.push(format!(
                        "{label}: {name}\n  rust:   {described}\n  kotlin: {}",
                        expected["outcomes"][*name]
                    ));
                }
            }
        }
    }
    support::assert_no_failures("corpus runs", runs.len(), &failures);
}

/// Notes where [actual] first differs from [expected], with a few lines of each.
fn diff_lines(failures: &mut Vec<String>, label: &str, expected: &[String], actual: &[String]) {
    if expected == actual {
        return;
    }
    let first = expected
        .iter()
        .zip(actual)
        .position(|(kotlin, rust)| kotlin != rust)
        .unwrap_or(expected.len().min(actual.len()));
    let around = |lines: &[String]| {
        lines
            .iter()
            .skip(first.saturating_sub(2))
            .take(6)
            .map(|line| format!("    {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    failures.push(format!(
        "{label}: output differs at line {} ({} lines in Rust, {} in Kotlin)\n  rust:\n{}\n  kotlin:\n{}",
        first + 1,
        actual.len(),
        expected.len(),
        around(actual),
        around(expected)
    ));
}
