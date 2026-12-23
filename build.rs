//! What the build bakes into the program:
//!
//! - `PLEXIFY_VERSION`: `git describe --tags --always`, plus `-RC` on a `release/…` branch and `-FEATURE` on a
//!   `feature/…` one.
//! - `PLEXIFY_TMDB_API_KEY` and `PLEXIFY_TMDB_API_ACCESS_TOKEN`, the built-in TMDB credentials: the environment
//!   variable of the same name (`TMDB_API_KEY`, `TMDB_API_ACCESS_TOKEN`), even when it is empty, else
//!   `local.properties` in the repository root, else empty.
//!
//! The build fails when git can't run.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const KEYS: [&str; 2] = ["TMDB_API_KEY", "TMDB_API_ACCESS_TOKEN"];

fn main() {
    let repository = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());

    let version = git(&repository, &["describe", "--tags", "--always"])
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let branch = git(&repository, &["branch", "--show-current"]);
    println!(
        "cargo:rustc-env=PLEXIFY_VERSION={version}{}",
        version_suffix(branch.trim())
    );
    watch_git(&repository);

    let local = repository.join("local.properties");
    watch(&local);
    let local = properties(&local);

    for key in KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        let value = env::var(key)
            .ok()
            .or_else(|| local.get(key).cloned())
            .unwrap_or_default();
        println!("cargo:rustc-env=PLEXIFY_{key}={value}");
    }
}

/// The suffix the branch gives the version.
fn version_suffix(branch: &str) -> &'static str {
    let named = |prefix: &str| {
        branch
            .strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty())
    };
    if named("release/") {
        "-RC"
    } else if named("feature/") {
        "-FEATURE"
    } else {
        ""
    }
}

fn git(repository: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repository)
        .output()
        .unwrap_or_else(|error| panic!("can't run git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("git printed text that isn't UTF-8")
}

/// Builds again when HEAD moves, a branch gets a commit, or a tag is added.
fn watch_git(repository: &Path) {
    let dir = |arg: &str| {
        let path = PathBuf::from(git(repository, &["rev-parse", arg]).trim());
        if path.is_absolute() {
            path
        } else {
            repository.join(path)
        }
    };
    let git_dir = dir("--git-dir");
    let common = dir("--git-common-dir");
    for path in [
        git_dir.join("HEAD"),
        common.join("refs"),
        common.join("packed-refs"),
    ] {
        watch(&path);
    }
}

/// Builds again when [path] changes. Cargo counts a watched file that doesn't exist as changed on every build, so a
/// missing one isn't watched: a key file created later needs `touch build.rs` (docs/setup.md).
fn watch(path: &Path) {
    if path.exists() {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

/// A Java `.properties` file as `java.util.Properties.load` reads it: `#` and `!` comments, `=`, `:` or white space
/// between key and value, `\` escapes (`\uXXXX` included) and line continuations. Empty when there is no such file.
fn properties(file: &Path) -> HashMap<String, String> {
    let Ok(bytes) = fs::read(file) else {
        return HashMap::new();
    };
    // Properties.load(InputStream) reads ISO 8859-1.
    let text: String = bytes.iter().map(|&byte| byte as char).collect();
    let mut entries = HashMap::new();
    for line in logical_lines(&text) {
        let (key, value) = split_entry(&line);
        entries.insert(key, value);
    }
    entries
}

const BLANK: [char; 3] = [' ', '\t', '\u{c}'];

/// The file's logical lines, with continuations joined and comment and blank lines dropped. Escapes are kept for
/// [split_entry].
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current: Option<String> = None;
    for raw in text.replace("\r\n", "\n").split(['\n', '\r']) {
        let trimmed = raw.trim_start_matches(BLANK);
        let mut line = match current.take() {
            Some(previous) => previous + trimmed,
            None => {
                if trimmed.is_empty() || trimmed.starts_with(['#', '!']) {
                    continue;
                }
                trimmed.to_string()
            }
        };
        let trailing = line.chars().rev().take_while(|&c| c == '\\').count();
        if trailing % 2 == 1 {
            line.pop();
            current = Some(line);
        } else {
            lines.push(line);
        }
    }
    lines.extend(current);
    lines
}

fn split_entry(line: &str) -> (String, String) {
    let chars: Vec<char> = line.chars().collect();
    let mut end = 0;
    let mut escaped = false;
    while end < chars.len() {
        let c = chars[end];
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '=' || c == ':' || BLANK.contains(&c) {
            break;
        }
        end += 1;
    }
    let mut start = end;
    while start < chars.len() && BLANK.contains(&chars[start]) {
        start += 1;
    }
    if start < chars.len() && (chars[start] == '=' || chars[start] == ':') {
        start += 1;
        while start < chars.len() && BLANK.contains(&chars[start]) {
            start += 1;
        }
    }
    (unescape(&chars[..end]), unescape(&chars[start..]))
}

fn unescape(chars: &[char]) -> String {
    let mut text = String::new();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        index += 1;
        if c != '\\' || index == chars.len() {
            if c != '\\' {
                text.push(c);
            }
            continue;
        }
        let escaped = chars[index];
        index += 1;
        match escaped {
            't' => text.push('\t'),
            'n' => text.push('\n'),
            'r' => text.push('\r'),
            'f' => text.push('\u{c}'),
            'u' => {
                let hex: String = chars[index..(index + 4).min(chars.len())].iter().collect();
                let code = u32::from_str_radix(&hex, 16)
                    .ok()
                    .filter(|_| hex.len() == 4)
                    .unwrap_or_else(|| panic!("malformed \\u{hex} escape in a properties file"));
                index += 4;
                text.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
            other => text.push(other),
        }
    }
    text
}
