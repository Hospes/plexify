//! The organizer on a real file system (Kotlin: `DefaultFileOrganizerTest`, scenario for scenario).

mod files;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use files::{TempRoot, absolute, read, symlink, write};
use plexify::domain::model::{
    CanonicalEpisode, CanonicalMovie, CanonicalShow, Movie, ParsedMediaInfo,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::domain::parser;
use plexify::files::fs::{
    FileIdentity, FileKind, MediaFileSystem, PlatformFileSystem, create_hard_link, is_same_file,
    resolve_symbolic_link,
};
use plexify::files::organizer::{
    DefaultFileOrganizer, FileOrganizer, LibraryMedia, OperationMode, OrganizeOutcome,
};
use plexify::files::path::name;

const MODES: [OperationMode; 2] = [OperationMode::Move, OperationMode::Hardlink];

fn movie() -> LibraryMedia {
    LibraryMedia::Movie(CanonicalMovie {
        title: "Inception".to_string(),
        year: Some(2010),
        imdb_id: None,
        tmdb_id: Some("27205".to_string()),
    })
}

fn parsed() -> ParsedMediaInfo {
    ParsedMediaInfo::Movie(Movie {
        title: "Inception".to_string(),
        year: Some("2010".to_string()),
        ..Movie::default()
    })
}

fn organizer(overwrite: bool) -> DefaultFileOrganizer {
    DefaultFileOrganizer::new(
        NamingStrategy::Jellyfin,
        overwrite,
        Box::new(PlatformFileSystem),
    )
}

fn same(a: &Path, b: &Path) -> bool {
    is_same_file(a, b, &PlatformFileSystem)
}

fn kind(path: &Path) -> Option<FileKind> {
    PlatformFileSystem.kind(path).expect("readable")
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = PlatformFileSystem
        .list(folder)
        .expect("listable")
        .iter()
        .map(|path| name(path))
        .collect();
    names.sort();
    names
}

struct Fixture {
    root: TempRoot,
    library: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let root = TempRoot::new("plexify-organizer-test");
        let library = root.path().join("library");
        Fixture { root, library }
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.root.path().join(relative)
    }

    /// Where the organizer files the test movie, from a dry run against a library that has nothing in it yet.
    fn target_in(&self, library: &Path) -> PathBuf {
        organizer(false)
            .organize(
                &self.at("probe.mkv"),
                library,
                &movie(),
                &parsed(),
                OperationMode::Hardlink,
                true,
            )
            .expect("a dry run")
            .path()
            .to_path_buf()
    }

    fn target(&self) -> PathBuf {
        self.target_in(&self.library)
    }

    fn organize(
        &self,
        source: &Path,
        mode: OperationMode,
        is_test_mode: bool,
        overwrite: bool,
    ) -> OrganizeOutcome {
        organizer(overwrite)
            .organize(
                source,
                &self.library,
                &movie(),
                &parsed(),
                mode,
                is_test_mode,
            )
            .expect("organized")
    }

    /// Organizes [sources] in order with one organizer, as one run of plexify does.
    fn organize_in_one_run(
        &self,
        sources: &[&Path],
        mode: OperationMode,
        test: bool,
        overwrite: bool,
    ) -> Vec<OrganizeOutcome> {
        let mut organizer = organizer(overwrite);
        sources
            .iter()
            .map(|source| {
                organizer
                    .organize(source, &self.library, &movie(), &parsed(), mode, test)
                    .expect("organized")
            })
            .collect()
    }

    /// A directory under the root deep enough that a library path inside it is well past Windows' MAX_PATH.
    fn long_directory(&self, name: &str) -> PathBuf {
        (0..4).fold(self.root.path().to_path_buf(), |path, _| {
            path.join(format!("{name}-{}", "x".repeat(80)))
        })
    }
}

#[test]
fn hardlinks_a_new_file() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
    let outcome = f.organize(&source, OperationMode::Hardlink, false, false);
    assert!(matches!(outcome, OrganizeOutcome::Organized(_)));
    assert_eq!(read(outcome.path()), "movie");
    assert!(same(&source, outcome.path()));
}

#[test]
fn moves_a_new_file() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
    let outcome = f.organize(&source, OperationMode::Move, false, false);
    assert!(matches!(outcome, OrganizeOutcome::Organized(_)));
    assert_eq!(read(outcome.path()), "movie");
    assert!(!source.exists());
}

#[test]
fn keeps_a_file_whose_target_is_its_own_path() {
    for mode in MODES {
        let f = Fixture::new();
        let target = write(&f.target(), "movie");
        let outcome = f.organize(&target, mode, false, false);
        assert_eq!(
            outcome,
            OrganizeOutcome::AlreadyInPlace(target.clone()),
            "mode {mode:?}"
        );
        assert_eq!(read(&target), "movie");
    }
}

#[test]
fn keeps_a_file_whose_target_is_reached_through_a_relative_path() {
    let f = Fixture::new();
    let target = write(&f.target(), "movie");
    let folder = target.parent().expect("a folder");
    let indirect = folder.join("..").join(name(folder)).join(name(&target));
    assert!(matches!(
        f.organize(&indirect, OperationMode::Hardlink, false, false),
        OrganizeOutcome::AlreadyInPlace(_)
    ));
    assert_eq!(read(&target), "movie");
}

#[test]
fn treats_an_existing_hardlink_to_the_source_as_already_in_place() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
    let target = f.target();
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    create_hard_link(&source, &target).unwrap();
    for mode in MODES {
        assert!(
            matches!(
                f.organize(&source, mode, false, false),
                OrganizeOutcome::AlreadyInPlace(_)
            ),
            "mode {mode:?}"
        );
        assert_eq!(read(&source), "movie");
        assert_eq!(read(&target), "movie");
    }
}

#[test]
fn leaves_a_different_file_at_the_target_untouched() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let target = write(&f.target(), "existing copy");
    for mode in MODES {
        assert!(
            matches!(
                f.organize(&source, mode, false, false),
                OrganizeOutcome::TargetExists(_)
            ),
            "mode {mode:?}"
        );
        assert_eq!(read(&source), "new release");
        assert_eq!(read(&target), "existing copy");
    }
}

#[test]
fn reports_a_conflict_in_test_mode_without_touching_files() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let target = write(&f.target(), "existing copy");
    assert!(matches!(
        f.organize(&source, OperationMode::Hardlink, true, false),
        OrganizeOutcome::TargetExists(_)
    ));
    assert_eq!(read(&target), "existing copy");
}

#[test]
fn overwrite_replaces_a_different_file_with_a_hardlink_to_the_source() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let target = write(&f.target(), "existing copy");
    assert!(matches!(
        f.organize(&source, OperationMode::Hardlink, false, true),
        OrganizeOutcome::Replaced(_)
    ));
    assert_eq!(read(&target), "new release");
    assert!(same(&source, &target));
    assert_eq!(names(target.parent().unwrap()), [name(&target)]);
}

#[test]
fn overwrite_replaces_a_different_file_when_moving() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let target = write(&f.target(), "existing copy");
    assert!(matches!(
        f.organize(&source, OperationMode::Move, false, true),
        OrganizeOutcome::Replaced(_)
    ));
    assert_eq!(read(&target), "new release");
    assert!(!source.exists());
}

#[test]
fn overwrite_reports_the_replacement_in_test_mode_without_touching_files() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let target = write(&f.target(), "existing copy");
    assert!(matches!(
        f.organize(&source, OperationMode::Hardlink, true, true),
        OrganizeOutcome::Replaced(_)
    ));
    assert_eq!(read(&target), "existing copy");
}

#[test]
fn overwrite_never_replaces_the_source_itself() {
    let f = Fixture::new();
    let target = write(&f.target(), "movie");
    let source = f.at("Inception.2010.1080p.mkv");
    create_hard_link(&target, &source).unwrap();
    for mode in MODES {
        assert!(
            matches!(
                f.organize(&target, mode, false, true),
                OrganizeOutcome::AlreadyInPlace(_)
            ),
            "own path, {mode:?}"
        );
        assert!(
            matches!(
                f.organize(&source, mode, false, true),
                OrganizeOutcome::AlreadyInPlace(_)
            ),
            "hardlink, {mode:?}"
        );
        assert_eq!(read(&target), "movie");
        assert_eq!(read(&source), "movie");
    }
}

#[test]
fn overwrite_replaces_a_target_whose_path_is_close_to_the_windows_length_limit() {
    // MAX_PATH is 260 including the terminator; a target just under it must stay replaceable, so the temporary link
    // name can't be much longer than the target's own name.
    let f = Fixture::new();
    let probe = f.target().to_string_lossy().chars().count();
    let deep_library = f.root.path().join("x".repeat(255 - probe)).join("library");
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let target = write(&f.target_in(&deep_library), "existing copy");
    assert_eq!(target.to_string_lossy().chars().count(), 256);
    let outcome = organizer(true)
        .organize(
            &source,
            &deep_library,
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            false,
        )
        .unwrap();
    assert!(matches!(outcome, OrganizeOutcome::Replaced(_)));
    assert_eq!(read(&target), "new release");
}

#[test]
fn organizes_between_paths_past_the_windows_length_limit() {
    let f = Fixture::new();
    let library = f.long_directory("library").join("library");
    for mode in MODES {
        let source = write(
            &f.long_directory(&format!("source-{mode:?}"))
                .join("Inception.2010.1080p.mkv"),
            "movie",
        );
        let target = f.target_in(&library);
        assert!(source.to_string_lossy().len() > 300 && target.to_string_lossy().len() > 300);
        let outcome = organizer(false)
            .organize(&source, &library, &movie(), &parsed(), mode, false)
            .unwrap();
        assert!(
            matches!(outcome, OrganizeOutcome::Organized(_)),
            "mode {mode:?}"
        );
        assert_eq!(kind(&target), Some(FileKind::RegularFile), "mode {mode:?}");
        match mode {
            OperationMode::Hardlink => assert!(same(&source, &target)),
            OperationMode::Move => assert_eq!(kind(&source), None),
        }
        let other = write(&f.at("other.mkv"), "other");
        let again = organizer(false)
            .organize(&other, &library, &movie(), &parsed(), mode, false)
            .unwrap();
        assert!(
            matches!(again, OrganizeOutcome::TargetExists(_)),
            "mode {mode:?}"
        );
        fs::remove_dir_all(&library).unwrap();
    }
}

#[test]
fn overwrite_replaces_a_target_past_the_windows_length_limit() {
    let f = Fixture::new();
    let library = f.long_directory("library").join("library");
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let target = write(&f.target_in(&library), "existing copy");
    let outcome = organizer(true)
        .organize(
            &source,
            &library,
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            false,
        )
        .unwrap();
    assert!(matches!(outcome, OrganizeOutcome::Replaced(_)));
    assert!(same(&source, &target));
    assert_eq!(names(target.parent().unwrap()), [name(&target)]);
}

#[test]
fn overwrite_keeps_the_existing_file_when_the_hardlink_fails() {
    // Neither platform can hardlink a directory, so the link step fails after the checks pass.
    let f = Fixture::new();
    let unlinkable = f.at("Inception.2010.1080p.mkv");
    fs::create_dir_all(&unlinkable).unwrap();
    let target = write(&f.target(), "existing copy");
    let error = organizer(true)
        .organize(
            &unlinkable,
            &f.library,
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            false,
        )
        .expect_err("a directory can't be hardlinked");
    assert!(
        error.to_string().starts_with("Hardlink failed: "),
        "{error}"
    );
    assert_eq!(read(&target), "existing copy");
    assert_eq!(names(target.parent().unwrap()), [name(&target)]);
}

#[test]
fn hardlink_failure_carries_the_platform_error() {
    let f = Fixture::new();
    let missing = f.at("Inception.2010.1080p.mkv");
    let error = organizer(false)
        .organize(
            &missing,
            &f.library,
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            false,
        )
        .expect_err("nothing to link");
    // The source is examined first, for a symlink to follow, and that is what fails.
    assert_eq!(
        error.to_string(),
        format!(
            "Hardlink failed: Can't read '{}': {}",
            missing.display(),
            io::Error::from_raw_os_error(2)
        )
    );
}

/// A library folder (not created) on another volume than the temporary folder, or `None` where there is none, and the
/// test is skipped; on CI it fails instead. The Windows runners keep the temporary folder on C: and the project on D:;
/// /dev/shm is a tmpfs on Linux.
fn library_on_another_volume(f: &Fixture) -> Option<PathBuf> {
    let volume = PlatformFileSystem
        .identity(f.root.path())
        .map(|identity| identity.volume);
    let folder = [PathBuf::from("target"), PathBuf::from("/dev/shm")]
        .into_iter()
        .find(|folder| {
            kind(folder) == Some(FileKind::Directory)
                && PlatformFileSystem
                    .identity(folder)
                    .map(|identity| identity.volume)
                    != volume
        });
    let Some(folder) = folder else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no folder on another volume on CI"
        );
        eprintln!("Skipped: no folder on another volume");
        return None;
    };
    Some(folder.join(format!(
        "plexify-organizer-test-{}",
        plexify::files::fs::random_hex()
    )))
}

#[test]
fn test_mode_fails_a_file_for_a_library_on_another_volume_as_the_real_run_does() {
    let f = Fixture::new();
    let Some(other_library) = library_on_another_volume(&f) else {
        return;
    };
    for mode in MODES {
        let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
        let dry_run =
            organizer(false).organize(&source, &other_library, &movie(), &parsed(), mode, true);
        let run =
            organizer(false).organize(&source, &other_library, &movie(), &parsed(), mode, false);
        let run = run.expect_err("organized across volumes").to_string();
        assert_eq!(
            Some(run.clone()),
            dry_run.err().map(|error| error.to_string()),
            "mode {mode:?}"
        );
        assert!(run.contains("another volume"), "{run}");
        assert_eq!(read(&source), "movie");
        assert_eq!(kind(&other_library), None, "created folders in the library");
    }
}

/// The platform's file system, with the identity [identity] gives.
struct Disguised<F: Fn(&Path, FileIdentity) -> FileIdentity> {
    identity: F,
}

impl<F: Fn(&Path, FileIdentity) -> FileIdentity> MediaFileSystem for Disguised<F> {
    fn kind(&self, path: &Path) -> io::Result<Option<FileKind>> {
        PlatformFileSystem.kind(path)
    }
    fn identity(&self, path: &Path) -> Option<FileIdentity> {
        PlatformFileSystem
            .identity(path)
            .map(|identity| (self.identity)(path, identity))
    }
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        PlatformFileSystem.list(directory)
    }
    fn create_directories(&self, path: &Path) -> io::Result<()> {
        PlatformFileSystem.create_directories(path)
    }
    fn atomic_move(&self, source: &Path, destination: &Path) -> io::Result<()> {
        PlatformFileSystem.atomic_move(source, destination)
    }
    fn delete(&self, path: &Path) -> io::Result<()> {
        PlatformFileSystem.delete(path)
    }
}

#[test]
fn a_hardlink_to_another_volume_fails_with_a_hint() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
    let Some(link) = library_on_another_volume(&f) else {
        return;
    };
    let error = create_hard_link(&source, &link).expect_err("linked across volumes");
    assert!(
        error
            .to_string()
            .ends_with(plexify::files::fs::CROSS_VOLUME_HINT),
        "{error}"
    );
}

#[test]
fn the_volume_of_a_relative_library_that_isnt_there_yet_is_the_current_folders() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
    // The current folder reads as another volume than every other one.
    let disguised = Disguised {
        identity: |path: &Path, identity: FileIdentity| FileIdentity {
            volume: u64::from(path == Path::new(".")),
            ..identity
        },
    };
    let error = DefaultFileOrganizer::new(NamingStrategy::Jellyfin, false, Box::new(disguised))
        .organize(
            &source,
            Path::new("plexify-no-such-library"),
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            true,
        )
        .expect_err("organized across volumes");
    assert!(error.to_string().contains("another volume"), "{error}");
}

/// A name in the current folder, whose folder is deleted when dropped.
struct RelativeFolder(PathBuf);

impl RelativeFolder {
    fn new() -> RelativeFolder {
        RelativeFolder(PathBuf::from(format!(
            "plexify-organizer-test-{}",
            plexify::files::fs::random_hex()
        )))
    }
}

impl Drop for RelativeFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn creates_a_library_given_by_a_bare_name_in_the_current_folder() {
    for mode in MODES {
        let (downloads, library) = (RelativeFolder::new(), RelativeFolder::new());
        let source = write(&downloads.0.join("Inception.2010.1080p.mkv"), "movie");
        let outcome = organizer(false)
            .organize(&source, &library.0, &movie(), &parsed(), mode, false)
            .expect("organized");
        assert!(outcome.path().starts_with(&library.0), "{outcome:?}");
        assert_eq!(read(outcome.path()), "movie");
    }
}

#[test]
fn checks_the_volume_of_the_file_a_symlink_points_at_for_a_hardlink_and_of_the_link_for_a_move() {
    let f = Fixture::new();
    let elsewhere = f.at("elsewhere");
    let real = write(&elsewhere.join("Inception.2010.1080p.mkv"), "movie");
    let Some(link) = symlink(&f.at("links").join(name(&real)), &absolute(&real)) else {
        return;
    };
    fs::create_dir_all(&f.library).unwrap();
    // The library and the folder the link points into read as another volume than the link's own folder.
    let organize =
        |mode| {
            let disguised = Disguised {
                identity: |path: &Path, identity: FileIdentity| {
                    let other = path
                        .ancestors()
                        .any(|folder| name(folder) == "library" || name(folder) == "elsewhere");
                    if other {
                        FileIdentity {
                            volume: identity.volume + 1,
                            ..identity
                        }
                    } else {
                        identity
                    }
                },
            };
            DefaultFileOrganizer::new(NamingStrategy::Jellyfin, false, Box::new(disguised))
                .organize(&link, &f.library, &movie(), &parsed(), mode, true)
        };
    assert!(matches!(
        organize(OperationMode::Hardlink),
        Ok(OrganizeOutcome::Organized(_))
    ));
    let moved = organize(OperationMode::Move)
        .expect_err("another volume")
        .to_string();
    assert!(moved.contains("another volume"), "{moved}");
}

#[test]
fn is_same_file_tells_hardlinks_from_copies() {
    let f = Fixture::new();
    let original = write(&f.at("a.mkv"), "same bytes");
    let copy = write(&f.at("b.mkv"), "same bytes");
    let link = f.at("c.mkv");
    create_hard_link(&original, &link).unwrap();
    assert!(same(&original, &original));
    assert!(same(&original, &link));
    assert!(!same(&original, &copy));
    assert!(!same(&original, &f.at("missing.mkv")));
}

#[test]
fn hardlinks_the_file_a_relative_symlink_points_at() {
    let f = Fixture::new();
    let real = write(&f.at("downloads/Inception.2010.1080p.mkv"), "movie");
    let Some(source) = symlink(
        &f.at("links").join(name(&real)),
        &format!("../downloads/{}", name(&real)),
    ) else {
        return;
    };
    let outcome = f.organize(&source, OperationMode::Hardlink, false, false);
    assert!(matches!(outcome, OrganizeOutcome::Organized(_)));
    assert_eq!(read(outcome.path()), "movie");
    assert!(same(&real, outcome.path()));
    assert_eq!(
        resolve_symbolic_link(outcome.path()).unwrap(),
        None,
        "the library got the symlink itself"
    );
    assert!(same(&source, &real), "the source symlink changed");
}

#[test]
fn overwrite_replaces_a_different_file_with_a_hardlink_to_the_file_a_symlink_points_at() {
    let f = Fixture::new();
    let real = write(&f.at("downloads/Inception.2010.1080p.mkv"), "new release");
    let Some(source) = symlink(
        &f.at("links").join(name(&real)),
        &format!("../downloads/{}", name(&real)),
    ) else {
        return;
    };
    let target = write(&f.target(), "existing copy");
    assert!(matches!(
        f.organize(&source, OperationMode::Hardlink, false, true),
        OrganizeOutcome::Replaced(_)
    ));
    assert!(same(&real, &target));
    assert_eq!(
        resolve_symbolic_link(&target).unwrap(),
        None,
        "the library got the symlink itself"
    );
    assert_eq!(names(target.parent().unwrap()), [name(&target)]);
}

#[test]
fn moves_a_symlink_that_still_resolves_from_the_library() {
    let f = Fixture::new();
    let real = write(&f.at("downloads/Inception.2010.1080p.mkv"), "movie");
    let Some(source) = symlink(&f.at("links").join(name(&real)), &absolute(&real)) else {
        return;
    };
    let outcome = f.organize(&source, OperationMode::Move, false, false);
    assert!(matches!(outcome, OrganizeOutcome::Organized(_)));
    assert!(
        resolve_symbolic_link(outcome.path()).unwrap().is_some(),
        "expected the symlink itself in the library"
    );
    assert!(same(&real, outcome.path()));
    assert_eq!(kind(&source), None);
    assert_eq!(read(&real), "movie");
    assert_eq!(
        names(outcome.path().parent().unwrap()),
        [name(outcome.path())]
    );
}

#[test]
fn refuses_to_move_a_relative_symlink_that_would_not_resolve_from_the_library() {
    let f = Fixture::new();
    let real = write(&f.at("downloads/Inception.2010.1080p.mkv"), "movie");
    let Some(source) = symlink(
        &f.at("links").join(name(&real)),
        &format!("../downloads/{}", name(&real)),
    ) else {
        return;
    };
    let target = f.target();
    for overwrite in [false, true] {
        if overwrite {
            write(&target, "existing copy");
        }
        let error = organizer(overwrite)
            .organize(
                &source,
                &f.library,
                &movie(),
                &parsed(),
                OperationMode::Move,
                false,
            )
            .expect_err("a relative link")
            .to_string();
        assert!(error.contains("won't resolve from the library"), "{error}");
        assert!(same(&source, &real), "the source symlink wasn't put back");
        let left = names(target.parent().unwrap());
        if overwrite {
            assert_eq!(read(&target), "existing copy");
            assert_eq!(left, [name(&target)]);
        } else {
            assert!(left.is_empty(), "{left:?}");
        }
    }
}

/// The platform's file system, whose renames onto [failing] fail.
struct FailingMoves {
    failing: Vec<PathBuf>,
}

impl MediaFileSystem for FailingMoves {
    fn kind(&self, path: &Path) -> io::Result<Option<FileKind>> {
        PlatformFileSystem.kind(path)
    }
    fn identity(&self, path: &Path) -> Option<FileIdentity> {
        PlatformFileSystem.identity(path)
    }
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        PlatformFileSystem.list(directory)
    }
    fn create_directories(&self, path: &Path) -> io::Result<()> {
        PlatformFileSystem.create_directories(path)
    }
    fn atomic_move(&self, source: &Path, destination: &Path) -> io::Result<()> {
        if self.failing.iter().any(|path| path == destination) {
            return Err(io::Error::other("Access is denied"));
        }
        PlatformFileSystem.atomic_move(source, destination)
    }
    fn delete(&self, path: &Path) -> io::Result<()> {
        PlatformFileSystem.delete(path)
    }
}

#[test]
fn keeps_a_moved_symlink_and_says_where_it_is_when_moving_it_back_fails() {
    let f = Fixture::new();
    let real = write(&f.at("downloads/Inception.2010.1080p.mkv"), "movie");
    let target = f.target();
    // A relative link fails the check from the library; an absolute one fails the rename onto the target.
    for relative in [true, false] {
        let label = if relative {
            "relative link"
        } else {
            "absolute link"
        };
        let to = if relative {
            format!("../downloads/{}", name(&real))
        } else {
            absolute(&real)
        };
        let Some(link) = symlink(&f.at("links").join(name(&real)), &to) else {
            return;
        };
        // Renaming onto the target fails, and so does renaming the link back, e.g. its folder was made read-only.
        let failing = FailingMoves {
            failing: vec![target.clone(), link.clone()],
        };
        let error = DefaultFileOrganizer::new(NamingStrategy::Jellyfin, false, Box::new(failing))
            .organize(
                &link,
                &f.library,
                &movie(),
                &parsed(),
                OperationMode::Move,
                false,
            )
            .expect_err("both moves fail")
            .to_string();
        let moved = PlatformFileSystem.list(target.parent().unwrap()).unwrap();
        assert_eq!(moved.len(), 1, "{label}");
        assert!(
            error.contains(&format!("'{}'", moved[0].display())),
            "{label}: doesn't say where the link is: {error}"
        );
        let why = if relative {
            "won't resolve from the library".to_string()
        } else {
            format!(
                "Moving '{}' to '{}' failed",
                link.display(),
                target.display()
            )
        };
        assert!(
            error.contains(&why),
            "{label}: the original error is lost: {error}"
        );

        // A later run writing to the same folder leaves the user's symlink alone.
        let other = write(&f.at("Inception.2010.REPACK.1080p.mkv"), "other");
        assert!(
            matches!(
                f.organize(&other, OperationMode::Hardlink, false, false),
                OrganizeOutcome::Organized(_)
            ),
            "{label}"
        );
        assert!(
            kind(&moved[0]).is_some(),
            "{label}: the symlink was deleted"
        );
        fs::remove_dir_all(&f.library).unwrap();
        fs::remove_file(&other).unwrap();
    }
}

#[test]
fn treats_a_symlink_to_the_file_at_the_target_as_already_in_place() {
    let f = Fixture::new();
    let target = write(&f.target(), "movie");
    let Some(source) = symlink(&f.at("links/Inception.2010.1080p.mkv"), &absolute(&target)) else {
        return;
    };
    for mode in MODES {
        assert!(
            matches!(
                f.organize(&source, mode, false, true),
                OrganizeOutcome::AlreadyInPlace(_)
            ),
            "mode {mode:?}"
        );
        assert!(same(&source, &target), "mode {mode:?}");
        assert_eq!(read(&target), "movie");
    }
}

#[test]
fn leaves_a_dangling_symlink_at_the_target_untouched() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
    let Some(target) = symlink(&f.target(), "missing.mkv") else {
        return;
    };
    for mode in MODES {
        for test in [true, false] {
            let label = format!("mode {mode:?}, test mode {test}");
            assert!(
                matches!(
                    f.organize(&source, mode, test, false),
                    OrganizeOutcome::TargetExists(_)
                ),
                "{label}"
            );
            assert_eq!(read(&source), "new release", "{label}");
            assert_eq!(names(target.parent().unwrap()), [name(&target)], "{label}");
            assert!(resolve_symbolic_link(&target).is_err(), "{label}");
        }
    }
}

#[test]
fn overwrite_replaces_a_dangling_symlink_at_the_target() {
    let f = Fixture::new();
    for mode in MODES {
        let source = write(&f.at("Inception.2010.1080p.mkv"), "new release");
        let Some(target) = symlink(&f.target(), "missing.mkv") else {
            return;
        };
        assert!(
            matches!(
                f.organize(&source, mode, true, true),
                OrganizeOutcome::Replaced(_)
            ),
            "test mode, {mode:?}"
        );
        assert!(
            matches!(
                f.organize(&source, mode, false, true),
                OrganizeOutcome::Replaced(_)
            ),
            "mode {mode:?}"
        );
        assert_eq!(read(&target), "new release", "mode {mode:?}");
        assert_eq!(
            resolve_symbolic_link(&target).unwrap(),
            None,
            "mode {mode:?}"
        );
        assert_eq!(
            names(target.parent().unwrap()),
            [name(&target)],
            "mode {mode:?}"
        );
        PlatformFileSystem.delete(&target).unwrap();
    }
}

#[test]
fn removes_temporary_files_left_in_a_folder_before_writing_to_it() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
    let target = f.target();
    let folder = target.parent().unwrap().to_path_buf();
    // What an interrupted overwrite leaves behind: a hardlink to a source under a temporary name.
    fs::create_dir_all(&folder).unwrap();
    create_hard_link(&source, &folder.join(".plexify-0123abcd.tmp")).unwrap();
    let kept: Vec<PathBuf> = [".plexify-notes.tmp", "notes.tmp", ".plexify-0123abcd.mkv"]
        .iter()
        .map(|kept| write(&folder.join(kept), "keep"))
        .collect();

    f.organize(&source, OperationMode::Hardlink, true, false);
    assert_eq!(
        names(&folder).len(),
        kept.len() + 1,
        "test mode touched the folder"
    );

    assert!(matches!(
        f.organize(&source, OperationMode::Hardlink, false, false),
        OrganizeOutcome::Organized(_)
    ));
    let mut expected: Vec<String> = kept
        .iter()
        .chain([&target])
        .map(|path| name(path))
        .collect();
    expected.sort();
    assert_eq!(names(&folder), expected);
}

#[test]
fn removes_temporary_files_from_every_folder_a_run_writes_to() {
    let f = Fixture::new();
    let LibraryMedia::Movie(first) = movie() else {
        panic!("a movie")
    };
    let second = CanonicalMovie {
        title: "Tenet".to_string(),
        tmdb_id: Some("577922".to_string()),
        ..first.clone()
    };
    let mut organizer = organizer(false);
    for (index, media) in [first, second].into_iter().enumerate() {
        let media = LibraryMedia::Movie(media);
        let source = write(&f.at(&format!("{index}.mkv")), "movie");
        let mut organize = |is_test_mode| {
            organizer
                .organize(
                    &source,
                    &f.library,
                    &media,
                    &parsed(),
                    OperationMode::Hardlink,
                    is_test_mode,
                )
                .expect("organized")
        };
        let target = f.library.join(if index == 0 {
            "Inception (2010) [tmdbid-27205]"
        } else {
            "Tenet (2010) [tmdbid-577922]"
        });
        let leftover = write(&target.join(".plexify-0123abcd.tmp"), "movie");
        assert_eq!(organize(false).path().parent(), Some(&*target));
        assert_eq!(kind(&leftover), None, "{}", leftover.display());
    }
}

#[test]
fn keeps_a_symlink_left_under_a_temporary_name_by_an_older_version() {
    let f = Fixture::new();
    let real = write(&f.at("downloads/Inception.2010.1080p.mkv"), "movie");
    let folder = f.target().parent().unwrap().to_path_buf();
    // Before 0.6.1 a symlink being moved was staged under this name, and kept there when moving it back failed.
    let Some(link) = symlink(&folder.join(".plexify-0123abcd.tmp"), &absolute(&real)) else {
        return;
    };
    let dangling =
        symlink(&folder.join(".plexify-4567cdef.tmp"), "missing.mkv").expect("a second symlink");
    let other = write(&f.at("Inception.2010.REPACK.1080p.mkv"), "other");
    assert!(matches!(
        f.organize(&other, OperationMode::Hardlink, false, false),
        OrganizeOutcome::Organized(_)
    ));
    assert_eq!(
        kind(&link),
        Some(FileKind::RegularFile),
        "the symlink was deleted"
    );
    assert_eq!(
        kind(&dangling),
        Some(FileKind::DanglingLink),
        "the dangling symlink was deleted"
    );
}

#[test]
fn skips_a_second_file_for_a_target_claimed_earlier_in_the_run() {
    let f = Fixture::new();
    for mode in MODES {
        for overwrite in [false, true] {
            let label = format!("mode {mode:?}, overwrite {overwrite}");
            let first = write(&f.at("Inception.2010.1080p.mkv"), "first");
            let second = write(&f.at("Inception.2010.REPACK.1080p.mkv"), "second");
            let target = f.target();

            let dry_run = f.organize_in_one_run(&[&first, &second], mode, true, overwrite);
            assert_eq!(kind(&f.library), None, "test mode wrote files, {label}");
            let run = f.organize_in_one_run(&[&first, &second], mode, false, overwrite);

            let expected = vec![
                OrganizeOutcome::Organized(target.clone()),
                OrganizeOutcome::TakenInThisRun {
                    path: target.clone(),
                    claimed_by: first.clone(),
                },
            ];
            assert_eq!(run, expected, "{label}");
            assert_eq!(dry_run, run, "test mode disagrees with a real run, {label}");
            assert_eq!(read(&target), "first", "{label}");
            assert_eq!(read(&second), "second", "{label}");
            fs::remove_dir_all(&f.library).unwrap();
            if mode == OperationMode::Hardlink {
                fs::remove_file(&first).unwrap();
            }
            fs::remove_file(&second).unwrap();
        }
    }
}

#[test]
fn overwrite_keeps_a_file_already_in_place_earlier_in_the_run() {
    let f = Fixture::new();
    for mode in MODES {
        for test in [true, false] {
            let label = format!("mode {mode:?}, test mode {test}");
            let in_place = write(&f.target(), "in library");
            let other = write(&f.at("Inception.2010.REPACK.1080p.mkv"), "other");
            let outcomes = f.organize_in_one_run(&[&in_place, &other], mode, test, true);
            let expected = vec![
                OrganizeOutcome::AlreadyInPlace(in_place.clone()),
                OrganizeOutcome::TakenInThisRun {
                    path: in_place.clone(),
                    claimed_by: in_place.clone(),
                },
            ];
            assert_eq!(outcomes, expected, "{label}");
            assert_eq!(read(&in_place), "in library", "{label}");
            assert_eq!(read(&other), "other", "{label}");
            fs::remove_dir_all(&f.library).unwrap();
            fs::remove_file(&other).unwrap();
        }
    }
}

#[test]
fn treats_the_same_file_reached_twice_in_a_run_as_already_in_place() {
    for mode in MODES {
        for test in [true, false] {
            let f = Fixture::new();
            let label = format!("mode {mode:?}, test mode {test}");
            let source = write(&f.at("downloads/Inception.2010.1080p.mkv"), "movie");
            let twin = f.at("seeding").join(name(&source));
            fs::create_dir_all(twin.parent().unwrap()).unwrap();
            create_hard_link(&source, &twin).unwrap();
            let target = f.target();
            let outcomes = f.organize_in_one_run(&[&source, &source, &twin], mode, test, true);
            let expected = vec![
                OrganizeOutcome::Organized(target.clone()),
                OrganizeOutcome::AlreadyInPlace(target.clone()),
                OrganizeOutcome::AlreadyInPlace(target.clone()),
            ];
            assert_eq!(outcomes, expected, "{label}");
            if !test {
                assert!(same(&twin, &target), "{label}");
            }
        }
    }
}

#[test]
fn a_file_that_failed_to_organize_does_not_claim_its_target() {
    // Neither platform can hardlink a directory, so the link step fails after the checks pass.
    let f = Fixture::new();
    let unlinkable = f.at("Inception.2010.1080p.mkv");
    fs::create_dir_all(&unlinkable).unwrap();
    let source = write(&f.at("Inception.2010.REPACK.1080p.mkv"), "movie");
    let mut organizer = organizer(false);
    assert!(
        organizer
            .organize(
                &unlinkable,
                &f.library,
                &movie(),
                &parsed(),
                OperationMode::Hardlink,
                false
            )
            .is_err()
    );
    let outcome = organizer
        .organize(
            &source,
            &f.library,
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            false,
        )
        .unwrap();
    assert!(matches!(outcome, OrganizeOutcome::Organized(_)));
    assert!(same(&source, outcome.path()));
}

// Windows drops a single trailing dot from every segment of a path, but more than one only from the last, and a
// trailing space only from the last: the folder was created without them while the file's path kept them.
#[test]
fn organizes_into_a_folder_whose_title_ends_in_dots() {
    let f = Fixture::new();
    let source = write(&f.at("What.If.mkv"), "movie");
    let what_if = LibraryMedia::Movie(CanonicalMovie {
        title: "What If...".to_string(),
        year: None,
        imdb_id: None,
        tmdb_id: Some("1".to_string()),
    });
    let parsed = ParsedMediaInfo::Movie(Movie {
        title: "what if".to_string(),
        ..Movie::default()
    });
    let outcome =
        DefaultFileOrganizer::new(NamingStrategy::Plex, false, Box::new(PlatformFileSystem))
            .organize(
                &source,
                &f.library,
                &what_if,
                &parsed,
                OperationMode::Hardlink,
                false,
            )
            .unwrap();
    assert!(matches!(outcome, OrganizeOutcome::Organized(_)));
    assert_eq!(name(outcome.path().parent().unwrap()), "What If");
    assert!(same(&source, outcome.path()));
}

#[test]
fn organizes_into_a_folder_whose_name_would_end_in_a_space() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "movie");
    // Without an IMDb ID, Plex drops its IMDb tag and leaves "Inception (2010) " until it is trimmed.
    let outcome =
        DefaultFileOrganizer::new(NamingStrategy::Plex, false, Box::new(PlatformFileSystem))
            .organize(
                &source,
                &f.library,
                &movie(),
                &parsed(),
                OperationMode::Hardlink,
                false,
            )
            .unwrap();
    assert_eq!(
        outcome,
        OrganizeOutcome::Organized(
            f.library
                .join("Inception (2010)")
                .join("Inception (2010).mkv")
        )
    );
    assert!(same(&source, outcome.path()));
}

#[test]
fn organizes_a_multi_episode_file_whose_titles_make_a_name_over_255_characters() {
    let f = Fixture::new();
    let source = write(&f.at("Show.S01E01-E12.720p.mkv"), "episodes");
    let titles = (1..=12)
        .map(|number| format!("The Rather Long Episode Title Number {number}"))
        .collect::<Vec<_>>()
        .join(" & ");
    let episodes = LibraryMedia::Episode(CanonicalEpisode {
        show: CanonicalShow {
            title: "Show".to_string(),
            year: Some(2020),
            imdb_id: None,
            tmdb_id: Some("3".to_string()),
        },
        season: 1,
        episode: 1,
        title: titles,
        last_episode: Some(12),
    });
    let parsed = ParsedMediaInfo::Episode(plexify::domain::model::Episode {
        show_title: "show".to_string(),
        season: Some(1),
        episode: 1,
        last_episode: Some(12),
        resolution: Some("720p".to_string()),
        ..Default::default()
    });
    let outcome = DefaultFileOrganizer::new(
        NamingStrategy::Jellyfin,
        false,
        Box::new(PlatformFileSystem),
    )
    .organize(
        &source,
        &f.library,
        &episodes,
        &parsed,
        OperationMode::Hardlink,
        false,
    )
    .unwrap();
    assert!(matches!(outcome, OrganizeOutcome::Organized(_)));
    assert!(name(outcome.path()).len() <= 255);
    assert!(same(&source, outcome.path()));
}

#[test]
fn keeps_a_file_whose_own_name_carries_its_release_group() {
    let f = Fixture::new();
    for mode in MODES {
        let source = write(&f.at("Inception.2010.1080p.BluRay.x264-YTS.mkv"), "movie");
        let organized = organizer(false)
            .organize(
                &source,
                &f.library,
                &movie(),
                &parser::parse(&name(&source), None, None),
                mode,
                false,
            )
            .unwrap();
        assert!(
            matches!(organized, OrganizeOutcome::Organized(_)),
            "mode {mode:?}"
        );
        assert_eq!(
            name(organized.path()),
            "Inception (2010) [tmdbid-27205] - [1080p] [BluRay] [YTS].mkv"
        );

        // A re-run over the library reads the group back from the name and finds the file in place.
        let path = organized.path().to_path_buf();
        let rerun = organizer(false)
            .organize(
                &path,
                &f.library,
                &movie(),
                &parser::parse(&name(&path), None, None),
                mode,
                false,
            )
            .unwrap();
        assert!(
            matches!(rerun, OrganizeOutcome::AlreadyInPlace(_)),
            "mode {mode:?}"
        );
        assert_eq!(read(&path), "movie");
        fs::remove_dir_all(&f.library).unwrap();
        let _ = fs::remove_file(&source);
    }
}

/// Fails every move onto [target] and every delete, as when the library is locked.
struct LockedTarget {
    target: PathBuf,
}

impl MediaFileSystem for LockedTarget {
    fn kind(&self, path: &Path) -> io::Result<Option<FileKind>> {
        PlatformFileSystem.kind(path)
    }
    fn identity(&self, path: &Path) -> Option<FileIdentity> {
        PlatformFileSystem.identity(path)
    }
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        PlatformFileSystem.list(directory)
    }
    fn create_directories(&self, path: &Path) -> io::Result<()> {
        PlatformFileSystem.create_directories(path)
    }
    fn atomic_move(&self, source: &Path, destination: &Path) -> io::Result<()> {
        if destination == self.target {
            return Err(io::Error::other("the move is refused"));
        }
        PlatformFileSystem.atomic_move(source, destination)
    }
    fn delete(&self, _path: &Path) -> io::Result<()> {
        Err(io::Error::other("the delete is refused"))
    }
}

#[test]
fn when_replacing_fails_and_its_temporary_file_cant_be_deleted_that_error_is_reported() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "new");
    let target = write(&f.target(), "old");
    let mut organizer = DefaultFileOrganizer::new(
        NamingStrategy::Jellyfin,
        true,
        Box::new(LockedTarget {
            target: target.clone(),
        }),
    );
    let error = organizer
        .organize(
            &source,
            &f.library,
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            false,
        )
        .expect_err("the replace fails");
    // As in Kotlin, the delete's own error replaces "Replacing … failed".
    assert_eq!(error.to_string(), "the delete is refused");
    assert_eq!(read(&target), "old");
}

#[cfg(windows)]
#[test]
fn a_folder_that_cant_be_created_is_named_in_the_error_as_kotlin_names_it() {
    let f = Fixture::new();
    let source = write(&f.at("Inception.2010.1080p.mkv"), "x");
    // A file where the library folder should be.
    write(&f.library, "not a folder");
    let error = organizer(false)
        .organize(
            &source,
            &f.library,
            &movie(),
            &parsed(),
            OperationMode::Hardlink,
            false,
        )
        .expect_err("the library is a file");
    assert_eq!(
        error.to_string(),
        format!(
            "Can't create directory '{}': a file with that name exists",
            f.library.display()
        )
    );
}
