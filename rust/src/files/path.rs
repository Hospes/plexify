//! The few things Plexify asks of a path that `std::path` words another way.

use std::path::{Path, PathBuf};

/// The path a command-line argument names, without what `std::path` doesn't count as a part: doubled and trailing
/// separators, and a `.` after the start. It is printed with the system's own separator.
///
/// A bare Windows drive (`D:`, or `"D:\"`, whose closing quote the command line drops with the backslash) is the
/// drive's root. To Windows it is the drive's current folder, and `D:` joined with a name is a path in that folder.
/// `D:.` still is the current folder.
pub fn path(text: &str) -> PathBuf {
    let is_drive = matches!(text.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic());
    if cfg!(windows) && is_drive {
        return PathBuf::from(format!("{text}\\"));
    }
    Path::new(text).components().collect()
}

/// The last part of [of], as text; empty when it has none (a root, or one that ends in `..`). A name that isn't valid
/// Unicode has U+FFFD where it breaks.
pub fn name(of: &Path) -> String {
    of.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The folder [of] is in: `.` for a bare name, whose `Path::parent` is empty.
pub fn folder_of(of: &Path) -> &Path {
    match of.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_loses_doubled_and_trailing_separators() {
        let text = |argument: &str| path(argument).to_string_lossy().replace('\\', "/");
        assert_eq!(text("lib//Show/"), "lib/Show");
        assert_eq!(text("lib/./Show/."), "lib/Show");
        assert_eq!(text("./lib"), "./lib");
        assert_eq!(text("../lib/../Show"), "../lib/../Show");
        assert_eq!(text("."), ".");
        assert_eq!(text("/"), "/");
        assert_eq!(text(""), "");
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_argument_is_written_with_backslashes_and_keeps_its_root() {
        let text = |argument: &str| path(argument).to_string_lossy().into_owned();
        assert_eq!(text("D:/lib/Show/"), r"D:\lib\Show");
        assert_eq!(text(r"D:\"), r"D:\");
        assert_eq!(text("D:"), r"D:\");
        assert_eq!(path("D:.").join("Show"), Path::new("D:Show"));
        assert_eq!(text("D:lib"), "D:lib");
        assert_eq!(text(r"\\server\share\Show\"), r"\\server\share\Show");
        assert_eq!(text(r"\\?\D:\lib\Show"), r"\\?\D:\lib\Show");
    }

    #[test]
    fn a_name_is_the_last_part_and_a_folder_the_rest() {
        assert_eq!(name(Path::new("lib/Show/")), "Show");
        assert_eq!(name(Path::new("..")), "");
        assert_eq!(name(Path::new("")), "");
        assert_eq!(folder_of(Path::new("lib/Show")), Path::new("lib"));
        assert_eq!(folder_of(Path::new("Show")), Path::new("."));
    }
}
