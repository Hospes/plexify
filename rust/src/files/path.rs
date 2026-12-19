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
