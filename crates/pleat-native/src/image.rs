//! The file that Windows loads a library from. It gives every load of one
//! file the same library, with the same state, so each load after the first
//! needs a file of its own.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// The end of the name of a copy, after `<library>.<process>-<number>`.
const COPY: &str = "pleat-copy";

/// The files that this process has loaded or tried to load.
static USED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// The number of the next copy.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Whether `file` holds `checked` from here on, and no more. Reads little more
/// than that, whatever is there.
///
/// # Errors
///
/// It cannot be read.
pub fn holds(file: impl Read, checked: &[u8]) -> io::Result<bool> {
    let most = u64::try_from(checked.len()).unwrap_or(u64::MAX);
    let mut found = Vec::new();
    file.take(most.saturating_add(1)).read_to_end(&mut found)?;
    Ok(found == checked)
}

/// The path of `file` without links. A file that is gone has its name in its
/// folder.
///
/// # Errors
///
/// The folder is gone too.
pub fn resolved(file: &Path) -> io::Result<PathBuf> {
    file.canonicalize().or_else(|error| {
        let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else {
            return Err(error);
        };
        Ok(folder.canonicalize()?.join(name))
    })
}

/// The file to load the library `file` from, a path without links: itself
/// the first time, if it still holds `checked`, and else a new copy that does. The copy is
/// beside the file, where the libraries that it needs are too. Nothing
/// unloads a library, so a copy stays until a later process removes it.
///
/// The open file of a new copy comes with it. On Windows nobody can remove or
/// write to the copy before the caller drops that.
///
/// # Errors
///
/// The copy cannot be written, for example in a read-only folder.
pub fn own_file(file: &Path, checked: &[u8]) -> io::Result<(PathBuf, Option<File>)> {
    let first = USED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .insert(file.to_owned());
    if first {
        remove_old_copies(file);
        if File::open(file).is_ok_and(|file| holds(file, checked).unwrap_or(false)) {
            return Ok((file.to_owned(), None));
        }
    }
    loop {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut name = prefix(file);
        name.push(format!("{}-{number}.{COPY}", std::process::id()));
        let copy = file.with_file_name(name);
        let mut new = match create(&copy) {
            // What is there, perhaps a link, is not this one's to write to.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            new => new?,
        };
        if let Err(error) = new.write_all(checked) {
            drop(new);
            let _ = std::fs::remove_file(copy);
            return Err(error);
        }
        return Ok((copy, Some(new)));
    }
}

/// Creates `copy`, which must not exist yet.
fn create(copy: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_SHARE_READ`: no other writer, and no new name or removal.
        const SHARE_READ: u32 = 1;
        options.share_mode(SHARE_READ);
    }
    options.open(copy)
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
        let (file, _) = own_file(file, b"checked").unwrap_or_else(|error| panic!("{error}"));
        file
    }

    #[test]
    fn each_load_after_the_first_gets_a_new_copy_beside_the_file() {
        let folder = folder("copies");
        let file = folder.join("a.dll");
        write(&file, b"checked");
        assert_eq!(own(&file), file);
        write(&file, b"on disk");
        let copies = [own(&file), own(&file)];
        assert_ne!(copies[0], copies[1]);
        for copy in &copies {
            assert_ne!(*copy, file);
            assert_eq!(copy.parent(), Some(folder.as_path()));
            assert_eq!(fs::read(copy).ok().as_deref(), Some(&b"checked"[..]));
        }
        assert_eq!(fs::read(&file).ok().as_deref(), Some(&b"on disk"[..]));
        // Another library starts with its own file.
        write(&folder.join("b.dll"), b"checked");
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
    fn a_copy_never_replaces_what_is_there() {
        let folder = folder("taken");
        let file = folder.join("a.dll");
        own(&file);
        // Other tests may take some of these numbers.
        let next = NEXT.load(Ordering::Relaxed);
        let taken: Vec<_> = (next..next + 50)
            .map(|number| {
                let name = format!("a.dll.{}-{number}.pleat-copy", std::process::id());
                folder.join(name)
            })
            .collect();
        for path in &taken {
            write(path, b"other");
        }
        let copy = own(&file);
        assert!(!taken.contains(&copy));
        assert_eq!(fs::read(copy).ok().as_deref(), Some(&b"checked"[..]));
        for path in &taken {
            assert_eq!(fs::read(path).ok().as_deref(), Some(&b"other"[..]));
        }
        let _ = fs::remove_dir_all(folder);
    }

    /// As another process would, whose first load comes at the same time.
    #[cfg(windows)]
    #[test]
    fn nobody_removes_a_copy_before_it_loads() {
        let folder = folder("held");
        let file = folder.join("a.dll");
        own(&file);
        let (copy, new) = own_file(&file, b"checked").unwrap_or_else(|error| panic!("{error}"));
        assert!(new.is_some());
        assert!(fs::remove_file(&copy).is_err());
        assert!(fs::write(&copy, b"other").is_err());
        let held = crate::library::hold(&copy, new).unwrap_or_else(|error| panic!("{error}"));
        assert!(fs::remove_file(&copy).is_err());
        assert!(OpenOptions::new().write(true).open(&copy).is_err());
        assert_eq!(fs::read(&copy).ok().as_deref(), Some(&b"checked"[..]));
        drop(held);
        assert!(fs::remove_file(&copy).is_ok());
        let _ = fs::remove_dir_all(folder);
    }

    /// A file that never ends, as far as this can tell.
    #[test]
    fn a_comparison_reads_little_more_than_what_was_checked() {
        let mut long = io::repeat(b'a').take(1_000);
        assert!(matches!(holds(&mut long, b"aaa"), Ok(false)));
        assert_eq!(long.limit(), 996);
        assert!(matches!(holds(&b"aaa"[..], b"aaa"), Ok(true)));
        assert!(matches!(holds(&b"aa"[..], b"aaa"), Ok(false)));
        assert!(matches!(holds(&b"aab"[..], b"aaa"), Ok(false)));
    }

    /// It loads what was checked, whatever happened to its file (R-027).
    #[test]
    fn a_library_whose_file_changed_or_went_gets_a_copy() {
        let folder = folder("changed");
        let there = folder.canonicalize().unwrap_or_default();
        let (changed, gone) = (folder.join("a.dll"), folder.join("b.dll"));
        write(&changed, b"on disk");
        for file in [changed, gone] {
            let resolved = resolved(&file).unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(resolved, there.join(file.file_name().unwrap_or_default()));
            let copy = own(&resolved);
            assert_ne!(copy, resolved);
            assert_eq!(copy.parent(), Some(there.as_path()));
            assert_eq!(fs::read(copy).ok().as_deref(), Some(&b"checked"[..]));
        }
        assert!(resolved(&folder.join("none").join("a.dll")).is_err());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_copy_that_cannot_be_written_is_an_error() {
        let folder = folder("gone");
        let file = folder.join("a.dll");
        write(&file, b"checked");
        assert_eq!(own(&file), file);
        let _ = fs::remove_dir_all(folder);
        assert!(own_file(&file, b"checked").is_err());
    }
}
