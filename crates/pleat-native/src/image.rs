//! The file that Windows loads a library from. It gives every load of one
//! file the same library, with the same state, so each load after the first
//! needs a file of its own.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// The end of the name of a copy, after `<library>.<process>-<number>`.
const COPY: &str = "pleat-copy";

/// The files that this process has loaded or tried to load.
static USED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// The number of the next copy.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// The file to load the library `file` from, a path without links: itself
/// the first time, and then a new copy that holds `checked`. The copy is
/// beside the file, where the libraries that it needs are too. Nothing
/// unloads a library, so a copy stays until a later process removes it.
///
/// # Errors
///
/// The copy cannot be written, for example in a read-only folder.
pub fn own_file(file: &Path, checked: &[u8]) -> io::Result<PathBuf> {
    let first = USED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .insert(file.to_owned());
    if first {
        remove_old_copies(file);
        return Ok(file.to_owned());
    }
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut name = prefix(file);
    name.push(format!("{}-{number}.{COPY}", std::process::id()));
    let copy = file.with_file_name(name);
    // An earlier process with the same number may have left one.
    std::fs::write(&copy, checked)?;
    Ok(copy)
}

/// `<library>.`, which the names of its copies start with.
fn prefix(file: &Path) -> OsString {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name
}

/// Removes the copies of `file` that other processes left. The system keeps
/// those that one still uses, and a folder that cannot change keeps all.
fn remove_old_copies(file: &Path) {
    let Some(entries) = file.parent().and_then(|folder| folder.read_dir().ok()) else {
        return;
    };
    let prefix = prefix(file);
    for entry in entries.flatten() {
        if process_of(&entry.file_name(), &prefix).is_some_and(|id| id != std::process::id()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The process that made the copy `name`, or `None` if it is not one.
fn process_of(name: &OsStr, prefix: &OsStr) -> Option<u32> {
    let rest = name.to_str()?.strip_prefix(prefix.to_str()?)?;
    let (process, number) = rest
        .strip_suffix(COPY)?
        .strip_suffix('.')?
        .split_once('-')?;
    number.parse::<u64>().ok()?;
    process.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// An empty folder of the test `name`.
    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pleat-image-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        folder
    }

    fn write(file: &Path, bytes: &[u8]) {
        fs::write(file, bytes).unwrap_or_else(|error| panic!("{error}"));
    }

    fn own(file: &Path) -> PathBuf {
        own_file(file, b"checked").unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn each_load_after_the_first_gets_a_new_copy_beside_the_file() {
        let folder = folder("copies");
        let file = folder.join("a.dll");
        write(&file, b"on disk");
        assert_eq!(own(&file), file);
        let copies = [own(&file), own(&file)];
        assert_ne!(copies[0], copies[1]);
        for copy in &copies {
            assert_ne!(*copy, file);
            assert_eq!(copy.parent(), Some(folder.as_path()));
            assert_eq!(fs::read(copy).ok().as_deref(), Some(&b"checked"[..]));
        }
        assert_eq!(fs::read(&file).ok().as_deref(), Some(&b"on disk"[..]));
        // Another library starts with its own file.
        assert_eq!(own(&folder.join("b.dll")), folder.join("b.dll"));
        assert!(copies.iter().all(|copy| copy.exists()));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn the_first_load_removes_only_the_copies_of_other_processes() {
        let folder = folder("old");
        let own_id = std::process::id();
        let other = own_id.wrapping_add(1);
        let old = [
            format!("a.dll.{other}-0.pleat-copy"),
            format!("a.dll.{other}-17.pleat-copy"),
        ];
        let kept = [
            "a.dll".to_owned(),
            "a.dll.minisig".to_owned(),
            "a.dll.pleat-copy".to_owned(),
            "a.dll.x-1.pleat-copy".to_owned(),
            format!("a.dll.{other}-0.pleat-copy.txt"),
            format!("a.dll.{own_id}-0.pleat-copy"),
            format!("b.dll.{other}-0.pleat-copy"),
        ];
        for name in old.iter().chain(&kept) {
            write(&folder.join(name), b"");
        }
        own(&folder.join("a.dll"));
        for name in &old {
            assert!(!folder.join(name).exists(), "{name}");
        }
        for name in &kept {
            assert!(folder.join(name).exists(), "{name}");
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_copy_that_cannot_be_written_is_an_error() {
        let folder = folder("gone");
        let file = folder.join("a.dll");
        assert_eq!(own(&file), file);
        let _ = fs::remove_dir_all(folder);
        assert!(own_file(&file, b"checked").is_err());
    }
}
