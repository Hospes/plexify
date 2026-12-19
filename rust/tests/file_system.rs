//! Walking folders, links and file kinds on a real file system (Kotlin: `FileSystemUtilsTest`, scenario for scenario).

mod files;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use files::{TempRoot, directory_symlink, symlink, write};
use plexify::files::fs::{
    FileIdentity, FileKind, MediaFileSystem, PlatformFileSystem, is_same_file,
    resolve_symbolic_link,
};
use plexify::files::name_order;
use plexify::files::walk::{name, walk_files};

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
