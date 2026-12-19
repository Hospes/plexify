//! File operations on the user's media paths, the source tree and the library (Kotlin: `FileSystemUtils.kt` and its
//! platform files). `std::fs` handles paths past Windows' MAX_PATH itself.

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};

/// Appended to the platform error when a hardlink fails because source and destination are on different volumes.
pub const CROSS_VOLUME_HINT: &str =
    " (source and destination must be on the same volume/partition)";

/// What a path points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    RegularFile,
    Directory,
    /// Anything else: a device, a pipe, a socket (Linux only; Windows reads them as files).
    Other,
    /// A symbolic link (or, on Windows, a junction) whose target doesn't exist or can't be reached, e.g. one into a
    /// mount that isn't mounted or a network share that is offline. The link itself is still an entry in its folder.
    DanglingLink,
}

/// Which file or directory a path leads to, the same through every hardlink or symlink to it: device and inode on
/// Linux, volume serial number and file index on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    pub volume: u64,
    pub file: u64,
}

/// File operations on media paths. [`PlatformFileSystem`] is the real one; tests may pass their own.
pub trait MediaFileSystem {
    /// What is at [path], following symlinks (and junctions on Windows): [`FileKind::DanglingLink`] for a link whose
    /// target can't be reached, `None` if nothing is at [path]. Fails if [path] can't be examined, e.g. a parent
    /// directory isn't readable.
    fn kind(&self, path: &Path) -> io::Result<Option<FileKind>>;

    /// The identity of what is at [path] (following symlinks), or `None` if [path] can't be examined.
    fn identity(&self, path: &Path) -> Option<FileIdentity>;

    /// The entries of [directory].
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>>;

    /// Creates [path] and any missing parent directories. Does nothing if [path] already is a directory.
    fn create_directories(&self, path: &Path) -> io::Result<()>;

    /// Renames [source] to [destination] in one step, replacing a file already at [destination].
    fn atomic_move(&self, source: &Path, destination: &Path) -> io::Result<()>;

    /// Deletes the file or empty directory at [path], a link itself rather than what it points at. Does nothing if
    /// nothing is there.
    fn delete(&self, path: &Path) -> io::Result<()>;
}

/// The operating system's file system.
pub struct PlatformFileSystem;

impl MediaFileSystem for PlatformFileSystem {
    fn kind(&self, path: &Path) -> io::Result<Option<FileKind>> {
        let error = match fs::metadata(path) {
            Ok(metadata) => return Ok(Some(kind_of(&metadata))),
            Err(error) => error,
        };
        let is_link = fs::symlink_metadata(path).is_ok_and(|entry| entry.file_type().is_symlink());
        if is_link && platform::is_unreachable(&error) {
            return Ok(Some(FileKind::DanglingLink));
        }
        if platform::is_missing(&error) {
            return Ok(None);
        }
        Err(failure(&format!("Can't read '{}'", path.display()), &error))
    }

    fn identity(&self, path: &Path) -> Option<FileIdentity> {
        platform::identity(path)
    }

    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        let fail =
            |error: io::Error| failure(&format!("Can't list '{}'", directory.display()), &error);
        fs::read_dir(directory)
            .map_err(fail)?
            .map(|entry| {
                entry
                    .map(|entry| directory.join(entry.file_name()))
                    .map_err(fail)
            })
            .collect()
    }

    fn create_directories(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path).map_err(|error| {
            failure(
                &format!("Can't create directory '{}'", path.display()),
                &error,
            )
        })
    }

    fn atomic_move(&self, source: &Path, destination: &Path) -> io::Result<()> {
        fs::rename(source, destination).map_err(|error| {
            failure(
                &format!(
                    "Can't move '{}' to '{}'",
                    source.display(),
                    destination.display()
                ),
                &error,
            )
        })
    }

    fn delete(&self, path: &Path) -> io::Result<()> {
        let fail =
            |error: &io::Error| failure(&format!("Can't delete '{}'", path.display()), error);
        let entry = match fs::symlink_metadata(path) {
            Ok(entry) => entry,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(fail(&error)),
        };
        let removed = if platform::is_directory_entry(&entry) {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        };
        match removed {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(fail(&error)),
            _ => Ok(()),
        }
    }
}

fn kind_of(metadata: &fs::Metadata) -> FileKind {
    if metadata.is_dir() {
        FileKind::Directory
    } else if metadata.is_file() || cfg!(windows) {
        FileKind::RegularFile
    } else {
        FileKind::Other
    }
}

/// True when [first] and [second] are the same file on disk: two paths to it, or two hardlinks to the same data (the
/// same [`FileIdentity`]). False if either can't be read.
pub fn is_same_file(first: &Path, second: &Path, file_system: &dyn MediaFileSystem) -> bool {
    let Some(identity) = file_system.identity(first) else {
        return false;
    };
    file_system.identity(second) == Some(identity)
}

/// If [path] is a symbolic link, the absolute path of the file it finally points at, after every link in the chain;
/// `None` if it isn't one. On Windows a junction isn't followed here: only a symlink is a link to a file. Fails if
/// [path] can't be examined, or it is a link that can't be resolved (e.g. dangling).
pub fn resolve_symbolic_link(path: &Path) -> io::Result<Option<PathBuf>> {
    if !platform::is_symbolic_link(path)? {
        return Ok(None);
    }
    let resolved = fs::canonicalize(path).map_err(|error| {
        failure(
            &format!("Can't resolve symlink '{}'", path.display()),
            &error,
        )
    })?;
    Ok(Some(platform::plain_path(resolved)))
}

/// Creates a hard link at [destination] to the data of [source], never replacing an existing [destination]. A
/// symlink [source] is followed: [destination] becomes a hardlink to the file it points at, as a relative link would
/// no longer resolve from another folder. The error is the platform's own description.
pub fn create_hard_link(source: &Path, destination: &Path) -> io::Result<()> {
    let existing = resolve_symbolic_link(source)?.unwrap_or_else(|| source.to_path_buf());
    fs::hard_link(&existing, destination).map_err(|error| {
        let message = os_message(&error);
        let message = if platform::is_cross_volume(&error) {
            message + CROSS_VOLUME_HINT
        } else {
            message
        };
        io::Error::new(error.kind(), message)
    })
}

/// [error] retold as "[context]: [the platform's message]".
pub fn failure(context: &str, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{context}: {}", os_message(error)))
}

/// The platform's description of [error]: `strerror`'s text on Linux, and on Windows the system message with its code
/// ("Access is denied. (error 5)"), whose text alone is localized and hard to look up.
pub fn os_message(error: &io::Error) -> String {
    let Some(code) = error.raw_os_error() else {
        return error.to_string();
    };
    let text = error.to_string();
    let text = text
        .strip_suffix(&format!(" (os error {code})"))
        .unwrap_or(&text)
        .to_string();
    if cfg!(windows) {
        format!("{text} (error {code})")
    } else {
        text
    }
}

/// Eight hex digits at random, for a temporary name.
pub fn random_hex() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u8(0);
    format!("{:08x}", hasher.finish() as u32)
}

#[cfg(not(windows))]
mod platform {
    use std::fs;
    use std::io;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use super::{FileIdentity, failure};

    const ENOENT: i32 = 2;
    const ENOTDIR: i32 = 20;
    const EXDEV: i32 = 18;

    /// `stat`'s failure for a path that isn't there.
    pub fn is_missing(error: &io::Error) -> bool {
        matches!(error.raw_os_error(), Some(ENOENT | ENOTDIR))
    }

    /// A link whose target fails as missing is dangling.
    pub fn is_unreachable(error: &io::Error) -> bool {
        is_missing(error)
    }

    pub fn is_cross_volume(error: &io::Error) -> bool {
        error.raw_os_error() == Some(EXDEV)
    }

    pub fn identity(path: &Path) -> Option<FileIdentity> {
        let metadata = fs::metadata(path).ok()?;
        Some(FileIdentity {
            volume: metadata.dev(),
            file: metadata.ino(),
        })
    }

    pub fn is_symbolic_link(path: &Path) -> io::Result<bool> {
        fs::symlink_metadata(path)
            .map(|entry| entry.file_type().is_symlink())
            .map_err(|error| failure(&format!("Can't read '{}'", path.display()), &error))
    }

    pub fn is_directory_entry(entry: &fs::Metadata) -> bool {
        entry.file_type().is_dir()
    }

    pub fn plain_path(path: PathBuf) -> PathBuf {
        path
    }
}

#[cfg(windows)]
mod platform {
    use std::fs::{self, File, OpenOptions};
    use std::io;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileAttributeTagInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx,
    };
    use windows_sys::Win32::System::SystemServices::IO_REPARSE_TAG_SYMLINK;

    use super::{FileIdentity, failure};

    /// The errors opening a link's target fails with when it can't be reached: it doesn't exist, or it is on a
    /// network share whose host doesn't resolve, is offline or doesn't answer in time. Access denied or a failed logon
    /// aren't among them: the target is there, and the user should see why it can't be read.
    const TARGET_UNREACHABLE: [u32; 18] = [
        ERROR_FILE_NOT_FOUND,
        ERROR_PATH_NOT_FOUND,
        ERROR_BAD_NETPATH,
        ERROR_BAD_NET_NAME,
        ERROR_REM_NOT_LIST,
        ERROR_DEV_NOT_EXIST,
        ERROR_UNEXP_NET_ERR,
        ERROR_NETNAME_DELETED,
        ERROR_SEM_TIMEOUT,
        ERROR_CONNECTION_UNAVAIL,
        ERROR_NO_NET_OR_BAD_PATH,
        ERROR_NO_NETWORK,
        ERROR_CONNECTION_REFUSED,
        ERROR_NETWORK_UNREACHABLE,
        ERROR_HOST_UNREACHABLE,
        ERROR_CONNECTION_ABORTED,
        ERROR_HOST_DOWN,
        ERROR_NOT_CONNECTED,
    ];

    fn code(error: &io::Error) -> Option<u32> {
        error.raw_os_error().map(|code| code as u32)
    }

    pub fn is_missing(error: &io::Error) -> bool {
        matches!(
            code(error),
            Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
        )
    }

    pub fn is_unreachable(error: &io::Error) -> bool {
        code(error).is_some_and(|code| TARGET_UNREACHABLE.contains(&code))
    }

    pub fn is_cross_volume(error: &io::Error) -> bool {
        code(error) == Some(ERROR_NOT_SAME_DEVICE)
    }

    /// Opens [path] for its information only: no access rights are needed, and backup semantics also opens
    /// directories. With [entry], a link itself rather than what it points at.
    fn open(path: &Path, entry: bool) -> io::Result<File> {
        let flags = FILE_FLAG_BACKUP_SEMANTICS
            | if entry {
                FILE_FLAG_OPEN_REPARSE_POINT
            } else {
                0
            };
        OpenOptions::new()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(flags)
            .open(path)
    }

    pub fn identity(path: &Path) -> Option<FileIdentity> {
        let file = open(path, false).ok()?;
        // SAFETY: the handle is open for the call, and the structure is the size the call writes.
        let info = unsafe {
            let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            (GetFileInformationByHandle(file.as_raw_handle() as HANDLE, &mut info) != 0)
                .then_some(info)
        }?;
        Some(FileIdentity {
            volume: u64::from(info.dwVolumeSerialNumber),
            file: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        })
    }

    /// Whether [path] is a symlink itself. Other reparse points (junctions, OneDrive placeholders, deduplicated files)
    /// aren't links to a file.
    pub fn is_symbolic_link(path: &Path) -> io::Result<bool> {
        let read_error =
            |error: &io::Error| failure(&format!("Can't read '{}'", path.display()), error);
        let file = open(path, true).map_err(|error| read_error(&error))?;
        // SAFETY: the handle is open for the call, and the buffer is the size passed.
        let tag = unsafe {
            let mut info: FILE_ATTRIBUTE_TAG_INFO = std::mem::zeroed();
            let read = GetFileInformationByHandleEx(
                file.as_raw_handle() as HANDLE,
                FileAttributeTagInfo,
                (&raw mut info).cast(),
                size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            );
            if read == 0 {
                return Err(read_error(&io::Error::last_os_error()));
            }
            info
        };
        Ok(tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            && tag.ReparseTag == IO_REPARSE_TAG_SYMLINK)
    }

    /// A directory entry, a directory symlink or junction included: those are removed as directories.
    pub fn is_directory_entry(entry: &fs::Metadata) -> bool {
        entry.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0
    }

    /// [path] without the `\\?\` prefix `canonicalize` gives it.
    pub fn plain_path(path: PathBuf) -> PathBuf {
        let text = path.to_string_lossy();
        if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{share}"))
        } else if let Some(local) = text.strip_prefix(r"\\?\") {
            PathBuf::from(local)
        } else {
            path
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_platform_failure_names_its_message_and_on_windows_its_code() {
        let error = io::Error::from_raw_os_error(2);
        let message = failure("Can't read 'x'", &error).to_string();
        assert!(message.starts_with("Can't read 'x': "), "{message}");
        assert!(!message.contains("os error"), "{message}");
        if cfg!(windows) {
            assert!(message.ends_with("(error 2)"), "{message}");
        }
        assert_eq!(random_hex().len(), 8);
    }

    #[cfg(windows)]
    #[test]
    fn a_link_target_behind_an_offline_share_is_unreachable_but_one_denied_to_the_user_is_not() {
        use windows_sys::Win32::Foundation::{
            ERROR_ACCESS_DENIED, ERROR_BAD_NETPATH, ERROR_LOGON_FAILURE, ERROR_SEM_TIMEOUT,
        };
        let unreachable =
            |code: u32| platform::is_unreachable(&io::Error::from_raw_os_error(code as i32));
        assert!(unreachable(ERROR_BAD_NETPATH));
        assert!(unreachable(ERROR_SEM_TIMEOUT));
        assert!(!unreachable(ERROR_ACCESS_DENIED));
        assert!(!unreachable(ERROR_LOGON_FAILURE));
    }
}
