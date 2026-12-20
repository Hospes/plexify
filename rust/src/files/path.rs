//! Paths built as kotlinx-io builds them, so every path Plexify prints reads as Kotlin's does.
//!
//! kotlinx-io 0.9.1 joins a path's parts with `/` on every platform, Windows included (`Path(base, parts)`), and drops
//! the separators a path ends with when it makes one (`Path(text)`), keeping a root such as `/` or `C:\`. Rust's
//! `PathBuf::join` uses `\` on Windows and keeps a trailing separator, so the walk, the organizer and the command line
//! build their paths here instead.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The path [text] names, without the separators it ends with (Kotlin: `Path(text)`). On Windows both `/` and `\` are
/// trimmed, but not the one after a drive (`C:\`) or the two that start a network path (`\\`).
pub fn path(text: impl Into<OsString>) -> PathBuf {
    let text = text.into();
    let bytes = text.as_encoded_bytes();
    let mut end = bytes.len();
    let limit = if cfg!(windows) {
        windows_limit(bytes)
    } else {
        1
    };
    while end > limit && is_separator(bytes[end - 1]) {
        end -= 1;
    }
    if end == bytes.len() {
        return PathBuf::from(text);
    }
    let mut bytes = text.into_encoded_bytes();
    bytes.truncate(end);
    // SAFETY: only ASCII separators were cut from the end, so the bytes still split at a character boundary of the
    // encoding they came from.
    PathBuf::from(unsafe { OsString::from_encoded_bytes_unchecked(bytes) })
}

/// [base] and [part] joined with `/`, unless [base] is empty or already ends with `/` (Kotlin: `Path(base, part)`).
pub fn join(base: &Path, part: impl AsRef<OsStr>) -> PathBuf {
    let mut text = base.as_os_str().to_owned();
    if !text.is_empty() && !text.as_encoded_bytes().ends_with(b"/") {
        text.push("/");
    }
    text.push(part);
    path(text)
}

/// [parts] joined as [`join`] joins two (Kotlin: `Path(first, *rest)`); empty for no parts.
pub fn join_all<I, S>(parts: I) -> PathBuf
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut parts = parts.into_iter();
    let Some(first) = parts.next() else {
        return PathBuf::new();
    };
    parts.fold(path(first.as_ref()), |joined, part| join(&joined, part))
}

/// The folder [of] is in, as kotlinx-io's `Path.parent` gives it; `None` for a bare name or a root. Kotlin cuts the text
/// with C's `dirname` ([`super::libgen`]), so a `.` part stays (`a/./b` is in `a/.`), and mingw-w64's collapses a run
/// of separators (`a//b/c` is in `a/b`).
pub fn parent(of: &Path) -> Option<PathBuf> {
    let of = path(of.as_os_str());
    let text = of.as_os_str().as_encoded_bytes();
    if !text.iter().any(|&byte| is_separator(byte)) {
        return None;
    }
    #[cfg(windows)]
    let parent = super::libgen::mingw_dirname(text);
    #[cfg(not(windows))]
    let parent = super::libgen::glibc_dirname(text).to_vec();
    if parent.is_empty() || parent == text {
        return None;
    }
    // SAFETY: `dirname` cuts the text only next to an ASCII separator and adds only ASCII, so the bytes still split at
    // a character boundary of the encoding they came from.
    Some(path(unsafe {
        OsString::from_encoded_bytes_unchecked(parent)
    }))
}

/// The last part of [of], as kotlinx-io's `Path.name` gives it: C's `basename` ([`super::libgen`]), so `.` and `..`
/// are names too, and empty for an empty path or `/`. On Windows a drive root (`C:/`) is named `/`. Kotlin reads it
/// through a UTF-8 C string, so a part that isn't valid Unicode (an unpaired UTF-16 surrogate on Windows, bytes that
/// aren't UTF-8 on Linux) has U+FFFD in its place there too.
pub fn name(of: &Path) -> String {
    let of = path(of.as_os_str());
    let text = of.as_os_str().as_encoded_bytes();
    if text.is_empty() || text == b"/" {
        return String::new();
    }
    #[cfg(windows)]
    let name = super::libgen::mingw_basename(text);
    #[cfg(not(windows))]
    let name = super::libgen::glibc_basename(text);
    // SAFETY: as for `parent`; `basename` only cuts next to ASCII separators or returns ASCII.
    unsafe { OsStr::from_encoded_bytes_unchecked(name) }
        .to_string_lossy()
        .into_owned()
}

fn is_separator(byte: u8) -> bool {
    byte == b'/' || (cfg!(windows) && byte == b'\\')
}

/// How much of a Windows path no trimming removes, in bytes: a drive and its root (`C:\`), the `\\` of a network path,
/// or else the first character. Kotlin looks for the colon in the second UTF-16 unit, so a first character outside
/// the BMP (two units) is never a drive.
fn windows_limit(bytes: &[u8]) -> usize {
    let first = bytes.first().map_or(1, |&byte| utf8_length(byte));
    if first < 4 && bytes.get(first) == Some(&b':') {
        // The drive letter, the colon and a separator after them; anything else there isn't trimmed anyway.
        first + 2
    } else if bytes.len() >= 2 && is_separator(bytes[0]) && bytes[1] == bytes[0] {
        2
    } else {
        1
    }
}

/// The length of the character a byte of WTF-8 (or UTF-8) starts.
fn utf8_length(byte: u8) -> usize {
    match byte {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(path: PathBuf) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn parts_are_joined_with_a_slash_on_every_platform() {
        assert_eq!(text(join(Path::new("lib"), "Show")), "lib/Show");
        assert_eq!(text(join(Path::new("lib/"), "Show")), "lib/Show");
        assert_eq!(text(join(Path::new(""), "Show")), "Show");
        assert_eq!(
            text(join_all(["lib", "Show", "Season 01"])),
            "lib/Show/Season 01"
        );
        assert_eq!(text(join_all(["lib", "", "Show"])), "lib/Show");
        assert_eq!(text(join_all::<[&str; 0], &str>([])), "");
    }

    #[test]
    fn a_trailing_separator_is_dropped_but_a_root_is_kept() {
        assert_eq!(text(path("lib/")), "lib");
        assert_eq!(text(path("lib//")), "lib");
        assert_eq!(text(path("/")), "/");
        assert_eq!(text(path("//")), if cfg!(windows) { "//" } else { "/" });
        assert_eq!(text(path("")), "");
    }

    fn parent_text(of: &str) -> Option<String> {
        parent(Path::new(of)).map(text)
    }

    #[test]
    fn a_parent_and_a_name_are_cut_from_the_text_as_kotlin_cuts_them() {
        // The case the review of PR #172 found: Rust's `Path::parent` drops the dot, Kotlin keeps it.
        assert_eq!(parent_text("a/S01/./ep.mkv").as_deref(), Some("a/S01/."));
        assert_eq!(name(Path::new("a/S01/.")), ".");
        assert_eq!(parent_text("a/S01/.").as_deref(), Some("a/S01"));
        assert_eq!(parent_text("a/./S01").as_deref(), Some("a/."));
        assert_eq!(name(Path::new("a/..")), "..");
        // A trailing separator is dropped first, as Kotlin's `Path` drops it.
        assert_eq!(parent_text("lib/Show/").as_deref(), Some("lib"));
        assert_eq!(name(Path::new("lib/Show/")), "Show");
        // No parent for a bare name, a root or an empty path; no name for an empty path or "/".
        assert_eq!(parent_text("Show"), None);
        assert_eq!(parent_text("/"), None);
        assert_eq!(parent_text(""), None);
        assert_eq!(parent_text("/lib").as_deref(), Some("/"));
        assert_eq!(name(Path::new("")), "");
        assert_eq!(name(Path::new("/")), "");
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_parent_is_cut_at_either_separator_and_a_drive_root_is_named_slash() {
        assert_eq!(parent_text(r"D:\lib\Show").as_deref(), Some(r"D:\lib"));
        assert_eq!(parent_text("D:/lib").as_deref(), Some("D:/"));
        assert_eq!(parent_text("D:/"), None);
        // mingw-w64 7 collapses the separators in the folder it returns.
        assert_eq!(
            parent_text("D://lib//Show//x").as_deref(),
            Some("D:/lib/Show")
        );
        assert_eq!(name(Path::new("D:/")), "/");
        assert_eq!(name(Path::new(r"\\server\share")), "share");
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_backslash_is_trimmed_too_but_a_drive_root_is_not() {
        assert_eq!(text(path(r"D:\lib\")), r"D:\lib");
        assert_eq!(text(path(r"D:\lib/\")), r"D:\lib");
        assert_eq!(text(path(r"D:\")), r"D:\");
        assert_eq!(text(path(r"D:\\")), r"D:\");
        assert_eq!(text(path("D:")), "D:");
        assert_eq!(text(path(r"\\server\share\")), r"\\server\share");
        assert_eq!(text(path(r"\\")), r"\\");
        assert_eq!(text(path(r"é:\\")), r"é:\");
        assert_eq!(text(path("\u{1D538}:\\\\")), "\u{1D538}:");
        // Kotlin joins after a backslash too: only a slash ends a path for joining.
        assert_eq!(text(join(Path::new(r"D:\"), "lib")), r"D:\/lib");
        assert_eq!(text(join(Path::new(r"D:\lib"), "Show")), r"D:\lib/Show");
    }

    #[cfg(not(windows))]
    #[test]
    fn on_linux_a_backslash_is_part_of_a_name() {
        assert_eq!(text(path(r"lib\")), r"lib\");
        assert_eq!(text(join(Path::new(r"lib\"), "Show")), r"lib\/Show");
    }
}
