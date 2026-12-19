//! Walking a source folder (Kotlin: `walkFiles`).

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use super::fs::{FileIdentity, FileKind, MediaFileSystem};
use super::name_order;

/// Every regular file under [root] ([root] itself if it is one), recursively.
///
/// Each directory's entries are visited in [`name_order`], descending into a subdirectory where its name sorts, so the
/// order is the same on every platform and file system. The file system's own order is not: `readdir` on ext4 is hash
/// order, and FAT32/exFAT list entries in the order they were written. Which file comes first decides which of two
/// files with the same target keeps it, and which show a season is placed in.
///
/// A missing [root] yields nothing. A path that can't be examined, a directory that can't be listed, or a dangling
/// symlink goes to [on_unreadable] with the error and is skipped, so the caller can report it.
///
/// Symlinked directories (and junctions on Windows) are followed, but each directory is walked once, by
/// [`FileIdentity`]: a directory reached again (through a link back to one of its parents, or a second link to it)
/// goes to [on_revisited] with the path it was walked at, and is skipped. Of two paths to a directory, the one the walk
/// order reaches first is walked.
pub fn walk_files(
    root: &Path,
    file_system: &dyn MediaFileSystem,
    on_revisited: &mut dyn FnMut(&Path, &Path),
    on_unreadable: &mut dyn FnMut(&Path, &io::Error),
) -> Vec<PathBuf> {
    let mut walk = Walk {
        file_system,
        walked: HashMap::new(),
        files: Vec::new(),
        on_revisited,
        on_unreadable,
    };
    walk.visit(root);
    walk.files
}

struct Walk<'a> {
    file_system: &'a dyn MediaFileSystem,
    walked: HashMap<FileIdentity, PathBuf>,
    files: Vec<PathBuf>,
    on_revisited: &'a mut dyn FnMut(&Path, &Path),
    on_unreadable: &'a mut dyn FnMut(&Path, &io::Error),
}

impl Walk<'_> {
    fn visit(&mut self, path: &Path) {
        let kind = match self.file_system.kind(path) {
            Ok(kind) => kind,
            Err(error) => return (self.on_unreadable)(path, &error),
        };
        match kind {
            Some(FileKind::RegularFile) => self.files.push(path.to_path_buf()),
            Some(FileKind::Directory) => {
                // kind() just read it, so a missing identity is unlikely; such a directory is walked untracked.
                if let Some(identity) = self.file_system.identity(path) {
                    if let Some(original) = self.walked.get(&identity) {
                        let original = original.clone();
                        return (self.on_revisited)(path, &original);
                    }
                    self.walked.insert(identity, path.to_path_buf());
                }
                let mut children = match self.file_system.list(path) {
                    Ok(children) => children,
                    Err(error) => return (self.on_unreadable)(path, &error),
                };
                children.sort_by(|a, b| name_order::compare(&name(a), &name(b)));
                for child in children {
                    self.visit(&child);
                }
            }
            Some(FileKind::DanglingLink) => (self.on_unreadable)(
                path,
                &io::Error::new(
                    io::ErrorKind::NotFound,
                    "broken symlink: its target doesn't exist or can't be reached",
                ),
            ),
            Some(FileKind::Other) | None => {}
        }
    }
}

/// The last part of [path], as Kotlin's `Path.name` gives it. Kotlin reads it through a UTF-8 C string (`basename`),
/// so a part that isn't valid Unicode (an unpaired UTF-16 surrogate on Windows, bytes that aren't UTF-8 on Linux) has
/// U+FFFD in its place there too.
pub fn name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}
