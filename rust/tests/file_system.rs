//! Walking folders, links and file kinds on a real file system (Kotlin: `FileSystemUtilsTest`, scenario for scenario).

mod files;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use files::{TempRoot, directory_symlink, symlink, write};
use plexify::files::fs::{
    FileIdentity, FileKind, MediaFileSystem, PlatformFileSystem, is_same_file,
    resolve_symbolic_link,
};
use plexify::files::name_order;
use plexify::files::path::name;
use plexify::files::walk::walk_files;

/// Every file under [root], failing on anything unreadable, with the revisited directories.
fn walk(root: &Path, file_system: &dyn MediaFileSystem) -> (Vec<PathBuf>, Vec<(PathBuf, PathBuf)>) {
    let mut revisited = Vec::new();
    let found = walk_files(
        root,
        file_system,
        &mut |path, original| revisited.push((path.to_path_buf(), original.to_path_buf())),
        &mut |path, error| panic!("unreadable {}: {error}", path.display()),
    );
    (found, revisited)
}

/// A media file path under [root] exactly [length] characters long, in nested folders of at most 100.
fn path_of_length(root: &Path, length: usize) -> PathBuf {
    let file_name = "S01E01.mkv";
    let len = |path: &Path| path.to_string_lossy().chars().count();
    let mut path = root.join(format!("len{length}"));
    while length - len(&path) - 1 > 101 + file_name.len() {
        path = path.join("d".repeat(100));
    }
    let padding = length - len(&path) - 1 - file_name.len();
    path.join(format!("{}{file_name}", "x".repeat(padding)))
}

#[test]
fn walk_finds_files_at_every_path_length() {
    // Windows' MAX_PATH is 260 including the terminator: 259 used to be the longest path found.
    let root = TempRoot::new("plexify-fs-test");
    let lengths = [200, 259, 260, 261, 312, 600];
    let files: Vec<PathBuf> = lengths
        .iter()
        .map(|&length| write(&path_of_length(root.path(), length), ""))
        .collect();
    let (found, _) = walk(root.path(), &PlatformFileSystem);
    assert_eq!(
        found.into_iter().collect::<HashSet<_>>(),
        files.iter().cloned().collect::<HashSet<_>>()
    );
    let written: Vec<usize> = files
        .iter()
        .map(|path| path.to_string_lossy().chars().count())
        .collect();
    assert_eq!(written, lengths);
}

#[test]
fn walk_yields_a_single_file_root() {
    let root = TempRoot::new("plexify-fs-test");
    let file = write(&path_of_length(root.path(), 300), "");
    assert_eq!(walk(&file, &PlatformFileSystem).0, [file]);
}

#[test]
fn walk_reports_a_path_it_cant_read() {
    // No file system accepts a name this long: Linux fails with ENAMETOOLONG, Windows with an invalid-name error.
    let root = TempRoot::new("plexify-fs-test");
    let unreadable = root.path().join("x".repeat(300));
    let mut reported = Vec::new();
    let found = walk_files(
        &unreadable,
        &PlatformFileSystem,
        &mut |_, _| {},
        &mut |path, _| reported.push(path.to_path_buf()),
    );
    assert!(found.is_empty());
    assert_eq!(reported, [unreadable]);
}

#[test]
fn walk_yields_nothing_for_a_missing_root() {
    let root = TempRoot::new("plexify-fs-test");
    assert!(
        walk(&root.path().join("missing"), &PlatformFileSystem)
            .0
            .is_empty()
    );
}

/// [path] with `/` separators on every platform.
fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Folders (by `/`-separated path) listing their entries in the given order; any other path is a file. [aliases] are
/// folder links: each path is the folder it maps to, under another name.
struct ListedFileSystem {
    directories: HashMap<String, Vec<String>>,
    identities: HashMap<String, u64>,
    aliases: HashMap<String, String>,
}

impl ListedFileSystem {
    fn new(directories: &[(&str, &[&str])], aliases: &[(&str, &str)]) -> ListedFileSystem {
        ListedFileSystem {
            directories: directories
                .iter()
                .map(|(folder, entries)| {
                    (
                        folder.to_string(),
                        entries.iter().map(|entry| entry.to_string()).collect(),
                    )
                })
                .collect(),
            identities: directories
                .iter()
                .enumerate()
                .map(|(index, (folder, _))| (folder.to_string(), index as u64))
                .collect(),
            aliases: aliases
                .iter()
                .map(|(alias, folder)| (alias.to_string(), folder.to_string()))
                .collect(),
        }
    }

    fn real(&self, path: &Path) -> String {
        let key = key(path);
        self.aliases.get(&key).cloned().unwrap_or(key)
    }
}

impl MediaFileSystem for ListedFileSystem {
    fn kind(&self, path: &Path) -> io::Result<Option<FileKind>> {
        Ok(Some(if self.directories.contains_key(&self.real(path)) {
            FileKind::Directory
        } else {
            FileKind::RegularFile
        }))
    }
    fn identity(&self, path: &Path) -> Option<FileIdentity> {
        self.identities
            .get(&self.real(path))
            .map(|&file| FileIdentity { volume: 0, file })
    }
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        Ok(self.directories[&self.real(directory)]
            .iter()
            .map(|entry| directory.join(entry))
            .collect())
    }
    fn create_directories(&self, _: &Path) -> io::Result<()> {
        unimplemented!()
    }
    fn atomic_move(&self, _: &Path, _: &Path) -> io::Result<()> {
        unimplemented!()
    }
    fn delete(&self, _: &Path) -> io::Result<()> {
        unimplemented!()
    }
}

#[test]
fn walk_visits_each_directory_in_name_order_whatever_order_it_is_listed_in() {
    // Listed the way FAT32 or ext4 might: write order or hash order, not by name.
    let file_system = ListedFileSystem::new(
        &[
            (
                "show",
                &[
                    "Show.S01E10.mkv",
                    "Season 2",
                    "Show.S01E02.mkv",
                    "extras",
                    "show.S01E01.mkv",
                ],
            ),
            (
                "show/Season 2",
                &["Show.S02E01.mkv", "Show.S02E01.REPACK.mkv"],
            ),
            ("show/extras", &["b.mkv", "A.mkv"]),
        ],
        &[],
    );
    let found: Vec<String> = walk(Path::new("show"), &file_system)
        .0
        .iter()
        .map(|path| key(path))
        .collect();
    assert_eq!(
        found,
        [
            "show/extras/A.mkv",
            "show/extras/b.mkv",
            "show/Season 2/Show.S02E01.mkv",
            "show/Season 2/Show.S02E01.REPACK.mkv",
            "show/show.S01E01.mkv",
            "show/Show.S01E02.mkv",
            "show/Show.S01E10.mkv",
        ]
    );
}

#[test]
fn walk_doesnt_follow_a_directory_link_back_to_an_ancestor() {
    let root = TempRoot::new("plexify-fs-test");
    let movie = write(&root.path().join("movies/Movie.2010.mkv"), "");
    let Some(link) = directory_symlink(&root.path().join("movies/all"), "..") else {
        return;
    };
    let (found, revisited) = walk(root.path(), &PlatformFileSystem);
    assert_eq!(found, [movie]);
    assert_eq!(revisited, [(link, root.path().to_path_buf())]);
}

#[test]
fn walk_walks_a_directory_reached_through_two_links_once() {
    let root = TempRoot::new("plexify-fs-test");
    let movie = write(&root.path().join("outside/Movie.2010.mkv"), "");
    let source = root.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    let (Some(first), Some(second)) = (
        directory_symlink(&source.join("a"), "../outside"),
        directory_symlink(&source.join("b"), "../outside"),
    ) else {
        return;
    };
    let (found, revisited) = walk(&source, &PlatformFileSystem);
    // A link to a folder outside the source (a mount, say) is followed, the first time.
    assert_eq!(found, [first.join(name(&movie))]);
    assert_eq!(revisited, [(second, first)]);
}

#[test]
fn walk_stops_at_a_directory_it_has_already_walked() {
    // Two links back to the root on one level: followed blindly, that is 2^40 paths before the OS gives up.
    let file_system = ListedFileSystem::new(
        &[
            ("dl", &["loop1", "loop2", "movies"]),
            ("dl/movies", &["Movie.2010.mkv"]),
        ],
        &[("dl/loop1", "dl"), ("dl/loop2", "dl")],
    );
    let (found, revisited) = walk(Path::new("dl"), &file_system);
    assert_eq!(
        found.iter().map(|path| key(path)).collect::<Vec<_>>(),
        ["dl/movies/Movie.2010.mkv"]
    );
    let revisited: Vec<String> = revisited
        .iter()
        .map(|(path, original)| format!("{} -> {}", key(path), key(original)))
        .collect();
    assert_eq!(revisited, ["dl/loop1 -> dl", "dl/loop2 -> dl"]);
}

#[test]
fn each_walk_records_its_own_directories() {
    let file_system = ListedFileSystem::new(
        &[
            ("dl", &["loop", "movies"]),
            ("dl/movies", &["Movie.2010.mkv"]),
        ],
        &[("dl/loop", "dl")],
    );
    let first = walk(Path::new("dl"), &file_system);
    let second = walk(Path::new("dl"), &file_system);
    assert_eq!(first, second);
    assert_eq!(first.1.len(), 1);
}

#[test]
fn name_order_ignores_case_and_compares_numbers_by_value() {
    let mut names = vec![
        "Show - 10.mkv",
        "show - 2.mkv",
        "Show - 02.mkv",
        "Show - 1.mkv",
        "Show.mkv",
        "Show - 9B.mkv",
        "Show - 9a.mkv",
    ];
    names.sort_by(|a, b| name_order::compare(a, b));
    // "Show - 02" and "show - 2" are equal but for case and padding, and fall back to plain string order.
    assert_eq!(
        names,
        [
            "Show - 1.mkv",
            "Show - 02.mkv",
            "show - 2.mkv",
            "Show - 9a.mkv",
            "Show - 9B.mkv",
            "Show - 10.mkv",
            "Show.mkv"
        ]
    );
}

#[test]
fn name_order_puts_a_release_before_its_tagged_versions() {
    let mut names = vec![
        "Movie.2010.REPACK.mkv",
        "Movie.2010.mkv",
        "Movie.2010.PROPER.mkv",
    ];
    names.sort_by(|a, b| name_order::compare(a, b));
    assert_eq!(
        names,
        [
            "Movie.2010.mkv",
            "Movie.2010.PROPER.mkv",
            "Movie.2010.REPACK.mkv"
        ]
    );
}

#[test]
fn resolving_a_symlink_follows_a_chain_of_links() {
    let root = TempRoot::new("plexify-fs-test");
    let real = write(&root.path().join("real.mkv"), "");
    let (Some(_), Some(second)) = (
        symlink(&root.path().join("first.mkv"), "real.mkv"),
        symlink(&root.path().join("links/second.mkv"), "../first.mkv"),
    ) else {
        return;
    };
    let resolved = resolve_symbolic_link(&second).unwrap().expect("a link");
    assert_eq!(name(&resolved), name(&real));
    assert!(is_same_file(&real, &resolved, &PlatformFileSystem));
    assert_eq!(resolve_symbolic_link(&real).unwrap(), None);
}

/// NTFS names are 16-bit units, so one may hold half a surrogate pair, which no text can: such a path must come back
/// as it is, or the file it names isn't found.
#[cfg(windows)]
#[test]
fn a_symlink_to_a_path_that_isnt_valid_unicode_is_resolved_and_hardlinked() {
    use std::os::windows::ffi::OsStringExt;

    use plexify::files::fs::create_hard_link;

    let root = TempRoot::new("plexify-fs-test");
    let half_a_pair = std::ffi::OsString::from_wide(&[u16::from(b'x'), 0xd800]);
    let folder = root.path().join(half_a_pair);
    let Some(link) = symlink(&folder.join("link.mkv"), "real.mkv") else {
        return;
    };
    let real = write(&folder.join("real.mkv"), "x");

    let resolved = resolve_symbolic_link(&link).unwrap().expect("a link");
    assert!(is_same_file(&real, &resolved, &PlatformFileSystem));

    let linked = root.path().join("linked.mkv");
    create_hard_link(&link, &linked).expect("linked");
    assert!(is_same_file(&real, &linked, &PlatformFileSystem));
}

#[test]
fn resolving_a_dangling_symlink_fails() {
    let root = TempRoot::new("plexify-fs-test");
    let Some(link) = symlink(&root.path().join("dangling.mkv"), "missing.mkv") else {
        return;
    };
    assert!(resolve_symbolic_link(&link).is_err());
}

#[test]
fn walk_reports_a_dangling_symlink() {
    let root = TempRoot::new("plexify-fs-test");
    let real = write(&root.path().join("real.mkv"), "");
    let Some(dangling) = symlink(&root.path().join("dangling.mkv"), "missing.mkv") else {
        return;
    };
    let mut reported = Vec::new();
    let found = walk_files(
        root.path(),
        &PlatformFileSystem,
        &mut |_, _| {},
        &mut |path, _| reported.push(path.to_path_buf()),
    );
    assert_eq!(found, [real]);
    assert_eq!(reported, [dangling]);
}

#[test]
fn kind_follows_a_symlink_and_tells_a_dangling_one_from_a_missing_path() {
    let root = TempRoot::new("plexify-fs-test");
    write(&root.path().join("real.mkv"), "");
    let (Some(link), Some(dangling)) = (
        symlink(&root.path().join("link.mkv"), "real.mkv"),
        symlink(&root.path().join("dangling.mkv"), "missing.mkv"),
    ) else {
        return;
    };
    assert_eq!(
        PlatformFileSystem.kind(&link).unwrap(),
        Some(FileKind::RegularFile)
    );
    assert_eq!(
        PlatformFileSystem.kind(&dangling).unwrap(),
        Some(FileKind::DanglingLink)
    );
    assert_eq!(
        PlatformFileSystem
            .kind(&root.path().join("missing.mkv"))
            .unwrap(),
        None
    );
}

#[test]
fn kind_reads_a_symlink_into_an_unreachable_network_share_as_dangling() {
    // On Windows a UNC path to a host that can't exist (RFC 2606 `.invalid`); on Linux just a missing path.
    let root = TempRoot::new("plexify-fs-test");
    let Some(link) = symlink(
        &root.path().join("share.mkv"),
        "//plexify-test.invalid/share/movie.mkv",
    ) else {
        return;
    };
    assert_eq!(
        PlatformFileSystem.kind(&link).unwrap(),
        Some(FileKind::DanglingLink)
    );
}

#[test]
fn delete_removes_a_symlink_but_not_its_target() {
    let root = TempRoot::new("plexify-fs-test");
    let real = write(&root.path().join("real.mkv"), "");
    let (Some(link), Some(dangling)) = (
        symlink(&root.path().join("link.mkv"), "real.mkv"),
        symlink(&root.path().join("dangling.mkv"), "missing.mkv"),
    ) else {
        return;
    };
    PlatformFileSystem.delete(&link).unwrap();
    PlatformFileSystem.delete(&dangling).unwrap();
    assert_eq!(PlatformFileSystem.list(root.path()).unwrap(), [real]);
}

// Beyond the Kotlin scenarios: what Kotlin's file code does on each platform, pinned where std would differ.

#[test]
fn listing_and_walking_join_paths_with_the_systems_separator() {
    let root = TempRoot::new("plexify-walk-test");
    write(&root.path().join("Show").join("S01E01.mkv"), "x");
    let base = root.path().to_string_lossy().into_owned();

    let listed: Vec<String> = PlatformFileSystem
        .list(root.path())
        .expect("listable")
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(listed, [format!("{base}{MAIN_SEPARATOR}Show")]);

    let (found, _) = walk(root.path(), &PlatformFileSystem);
    let found: Vec<String> = found
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        found,
        [format!(
            "{base}{MAIN_SEPARATOR}Show{MAIN_SEPARATOR}S01E01.mkv"
        )]
    );
}

#[test]
fn a_failed_move_names_both_paths_and_the_platform_error() {
    let root = TempRoot::new("plexify-move-test");
    let missing = root.path().join("missing.mkv");
    let target = root.path().join("target.mkv");
    let error = PlatformFileSystem
        .atomic_move(&missing, &target)
        .expect_err("nothing to move");
    let cause = io::Error::from_raw_os_error(2).to_string();
    assert_eq!(
        error.to_string(),
        format!(
            "Can't move '{}' to '{}': {cause}",
            missing.display(),
            target.display()
        )
    );
    if cfg!(windows) {
        assert!(cause.ends_with(" (os error 2)"), "{cause}");
    }
}

#[cfg(windows)]
#[test]
fn a_move_doesnt_replace_a_file_another_program_has_open() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    let root = TempRoot::new("plexify-move-test");
    let source = write(&root.path().join("source.mkv"), "new");
    let target = write(&root.path().join("target.mkv"), "old");
    // A player or a torrent client: open, letting others read, write and delete it.
    let open = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(&target)
        .expect("the target opens");

    let error = PlatformFileSystem
        .atomic_move(&source, &target)
        .expect_err("MoveFileExW refuses an open target");
    assert!(error.to_string().ends_with("(os error 5)"), "{error}");
    drop(open);
    assert_eq!(files::read(&target), "old");
    assert_eq!(files::read(&source), "new");
}

#[cfg(windows)]
#[test]
fn delete_fails_on_a_read_only_file_as_kotlin_does() {
    let root = TempRoot::new("plexify-delete-test");
    let file = write(&root.path().join("source.mkv"), "x");
    let mut permissions = std::fs::metadata(&file).expect("readable").permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&file, permissions.clone()).expect("made read-only");

    let error = PlatformFileSystem
        .delete(&file)
        .expect_err("DeleteFileW refuses a read-only file");
    assert_eq!(
        error.to_string(),
        format!(
            "Can't delete '{}': {}",
            file.display(),
            io::Error::from_raw_os_error(5)
        )
    );
    assert!(file.exists());

    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&file, permissions).expect("writable again");
}

#[cfg(windows)]
#[test]
fn a_symlink_wsl_made_reads_as_a_regular_file_as_in_kotlin() {
    let root = TempRoot::new("plexify-kind-test");
    write(&root.path().join("target.mkv"), "x");
    let Some(link) = wsl_symlink(&root.path().join("link.mkv"), "target.mkv") else {
        return;
    };

    assert_eq!(
        PlatformFileSystem.kind(&link).expect("readable"),
        Some(FileKind::RegularFile)
    );
    assert_eq!(resolve_symbolic_link(&link).expect("readable"), None);
    let (found, _) = walk(root.path(), &PlatformFileSystem);
    assert_eq!(found.len(), 2, "{found:?}");
}

/// A symlink as WSL writes one on NTFS: a reparse point with WSL's own tag, which Windows itself doesn't follow.
/// `None` where this system doesn't allow setting it, and the test is skipped; on CI it fails instead.
#[cfg(windows)]
fn wsl_symlink(link: &Path, target: &str) -> Option<PathBuf> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
    // WSL's tag for a symlink, IO_REPARSE_TAG_LX_SYMLINK in the Windows SDK.
    const IO_REPARSE_TAG_LX_SYMLINK: u32 = 0xA000_001D;

    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(link)
        .expect("the link file is created");
    // The reparse data: the tag, the data's length, two reserved bytes, then the data, which for WSL's symlinks is a
    // version (2) and the target in UTF-8.
    let mut data = 2u32.to_le_bytes().to_vec();
    data.extend_from_slice(target.as_bytes());
    let mut buffer = IO_REPARSE_TAG_LX_SYMLINK.to_le_bytes().to_vec();
    buffer.extend_from_slice(&(data.len() as u16).to_le_bytes());
    buffer.extend_from_slice(&[0, 0]);
    buffer.extend_from_slice(&data);
    let mut returned = 0u32;
    // SAFETY: the handle is open for the call, and the input buffer is the size passed.
    let set = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            FSCTL_SET_REPARSE_POINT,
            buffer.as_ptr().cast(),
            buffer.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if set != 0 {
        return Some(link.to_path_buf());
    }
    let error = io::Error::last_os_error();
    assert!(
        std::env::var_os("CI").is_none(),
        "can't make a WSL symlink on CI: {error}"
    );
    eprintln!("Skipped: this system doesn't allow setting a WSL reparse point ({error})");
    None
}
