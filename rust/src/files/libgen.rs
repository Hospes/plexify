//! C's `dirname` and `basename`, which kotlinx-io 0.9.1 calls for `Path.parent` and `Path.name` on the text of a path:
//! glibc's on Linux, and on Windows those of mingw-w64 7, the version Kotlin/Native links. They cut the text at its
//! separators and never read the file system, so a `.` or `..` part is a part like any other, where Rust's `Path`
//! drops a `.` in the middle of a path.
//!
//! mingw-w64 7 decodes the path in the system's code page and encodes the result back. Kotlin hands it UTF-8, and this
//! port reads it byte by byte, as mingw-w64 does in a single-byte code page (Windows-1252 and the like) and in UTF-8
//! (65001), where msvcrt passes the bytes through. A double-byte code page (Japanese, Chinese, Korean) is a Kotlin bug
//! that isn't ported (MIGRATION.md, "Kotlin bugs found").

/// mingw-w64 7's `dirname` of a non-empty [path]. Unlike POSIX's, it also collapses each run of separators in the
/// result into its first one, except a pair of equal ones that starts it.
#[cfg(any(windows, test))]
pub fn mingw_dirname(path: &[u8]) -> Vec<u8> {
    let separator = |index: usize| path.get(index).copied().is_some_and(mingw_separator);
    // "//" or "\\" is its own dirname.
    if path.len() == 2 && separator(0) && path[1] == path[0] {
        return path.to_vec();
    }
    // A drive ("C:") is kept as it is, unless the path starts with a separator.
    let start = if path.len() > 1 && !separator(0) && path[1] == b':' {
        2
    } else {
        0
    };
    if start == path.len() {
        return b".".to_vec();
    }
    // Where the last part starts: after the last run of separators that something follows.
    let mut last_part = start;
    let mut index = start;
    while index < path.len() {
        if separator(index) {
            while separator(index) {
                index += 1;
            }
            if index == path.len() {
                break;
            }
            last_part = index;
        }
        index += 1;
    }
    if last_part == start {
        // No separator before the last part: the path is only separators, or one part.
        let mut dirname = path[..start].to_vec();
        dirname.push(if separator(start) { path[start] } else { b'.' });
        return dirname;
    }
    // The dirname ends before the separators in front of the last part, keeping a leading pair of equal ones.
    let mut end = last_part - 1;
    while end > start && separator(end) {
        end -= 1;
    }
    if end == start && separator(start) && path[start + 1] == path[start] && !separator(start + 2) {
        end += 1;
    }
    let dirname = &path[..=end];
    // Collapse each run of separators, after a leading pair of exactly two equal ones.
    let leading = dirname
        .iter()
        .take_while(|&&byte| mingw_separator(byte))
        .count();
    let kept = if leading <= 2 && dirname.get(1) == dirname.first() {
        leading
    } else {
        0
    };
    let mut collapsed = dirname[..kept].to_vec();
    let mut index = kept;
    while index < dirname.len() {
        let byte = dirname[index];
        collapsed.push(byte);
        index += 1;
        if mingw_separator(byte) {
            while index < dirname.len() && mingw_separator(dirname[index]) {
                index += 1;
            }
        }
    }
    collapsed
}

/// mingw-w64 7's `basename` of a non-empty [path].
#[cfg(any(windows, test))]
pub fn mingw_basename(path: &[u8]) -> &[u8] {
    // A drive ("C:") is skipped, even after a separator.
    let start = if path.len() > 1 && path[1] == b':' {
        2
    } else {
        0
    };
    if start == path.len() {
        return b".";
    }
    let end = path
        .iter()
        .rposition(|&byte| !mingw_separator(byte))
        .map_or(0, |last| last + 1);
    if end <= start {
        // Nothing but separators after the drive.
        return b"/";
    }
    let name_start = path[start..end]
        .iter()
        .rposition(|&byte| mingw_separator(byte))
        .map_or(start, |separator| start + separator + 1);
    &path[name_start..end]
}

#[cfg(any(windows, test))]
fn mingw_separator(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

/// glibc's `dirname` of [path].
#[cfg(any(not(windows), test))]
pub fn glibc_dirname(path: &[u8]) -> &[u8] {
    let Some(mut last_slash) = path.iter().rposition(|&byte| byte == b'/') else {
        return b".";
    };
    if last_slash != 0 && last_slash == path.len() - 1 {
        // The path ends with slashes: look in front of them.
        let before = slashes_start(path, last_slash);
        if before != 0 {
            match path[..before].iter().rposition(|&byte| byte == b'/') {
                Some(found) => last_slash = found,
                None => return b".",
            }
        }
    }
    let start = slashes_start(path, last_slash);
    if start == 0 {
        // Only slashes in front: "/", or "//" for exactly two (POSIX lets "//" mean something else).
        return if last_slash == 1 {
            &path[..2]
        } else {
            &path[..1]
        };
    }
    &path[..start]
}

/// glibc's `__xpg_basename` (POSIX `basename`) of [path].
#[cfg(any(not(windows), test))]
pub fn glibc_basename(path: &[u8]) -> &[u8] {
    if path.is_empty() {
        return b".";
    }
    let end = path
        .iter()
        .rposition(|&byte| byte != b'/')
        .map_or(0, |last| last + 1);
    if end == 0 {
        return b"/";
    }
    let start = path[..end]
        .iter()
        .rposition(|&byte| byte == b'/')
        .map_or(0, |slash| slash + 1);
    &path[start..end]
}

/// Where the run of slashes that ends at [slash] starts.
#[cfg(any(not(windows), test))]
fn slashes_start(path: &[u8], slash: usize) -> usize {
    let mut start = slash;
    while start != 0 && path[start - 1] == b'/' {
        start -= 1;
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8]) -> &str {
        std::str::from_utf8(bytes).unwrap()
    }

    /// Path, dirname and basename, as mingw-w64 7's own functions gave them: a C program built with Kotlin/Native's
    /// mingw-w64 toolchain (`~/.konan/dependencies/msys2-mingw-w64-x86_64-2`) printed this table.
    const MINGW_TABLE: &str = include_str!("libgen_mingw.tsv");

    /// The same for glibc, printed by a C program on Ubuntu 24.04.
    const GLIBC_TABLE: &str = include_str!("libgen_glibc.tsv");

    fn rows(table: &str) -> impl Iterator<Item = (&str, &str, &str)> {
        table.lines().filter(|line| !line.is_empty()).map(|line| {
            let mut fields = line.split('\t');
            let row = (
                fields.next().unwrap(),
                fields.next().unwrap(),
                fields.next().unwrap(),
            );
            assert_eq!(fields.next(), None, "{line}");
            row
        })
    }

    #[test]
    fn mingw_dirname_and_basename_match_mingw_w64_7() {
        let mut count = 0;
        for (path, dirname, basename) in rows(MINGW_TABLE) {
            assert_eq!(
                text(&mingw_dirname(path.as_bytes())),
                dirname,
                "dirname of {path}"
            );
            assert_eq!(
                text(mingw_basename(path.as_bytes())),
                basename,
                "basename of {path}"
            );
            count += 1;
        }
        assert!(count > 50, "{count} rows");
    }

    #[test]
    fn glibc_dirname_and_basename_match_glibc() {
        let mut count = 0;
        for (path, dirname, basename) in rows(GLIBC_TABLE) {
            assert_eq!(
                text(glibc_dirname(path.as_bytes())),
                dirname,
                "dirname of {path}"
            );
            assert_eq!(
                text(glibc_basename(path.as_bytes())),
                basename,
                "basename of {path}"
            );
            count += 1;
        }
        assert!(count > 50, "{count} rows");
    }
}
