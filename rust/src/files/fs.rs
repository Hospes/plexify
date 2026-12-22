//! File operations on the user's media paths, the source tree and the library (Kotlin: `FileSystemUtils.kt` and its
//! platform files). `std::fs` handles paths past Windows' MAX_PATH itself; where Kotlin makes a Win32 call whose result
//! `std::fs` would change, the Windows code makes the same call, with a `\\?\` path.

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};

use super::path::join;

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
        platform::kind(path)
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
                    .map(|entry| join(directory, entry.file_name()))
                    .map_err(fail)
            })
            .collect()
    }

    fn create_directories(&self, path: &Path) -> io::Result<()> {
        platform::create_directories(path)
    }

    fn atomic_move(&self, source: &Path, destination: &Path) -> io::Result<()> {
        platform::rename(source, destination)
    }

    fn delete(&self, path: &Path) -> io::Result<()> {
        platform::delete(path)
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

/// A failed move, retold as "Can't move '[source]' to '[destination]': [the platform's message]".
fn move_failure(source: &Path, destination: &Path, error: &io::Error) -> io::Error {
    failure(
        &format!(
            "Can't move '{}' to '{}'",
            source.display(),
            destination.display()
        ),
        error,
    )
}

/// [error] retold as "[context]: [the platform's message]".
pub fn failure(context: &str, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{context}: {}", os_message(error)))
}

/// The platform's description of [error]: glibc's `strerror` text on Linux, whichever C library this build uses, and on
/// Windows the system message with its code ("Access is denied. (error 5)"), whose text alone is localized and hard to
/// look up.
pub fn os_message(error: &io::Error) -> String {
    let Some(code) = error.raw_os_error() else {
        return error.to_string();
    };
    if cfg!(windows) {
        let text = error.to_string();
        let text = text
            .strip_suffix(&format!(" (os error {code})"))
            .unwrap_or(&text);
        format!("{text} (error {code})")
    } else {
        super::glibc_errors::message(code)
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

    use super::{FileIdentity, FileKind, failure, move_failure};

    const ENOENT: i32 = 2;
    const ENOTDIR: i32 = 20;
    const EXDEV: i32 = 18;

    /// `stat`'s failure for a path that isn't there.
    fn is_missing(error: &io::Error) -> bool {
        matches!(error.raw_os_error(), Some(ENOENT | ENOTDIR))
    }

    pub fn kind(path: &Path) -> io::Result<Option<FileKind>> {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => Ok(Some(FileKind::Directory)),
            Ok(metadata) if metadata.is_file() => Ok(Some(FileKind::RegularFile)),
            Ok(_) => Ok(Some(FileKind::Other)),
            // stat follows a symlink, so a link whose target is missing fails the same way as a missing path.
            Err(error) if is_missing(&error) => {
                let is_link =
                    fs::symlink_metadata(path).is_ok_and(|entry| entry.file_type().is_symlink());
                Ok(is_link.then_some(FileKind::DanglingLink))
            }
            Err(error) => Err(failure(&format!("Can't read '{}'", path.display()), &error)),
        }
    }

    /// Kotlin uses kotlinx-io here, whose wording differs (an accepted difference).
    pub fn create_directories(path: &Path) -> io::Result<()> {
        fs::create_dir_all(path).map_err(|error| {
            failure(
                &format!("Can't create directory '{}'", path.display()),
                &error,
            )
        })
    }

    pub fn rename(source: &Path, destination: &Path) -> io::Result<()> {
        fs::rename(source, destination).map_err(|error| move_failure(source, destination, &error))
    }

    /// Deletes the entry itself, as `remove()` does: a link, not what it points at.
    pub fn delete(path: &Path) -> io::Result<()> {
        let fail =
            |error: &io::Error| failure(&format!("Can't delete '{}'", path.display()), error);
        let entry = match fs::symlink_metadata(path) {
            Ok(entry) => entry,
            Err(error) if error.raw_os_error() == Some(ENOENT) => return Ok(()),
            Err(error) => return Err(fail(&error)),
        };
        let removed = if entry.file_type().is_dir() {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        };
        match removed {
            Err(error) if error.raw_os_error() != Some(ENOENT) => Err(fail(&error)),
            _ => Ok(()),
        }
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

    pub fn plain_path(path: PathBuf) -> PathBuf {
        path
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::{OsStr, OsString};
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Component, Path, PathBuf, Prefix};

    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateDirectoryW, DeleteFileW, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FindClose, FindFirstFileW, GetFileAttributesW,
        GetFileInformationByHandle, INVALID_FILE_ATTRIBUTES, MOVEFILE_REPLACE_EXISTING,
        MoveFileExW, RemoveDirectoryW, WIN32_FIND_DATAW,
    };
    use windows_sys::Win32::System::SystemServices::{
        IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK,
    };

    use super::{FileIdentity, FileKind, failure, move_failure};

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

    pub fn is_unreachable(error: &io::Error) -> bool {
        code(error).is_some_and(|code| TARGET_UNREACHABLE.contains(&code))
    }

    pub fn is_cross_volume(error: &io::Error) -> bool {
        code(error) == Some(ERROR_NOT_SAME_DEVICE)
    }

    /// The error of the Win32 call just made, as "[context]: [message] (error N)".
    fn last_error(context: &str) -> io::Error {
        failure(context, &io::Error::last_os_error())
    }

    fn read_error(path: &Path) -> impl Fn(&io::Error) -> io::Error {
        let context = format!("Can't read '{}'", path.display());
        move |error| failure(&context, error)
    }

    /// [path] as an absolute `\\?\` path, ending in a NUL, for the wide Win32 calls. These take such paths past
    /// MAX_PATH (260 characters) without the system-wide LongPathsEnabled setting, but skip all normalization, so the
    /// path is made absolute and normalized (`.`, `..`, `/`) first by `GetFullPathNameW`, which has no length limit.
    fn win32_path(path: &Path) -> io::Result<Vec<u16>> {
        let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
        let verbatim = |prefix: &str| raw.starts_with(&wide(prefix));
        let mut full = if verbatim(r"\\?\") || verbatim(r"\\.\") {
            raw
        } else {
            let absolute = std::path::absolute(path)
                .map_err(|error| failure(&format!("Can't resolve '{}'", path.display()), &error))?;
            let absolute: Vec<u16> = absolute.as_os_str().encode_wide().collect();
            if let Some(share) = absolute.strip_prefix(wide(r"\\").as_slice()) {
                [wide(r"\\?\UNC\").as_slice(), share].concat()
            } else {
                [wide(r"\\?\").as_slice(), &absolute].concat()
            }
        };
        full.push(0);
        Ok(full)
    }

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text).encode_wide().collect()
    }

    /// The attributes of the entry at [path] itself, not following a link, or `None` if there is none.
    fn entry_attributes(path: &Path) -> io::Result<Option<u32>> {
        let win32 = win32_path(path)?;
        // SAFETY: the path is a NUL-terminated wide string that lives through the call.
        let attributes = unsafe { GetFileAttributesW(win32.as_ptr()) };
        if attributes != INVALID_FILE_ATTRIBUTES {
            return Ok(Some(attributes));
        }
        let error = io::Error::last_os_error();
        match code(&error) {
            Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => Ok(None),
            _ => Err(read_error(path)(&error)),
        }
    }

    /// The reparse tag of the entry at [path], without following it, or 0 if it isn't a reparse point.
    fn reparse_tag(path: &Path) -> io::Result<u32> {
        let win32 = win32_path(path)?;
        // SAFETY: the path is a NUL-terminated wide string, and the structure is the one the call writes; the search
        // handle is closed right away.
        let data = unsafe {
            let mut data: WIN32_FIND_DATAW = std::mem::zeroed();
            let handle = FindFirstFileW(win32.as_ptr(), &mut data);
            if handle == INVALID_HANDLE_VALUE {
                return Err(read_error(path)(&io::Error::last_os_error()));
            }
            FindClose(handle);
            data
        };
        Ok(
            if data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                data.dwReserved0
            } else {
                0
            },
        )
    }

    /// Opens [path], following a link, for its information only: no access rights are needed, and backup semantics
    /// also opens directories.
    fn open(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }

    fn information(path: &Path) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        let file = open(path)?;
        // SAFETY: the handle is open for the call, and the structure is the one the call writes.
        unsafe {
            let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            if GetFileInformationByHandle(file.as_raw_handle() as HANDLE, &mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(info)
        }
    }

    pub fn identity(path: &Path) -> Option<FileIdentity> {
        let info = information(path).ok()?;
        Some(FileIdentity {
            volume: u64::from(info.dwVolumeSerialNumber),
            file: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        })
    }

    /// The entry's own attributes, but a symlink's or junction's are its target's, as `stat` follows a link on Linux.
    /// Other reparse points (OneDrive placeholders, deduplicated files, the symlinks WSL makes) are read as they are.
    pub fn kind(path: &Path) -> io::Result<Option<FileKind>> {
        let Some(mut attributes) = entry_attributes(path)? else {
            return Ok(None);
        };
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            && matches!(
                reparse_tag(path)?,
                IO_REPARSE_TAG_SYMLINK | IO_REPARSE_TAG_MOUNT_POINT
            )
        {
            match information(path) {
                Ok(info) => attributes = info.dwFileAttributes,
                Err(error) if is_unreachable(&error) => return Ok(Some(FileKind::DanglingLink)),
                Err(error) => return Err(read_error(path)(&error)),
            }
        }
        Ok(Some(if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            FileKind::Directory
        } else {
            FileKind::RegularFile
        }))
    }

    /// Creates the missing folders from the top down, naming the one that fails, as Kotlin does.
    pub fn create_directories(path: &Path) -> io::Result<()> {
        let context = || format!("Can't create directory '{}'", path.display());
        match kind(path)? {
            Some(FileKind::Directory) => return Ok(()),
            None => {
                if let Some(parent) = crate::files::path::parent(path) {
                    create_directories(&parent)?;
                }
            }
            Some(FileKind::DanglingLink) => {
                return Err(io::Error::other(format!(
                    "{}: it is a broken symlink",
                    context()
                )));
            }
            Some(_) => {
                return Err(io::Error::other(format!(
                    "{}: a file with that name exists",
                    context()
                )));
            }
        }
        let win32 = win32_path(path)?;
        // SAFETY: the path is a NUL-terminated wide string that lives through the call.
        if unsafe { CreateDirectoryW(win32.as_ptr(), std::ptr::null()) } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        // Another process may have created it in the meantime. As in Kotlin, a failure to read it then is the error.
        if code(&error) == Some(ERROR_ALREADY_EXISTS) && kind(path)? == Some(FileKind::Directory) {
            return Ok(());
        }
        Err(failure(&context(), &error))
    }

    /// `MoveFileExW`, which fails on a target another program has open, where `std::fs::rename` would replace it.
    /// A path that can't be made absolute fails with its own error, as in Kotlin.
    pub fn rename(source: &Path, destination: &Path) -> io::Result<()> {
        let source_win32 = win32_path(source)?;
        let destination_win32 = win32_path(destination)?;
        // SAFETY: both paths are NUL-terminated wide strings that live through the call.
        let moved = unsafe {
            MoveFileExW(
                source_win32.as_ptr(),
                destination_win32.as_ptr(),
                MOVEFILE_REPLACE_EXISTING,
            )
        };
        if moved == 0 {
            return Err(move_failure(
                source,
                destination,
                &io::Error::last_os_error(),
            ));
        }
        Ok(())
    }

    /// Deletes the entry itself, a link rather than what it points at: a directory symlink or junction, dangling or
    /// not, is removed as a directory. `DeleteFileW` fails on a read-only file, where `std::fs::remove_file` would
    /// clear the flag and delete it.
    pub fn delete(path: &Path) -> io::Result<()> {
        let Some(attributes) = entry_attributes(path)? else {
            return Ok(());
        };
        let win32 = win32_path(path)?;
        // SAFETY: the path is a NUL-terminated wide string that lives through the call.
        let removed = unsafe {
            if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                RemoveDirectoryW(win32.as_ptr())
            } else {
                DeleteFileW(win32.as_ptr())
            }
        };
        if removed == 0 {
            return Err(last_error(&format!("Can't delete '{}'", path.display())));
        }
        Ok(())
    }

    /// Whether [path] is a symlink itself. Other reparse points (junctions, OneDrive placeholders, deduplicated files)
    /// aren't links to a file.
    pub fn is_symbolic_link(path: &Path) -> io::Result<bool> {
        Ok(reparse_tag(path)? == IO_REPARSE_TAG_SYMLINK)
    }

    /// [path] without the `\\?\` prefix `canonicalize` gives it. The rest stays as it is: a Windows name may hold
    /// half a surrogate pair, which text can't.
    pub fn plain_path(path: PathBuf) -> PathBuf {
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return path;
        };
        let root = match prefix.kind() {
            Prefix::VerbatimDisk(letter) => OsString::from(format!("{}:", char::from(letter))),
            Prefix::VerbatimUNC(server, share) => {
                [OsStr::new(r"\\"), server, OsStr::new(r"\"), share]
                    .into_iter()
                    .collect()
            }
            _ => return path,
        };
        PathBuf::from(root).join(parts.as_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_plain_path_loses_only_the_verbatim_prefix() {
        for (verbatim, plain) in [
            (r"\\?\C:\a\b.mkv", r"C:\a\b.mkv"),
            (r"\\?\C:\", r"C:\"),
            (r"\\?\UNC\nas\media\a\b.mkv", r"\\nas\media\a\b.mkv"),
            (r"C:\a\b.mkv", r"C:\a\b.mkv"),
            (r"\\?\Volume{1}\a.mkv", r"\\?\Volume{1}\a.mkv"),
        ] {
            let path = platform::plain_path(PathBuf::from(verbatim));
            assert_eq!(path.as_os_str(), plain, "{verbatim}");
        }
    }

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
