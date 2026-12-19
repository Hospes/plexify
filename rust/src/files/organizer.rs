//! Putting a file into the library (Kotlin: `FileOrganizer`, `OrganizeOutcome` and `DefaultFileOrganizer`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::fs::{
    CROSS_VOLUME_HINT, FileKind, MediaFileSystem, create_hard_link, is_same_file, random_hex,
    resolve_symbolic_link,
};
use super::path::{join, join_all};
use super::walk::name;
use crate::domain::model::{CanonicalEpisode, CanonicalMovie, ParsedMediaInfo};
use crate::domain::naming::path_formatter::{format_episode_path, format_movie_path};
use crate::domain::naming::strategy::NamingStrategy;

/// How a file gets into the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationMode {
    Move,
    Hardlink,
}

/// What a file is filed as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryMedia {
    Movie(CanonicalMovie),
    Episode(CanonicalEpisode),
}

/// What [`FileOrganizer::organize`] did (or, in test mode, would do) with a file, at the target it computed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrganizeOutcome {
    /// The file was moved or hardlinked to the target.
    Organized(PathBuf),
    /// The target already is the source file: the source sits at its target, or the target is a hardlink to it.
    /// Nothing was touched.
    AlreadyInPlace(PathBuf),
    /// A different file at the target was replaced by the source (only with overwrite on).
    Replaced(PathBuf),
    /// A different file is at the target. Neither file was touched.
    TargetExists(PathBuf),
    /// An earlier file of this run ([claimed_by](OrganizeOutcome::TakenInThisRun)) was organized to the target or
    /// already was there. The first file to claim a target keeps it, overwrite or not, so neither file was touched.
    TakenInThisRun { path: PathBuf, claimed_by: PathBuf },
}

impl OrganizeOutcome {
    /// The target.
    pub fn path(&self) -> &Path {
        match self {
            OrganizeOutcome::Organized(path)
            | OrganizeOutcome::AlreadyInPlace(path)
            | OrganizeOutcome::Replaced(path)
            | OrganizeOutcome::TargetExists(path)
            | OrganizeOutcome::TakenInThisRun { path, .. } => path,
        }
    }
}

pub trait FileOrganizer {
    fn organize(
        &mut self,
        source: &Path,
        destination_root: &Path,
        media: &LibraryMedia,
        parsed: &ParsedMediaInfo,
        mode: OperationMode,
        is_test_mode: bool,
    ) -> io::Result<OrganizeOutcome>;
}

const TEMPORARY_PREFIX: &str = ".plexify-";
/// For a symlink being moved, which [`DefaultFileOrganizer::delete_leftover_temporary_files`] must not delete.
const MOVED_LINK_PREFIX: &str = ".plexify-link-";

/// Names from [`temporary_path`] with [`TEMPORARY_PREFIX`], and nothing else a user might keep in the library.
fn is_temporary_name(name: &str) -> bool {
    name.strip_prefix(TEMPORARY_PREFIX)
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .is_some_and(|hex| {
            hex.len() == 8
                && hex
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// A temporary name next to [target]. It is short and fixed-length, so it can't push the path past a length limit
/// (Windows MAX_PATH) that the target itself fits in. It has no video extension, so a media server scanning the
/// library doesn't take it for a video.
fn temporary_path(target: &Path, prefix: &str) -> PathBuf {
    join(&parent(target), format!("{prefix}{}.tmp", random_hex()))
}

/// The folder [path] is in; "." for a bare name.
fn parent(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn other(message: String) -> io::Error {
    io::Error::other(message)
}

pub struct DefaultFileOrganizer {
    naming_strategy: NamingStrategy,
    /// Replace a different file already at the target instead of skipping it. Never applies to the source itself, or
    /// to a target an earlier file of this run claimed.
    overwrite: bool,
    file_system: Box<dyn MediaFileSystem>,
    /// Folders already cleared of leftover temporary files in this run.
    cleaned_folders: HashSet<PathBuf>,
    /// The volume of each folder [`Self::folder_volume`] read in this run, `None` where it couldn't be read.
    folder_volumes: HashMap<PathBuf, Option<u64>>,
    /// Targets that a file of this run was organized to (or, in test mode, would be) or already was at, each with that
    /// source. Nothing is written in test mode, so only this tells a dry run that a later file maps to the same target.
    claimed_targets: HashMap<PathBuf, PathBuf>,
}

impl DefaultFileOrganizer {
    pub fn new(
        naming_strategy: NamingStrategy,
        overwrite: bool,
        file_system: Box<dyn MediaFileSystem>,
    ) -> Self {
        DefaultFileOrganizer {
            naming_strategy,
            overwrite,
            file_system,
            cleaned_folders: HashSet::new(),
            folder_volumes: HashMap::new(),
            claimed_targets: HashMap::new(),
        }
    }

    fn relative_path(
        &self,
        source: &Path,
        media: &LibraryMedia,
        parsed: &ParsedMediaInfo,
    ) -> io::Result<PathBuf> {
        let strategy = self.naming_strategy;
        let source_name = name(source);
        let parts = match media {
            LibraryMedia::Movie(movie) => format_movie_path(
                &strategy.movie_folder_template(),
                &strategy.movie_file_template(),
                movie,
                parsed,
                &source_name,
            ),
            LibraryMedia::Episode(episode) => format_episode_path(
                &strategy.tv_show_folder_template(),
                &strategy.season_folder_template(),
                &strategy.episode_file_template(),
                episode,
                parsed,
                &source_name,
            ),
        }
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.0))?;
        Ok(join_all(parts))
    }

    /// Fails when [source] and [target] are on different volumes: neither a hardlink nor a rename can cross them, and
    /// plexify doesn't copy. A hardlink links the file a symlink points at, a move renames the link itself, so that is
    /// the file whose volume counts. Folders are compared, not files: on overlayfs (Docker) a file can report the
    /// device of the layer it comes from while every folder reports the overlay's. Volumes that can't be read pass the
    /// check, and the operation itself reports any failure.
    fn check_same_volume(
        &mut self,
        source: &Path,
        target: &Path,
        mode: OperationMode,
    ) -> io::Result<()> {
        let file = match mode {
            OperationMode::Hardlink => resolve_symbolic_link(source)
                .ok()
                .flatten()
                .unwrap_or_else(|| source.to_path_buf()),
            OperationMode::Move => source.to_path_buf(),
        };
        let Some(source_volume) = self.folder_volume(&file) else {
            return Ok(());
        };
        let Some(target_volume) = self.folder_volume(target) else {
            return Ok(());
        };
        if source_volume == target_volume {
            return Ok(());
        }
        let operation = match mode {
            OperationMode::Hardlink => "Can't hardlink to another volume",
            OperationMode::Move => {
                "Can't move to another volume: plexify renames files and doesn't copy them"
            }
        };
        Err(other(format!("{operation}{CROSS_VOLUME_HINT}")))
    }

    /// The volume of the folder holding [path], read from its nearest existing ancestor (a library folder may not
    /// exist yet), or `None` if none can be read. Each folder is read once per run.
    fn folder_volume(&mut self, path: &Path) -> Option<u64> {
        let folder = parent(path);
        if let Some(volume) = self.folder_volumes.get(&folder) {
            return *volume;
        }
        let mut ancestors: Vec<PathBuf> = folder
            .ancestors()
            .filter(|ancestor| !ancestor.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .collect();
        if !folder.is_absolute() {
            ancestors.push(PathBuf::from("."));
        }
        let volume = ancestors
            .iter()
            .find(|ancestor| {
                matches!(
                    self.file_system.kind(ancestor),
                    Ok(Some(FileKind::Directory))
                )
            })
            .and_then(|ancestor| self.file_system.identity(ancestor))
            .map(|identity| identity.volume);
        self.folder_volumes.insert(folder, volume);
        volume
    }

    fn hard_link(source: &Path, target: &Path) -> io::Result<()> {
        create_hard_link(source, target)
            .map_err(|error| io::Error::new(error.kind(), format!("Hardlink failed: {error}")))
    }

    /// Links [source] under a temporary name next to [target], then renames it over [target], so the existing file
    /// stays in place if linking fails.
    fn replace_with_hard_link(&self, source: &Path, target: &Path) -> io::Result<()> {
        let temporary = temporary_path(target, TEMPORARY_PREFIX);
        Self::hard_link(source, &temporary)?;
        if let Err(error) = self.file_system.atomic_move(&temporary, target) {
            // As in Kotlin, a failed delete's own error is the one reported.
            self.file_system.delete(&temporary)?;
            return Err(other(format!(
                "Replacing '{}' failed: {error}",
                target.display()
            )));
        }
        Ok(())
    }

    /// Moves the symlink [source] itself to [target], as a rename does with any file. A relative link would then point
    /// somewhere else from the library, so the link is first moved under a temporary name next to [target] and checked
    /// to still lead to [link_target]. If it doesn't, it goes back to [source] and the move fails, leaving a file
    /// already at [target] in place.
    fn move_symbolic_link(
        &self,
        source: &Path,
        link_target: &Path,
        target: &Path,
    ) -> io::Result<()> {
        let temporary = temporary_path(target, MOVED_LINK_PREFIX);
        self.file_system.atomic_move(source, &temporary)?;
        if !is_same_file(&temporary, link_target, self.file_system.as_ref()) {
            return Err(self.move_back(
                &temporary,
                source,
                format!(
                    "'{}' is a symlink to '{}' that won't resolve from the library (a relative link?). Use hardlink \
                     mode, or make the link absolute.",
                    source.display(),
                    link_target.display()
                ),
            ));
        }
        self.file_system
            .atomic_move(&temporary, target)
            .map_err(|error| {
                self.move_back(
                    &temporary,
                    source,
                    format!(
                        "Moving '{}' to '{}' failed: {error}",
                        source.display(),
                        target.display()
                    ),
                )
            })
    }

    /// Moves the symlink at [temporary] back to [source], and returns [message] as the error. If moving it back fails,
    /// the link stays at [temporary], and the error says so. That name is not one
    /// [`Self::delete_leftover_temporary_files`] removes, so the user's link is never lost.
    fn move_back(&self, temporary: &Path, source: &Path, message: String) -> io::Error {
        match self.file_system.atomic_move(temporary, source) {
            Ok(()) => other(message),
            Err(error) => other(format!(
                "Moving the symlink back to '{}' failed ({}), so it is at '{}': move it back by hand. {message}",
                source.display(),
                error.to_string().trim_end_matches('.'),
                temporary.display()
            )),
        }
    }

    /// Deletes temporary files left in [folder] by a run that was killed between creating one and renaming it into
    /// place: a hardlink to a source file, so only that name is removed. Files are organized one at a time and each
    /// operation removes its own temporary file, so any found here are leftovers. A symlink being moved has a name of
    /// its own ([`MOVED_LINK_PREFIX`]) and is never deleted: it is the user's only link to its file. Versions before
    /// 0.6.1 moved it under this name, so a symlink here is never deleted either. Failures are ignored: the file is
    /// tried again on the next run.
    fn delete_leftover_temporary_files(&self, folder: &Path) {
        let Ok(entries) = self.file_system.list(folder) else {
            return;
        };
        for entry in entries
            .iter()
            .filter(|entry| is_temporary_name(&name(entry)))
        {
            // resolve_symbolic_link also fails on a dangling symlink, which is kept too.
            let is_file = !matches!(
                self.file_system.kind(entry),
                Ok(Some(FileKind::Directory)) | Err(_)
            );
            if is_file && matches!(resolve_symbolic_link(entry), Ok(None)) {
                let _ = self.file_system.delete(entry);
            }
        }
    }

    /// Whether [source] and [target] are one file: the same path, or the same file on disk.
    fn is_same_file_on_disk(&self, source: &Path, target: &Path) -> bool {
        let same_path = matches!((fs::canonicalize(source), fs::canonicalize(target)), (Ok(a), Ok(b)) if a == b);
        same_path || is_same_file(source, target, self.file_system.as_ref())
    }
}

impl FileOrganizer for DefaultFileOrganizer {
    fn organize(
        &mut self,
        source: &Path,
        destination_root: &Path,
        media: &LibraryMedia,
        parsed: &ParsedMediaInfo,
        mode: OperationMode,
        is_test_mode: bool,
    ) -> io::Result<OrganizeOutcome> {
        let final_path = join(destination_root, self.relative_path(source, media, parsed)?);

        // A target an earlier file of this run claimed is never replaced: with MOVE that file has no other name. The
        // same file reached again (passed twice, or a hardlink of it) is in place. In test mode the claimant isn't at
        // the target, so it is compared with the source too.
        if let Some(claimant) = self.claimed_targets.get(&final_path).cloned() {
            let same_file = claimant == source
                || self.is_same_file_on_disk(source, &final_path)
                || self.is_same_file_on_disk(source, &claimant);
            return Ok(if same_file {
                OrganizeOutcome::AlreadyInPlace(final_path)
            } else {
                OrganizeOutcome::TakenInThisRun {
                    path: final_path,
                    claimed_by: claimant,
                }
            });
        }

        // Never replace the source itself: when plexify runs over its own library, the target can be the source (or a
        // hardlink to it), and replacing it would lose the only copy. Another file at the target is replaced only with
        // overwrite on. A dangling symlink there is another file too: it is the library's entry for a file whose mount
        // may just be offline.
        let target_exists = self.file_system.kind(&final_path)?.is_some();
        if target_exists {
            if self.is_same_file_on_disk(source, &final_path) {
                self.claimed_targets
                    .insert(final_path.clone(), source.to_path_buf());
                return Ok(OrganizeOutcome::AlreadyInPlace(final_path));
            }
            if !self.overwrite {
                return Ok(OrganizeOutcome::TargetExists(final_path));
            }
        }
        let outcome = if target_exists {
            OrganizeOutcome::Replaced(final_path.clone())
        } else {
            OrganizeOutcome::Organized(final_path.clone())
        };

        // Before test mode returns, so a dry run fails what the real run would, and before any folder is created.
        self.check_same_volume(source, &final_path, mode)?;

        if is_test_mode {
            self.claimed_targets
                .insert(final_path, source.to_path_buf());
            return Ok(outcome);
        }

        let folder = parent(&final_path);
        self.file_system.create_directories(&folder)?;
        if self.cleaned_folders.insert(folder.clone()) {
            self.delete_leftover_temporary_files(&folder);
        }

        match mode {
            // atomic_move replaces an existing target in one step.
            OperationMode::Move => match resolve_symbolic_link(source)? {
                Some(link_target) => self.move_symbolic_link(source, &link_target, &final_path)?,
                None => self.file_system.atomic_move(source, &final_path)?,
            },
            // create_hard_link links the file a symlink points at, never the symlink itself.
            OperationMode::Hardlink => {
                if target_exists {
                    self.replace_with_hard_link(source, &final_path)?;
                } else {
                    Self::hard_link(source, &final_path)?;
                }
            }
        }

        // Claimed only once in place: after a failure, a later file may still take the target.
        self.claimed_targets
            .insert(final_path, source.to_path_buf());
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plexifys_own_temporary_names_are_temporary() {
        assert!(is_temporary_name(".plexify-0a1b2c3d.tmp"));
        assert!(!is_temporary_name(".plexify-0A1B2C3D.tmp"));
        assert!(!is_temporary_name(".plexify-link-0a1b2c3d.tmp"));
        assert!(!is_temporary_name(".plexify-0a1b2c3.tmp"));
        assert!(!is_temporary_name("x.plexify-0a1b2c3d.tmp"));
        assert!(is_temporary_name(&name(&temporary_path(
            Path::new("lib/a.mkv"),
            TEMPORARY_PREFIX
        ))));
    }
}
