//! What the file tests share: a temporary folder that is removed afterwards, and helpers to write, read and link files.

#![allow(dead_code)] // each test file uses a part

use std::fs;
use std::path::{Path, PathBuf};

use plexify::files::fs::random_hex;

/// A fresh folder under the system's temporary folder, removed with everything in it when dropped.
pub struct TempRoot(PathBuf);

impl TempRoot {
    pub fn new(prefix: &str) -> TempRoot {
        let path = std::env::temp_dir().join(format!("{prefix}-{}{}", random_hex(), random_hex()));
        fs::create_dir_all(&path).expect("a temporary folder");
        TempRoot(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes [content] to [path], creating its folders.
pub fn write(path: &Path, content: &str) -> PathBuf {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("the folder is created");
    }
    fs::write(path, content).expect("the file is written");
    path.to_path_buf()
}

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("the file is read")
}

/// [path] as an absolute path, without Windows' `\\?\` prefix.
pub fn absolute(path: &Path) -> String {
    let full = fs::canonicalize(path)
        .expect("the path exists")
        .to_string_lossy()
        .into_owned();
    full.strip_prefix(r"\\?\")
        .map(str::to_string)
        .unwrap_or(full)
}

/// A symlink at [link] to the file [target], written as given: a relative [target] (with `/`) is relative to the
/// link's folder. `None` where this system doesn't allow creating symlinks (Windows without Developer Mode or
/// administrator rights), so the test is skipped; on CI it fails instead, as a skip would pass unnoticed there.
pub fn symlink(link: &Path, target: &str) -> Option<PathBuf> {
    make_link(link, target, false)
}

/// A symlink at [link] to the directory [target]; Windows tells a link to a directory from one to a file.
pub fn directory_symlink(link: &Path, target: &str) -> Option<PathBuf> {
    make_link(link, target, true)
}

fn make_link(link: &Path, target: &str, directory: bool) -> Option<PathBuf> {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).expect("the folder is created");
    }
    #[cfg(windows)]
    let made = {
        // Windows resolves a symlink's target with backslashes only.
        let target = target.replace('/', "\\");
        if directory {
            std::os::windows::fs::symlink_dir(&target, link)
        } else {
            std::os::windows::fs::symlink_file(&target, link)
        }
    };
    #[cfg(not(windows))]
    let made = {
        let _ = directory;
        std::os::unix::fs::symlink(target, link)
    };
    match made {
        Ok(()) => Some(link.to_path_buf()),
        Err(error) => {
            assert!(
                std::env::var_os("CI").is_none(),
                "can't create symlink '{}' on CI: {error}",
                link.display()
            );
            eprintln!("Skipped: this system doesn't allow creating symlinks ({error})");
            None
        }
    }
}
