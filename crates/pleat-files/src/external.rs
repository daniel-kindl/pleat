//! External changes (spec R-011, plan increment 8e): what a document knows
//! of its file, whether the file changed since, and a watcher that reports
//! when it may have.
//!
//! A file counts as changed when its modification time or its size differ
//! from the values at open or at the last save. The watcher only hints: on
//! each hint the file is looked at again, and the same comparison decides.

use std::borrow::Borrow;
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use pleat_strings::files as strings;

/// A file's modification time and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    modified: SystemTime,
    len: u64,
}

impl Stamp {
    fn of(metadata: &fs::Metadata) -> io::Result<Self> {
        Ok(Self {
            modified: metadata.modified()?,
            len: metadata.len(),
        })
    }

    /// The stamp of an open file.
    ///
    /// # Errors
    ///
    /// Fails when the file's metadata cannot be read.
    pub fn of_file(file: &File) -> io::Result<Self> {
        Self::of(&file.metadata()?)
    }

    /// The stamp of the file at `path`, or None when there is none.
    ///
    /// # Errors
    ///
    /// Fails when the path exists but cannot be looked at.
    pub fn at(path: &Path) -> io::Result<Option<Self>> {
        match fs::metadata(path) {
            Ok(metadata) => Self::of(&metadata).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// What a document knows of its file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Known {
    /// The file had this stamp at open or at the last save.
    Present(Stamp),
    /// There was no file: a new document, or one whose file was deleted.
    #[default]
    Absent,
    /// Nothing is known, as for recovered edits: the file may have changed
    /// since they were made.
    Unknown,
}

impl Known {
    /// What is known of `path` now.
    ///
    /// # Errors
    ///
    /// Fails when the path exists but cannot be looked at.
    pub fn at(path: &Path) -> io::Result<Self> {
        Ok(Stamp::at(path)?.map_or(Self::Absent, Self::Present))
    }
}

/// Reads the file at `path` and what is known of it then. The stamp comes
/// from the open file, before and after the read; a file that changed
/// during the read is read again, and after a few tries its state counts
/// as unknown, so the next look sees a change.
///
/// # Errors
///
/// Fails when the file cannot be opened or read.
pub fn read(path: &Path) -> io::Result<(Vec<u8>, Known)> {
    read_at_most(path, u64::MAX)
}

/// The same for a file that is open, from its beginning, whatever is at its
/// path by now.
///
/// # Errors
///
/// Fails when the file cannot be read.
pub fn read_open(file: &File) -> io::Result<(Vec<u8>, Known)> {
    let again = || {
        let mut file = file;
        file.rewind()?;
        Ok(file)
    };
    read_with(again, u64::MAX)
}

/// The same for a file of at most `most` bytes. Reads no more than that,
/// whatever is there.
///
/// # Errors
///
/// Also fails when the file is larger.
pub fn read_at_most(path: &Path, most: u64) -> io::Result<(Vec<u8>, Known)> {
    read_with(|| open_regular(path), most)
}

/// Reads what `open` gives for each try.
fn read_with<F: Borrow<File>>(
    open: impl Fn() -> io::Result<F>,
    most: u64,
) -> io::Result<(Vec<u8>, Known)> {
    let mut bytes = Vec::new();
    for _ in 0..3 {
        let file = open()?;
        let file = file.borrow();
        let before = Stamp::of_file(file)?;
        bytes.clear();
        let read = file
            .take(most.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if u64::try_from(read).is_ok_and(|read| read > most) {
            let reason = strings::more_than(&most);
            return Err(io::Error::new(io::ErrorKind::FileTooLarge, reason));
        }
        if Stamp::of_file(file)? == before {
            return Ok((bytes, Known::Present(before)));
        }
    }
    Ok((bytes, Known::Unknown))
}

/// Whether there is a regular file at `path` that this process may read.
#[must_use]
pub fn opens(path: &Path) -> bool {
    open_regular(path).is_ok()
}

/// Whether the file at `path` is a regular one that holds `bytes`. Reads no
/// more than that, whatever is there now.
#[must_use]
pub fn holds(path: &Path, bytes: &[u8]) -> bool {
    let most = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let read = || {
        let mut found = Vec::new();
        let file = open_regular(path)?;
        file.take(most.saturating_add(1)).read_to_end(&mut found)?;
        io::Result::Ok(found)
    };
    read().is_ok_and(|found| found == bytes)
}

/// The one path of the file at `path`, whatever its spelling and the links
/// to it, to tell whether two paths name one file. What does not exist, the
/// file or folders above it, keeps its name below the canonical path of the
/// nearest folder that does.
#[must_use]
pub fn canonical(path: &Path) -> PathBuf {
    if let Ok(path) = fs::canonicalize(path) {
        return path;
    }
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    // A loop, not a recursion: a path can have tens of thousands of missing
    // folders.
    let mut existing = path.as_path();
    let mut missing = Vec::new();
    while let (Some(folder), Some(name)) = (existing.parent(), existing.file_name()) {
        missing.push(comparable_name(name));
        existing = folder;
        if let Ok(folder) = fs::canonicalize(existing) {
            return joined(folder, missing);
        }
    }
    joined(existing.to_path_buf(), missing)
}

/// `folder` with `names` below it, the innermost first.
fn joined(mut folder: PathBuf, names: Vec<std::ffi::OsString>) -> PathBuf {
    folder.extend(names.into_iter().rev());
    folder
}

/// The name of a missing file in one spelling: Windows takes every case for
/// one file, once it exists.
fn comparable_name(name: &std::ffi::OsStr) -> std::ffi::OsString {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        std::ffi::OsString::from_wide(&folded_units(name.encode_wide()))
    }
    #[cfg(not(windows))]
    name.to_owned()
}

/// A Windows file name in one case, one UTF-16 unit for each, as Windows
/// compares names: without the context or the longer results of a text's
/// case, and with what is not valid Unicode kept. Upper case, then lower
/// case: letters such as U+1F80 have an upper case of one unit for Windows,
/// but of two in std, and only their lower case meets.
///
/// Where two names that differ count as one here, a new file opens as the
/// other one's window. The other way round would give a file two buffers;
/// a test compares all letters with the file system.
#[cfg(any(windows, test))]
fn folded_units(name: impl Iterator<Item = u16>) -> Vec<u16> {
    /// The result of a case mapping, if it is one unit.
    fn one_unit(mut mapped: impl Iterator<Item = char>) -> Option<char> {
        let first = mapped.next()?;
        (mapped.next().is_none() && first.len_utf16() == 1).then_some(first)
    }
    name.map(|unit| {
        let Some(letter) = char::from_u32(u32::from(unit)) else {
            // Half of a pair: those have no case for Windows.
            return unit;
        };
        let upper = one_unit(letter.to_uppercase()).unwrap_or(letter);
        let lower = one_unit(upper.to_lowercase()).unwrap_or(upper);
        u16::try_from(u32::from(lower)).unwrap_or(unit)
    })
    .collect()
}

/// Opens a regular file for reading. A FIFO or a device, such as one put
/// where the file was, must neither block the open nor be read.
fn open_regular(path: &Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(pleat_os::OPEN_WITHOUT_WAITING);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            strings::NOT_A_REGULAR_FILE,
        ));
    }
    Ok(file)
}

/// The file a watch on `path` follows: the target of a link, also of one
/// whose file is missing now, so the watch sees it come back; None when
/// that cannot be known.
#[must_use]
pub fn watched_file(path: &Path) -> Option<PathBuf> {
    if let Ok(resolved) = fs::canonicalize(path) {
        return Some(resolved);
    }
    let link = fs::read_link(path).ok()?;
    let link = match path.parent() {
        Some(folder) if link.is_relative() => folder.join(link),
        _ => link,
    };
    let folder = fs::canonicalize(link.parent()?).ok()?;
    Some(folder.join(link.file_name()?))
}

/// The reason of a checked save that found the file changed on disk.
#[derive(Debug)]
struct ChangedOnDisk;

impl std::fmt::Display for ChangedOnDisk {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(strings::CHANGED_ON_DISK)
    }
}

impl std::error::Error for ChangedOnDisk {}

pub(crate) fn changed_on_disk() -> io::Error {
    io::Error::other(ChangedOnDisk)
}

/// Whether a [`crate::save_checked`] failed because the file changed on
/// disk, and not for another reason.
#[must_use]
pub fn is_changed_on_disk(error: &io::Error) -> bool {
    matches!(error.get_ref(), Some(inner) if inner.is::<ChangedOnDisk>())
}

/// How the file differs from what the document knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// It is as the document knows it.
    None,
    /// It was written, created or replaced by someone else.
    Changed,
    /// It is gone.
    Deleted,
}

/// How the file, with stamp `current` (None: no file), differs from what
/// is `known`.
#[must_use]
pub fn change(known: Known, current: Option<Stamp>) -> Change {
    match (known, current) {
        (Known::Present(known), Some(current)) if known == current => Change::None,
        (Known::Present(_), None) => Change::Deleted,
        (Known::Absent | Known::Unknown, None) => Change::None,
        (_, Some(_)) => Change::Changed,
    }
}

/// Watches files. Their folders are watched, not the files: a save that
/// replaces a file, as Pleat's own and most editors' do, would end a
/// watch on the file itself. Dropping it stops the watch.
pub struct FileWatch {
    _watcher: RecommendedWatcher,
}

impl FileWatch {
    /// Calls `hint` on a thread of the watcher's whenever something may
    /// have happened to the file at `path`. A hint can be wrong; the caller
    /// looks at the file again.
    ///
    /// # Errors
    ///
    /// Fails when the folder cannot be watched.
    pub fn new(path: &Path, hint: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (watch, failed) = Self::of_all(&[path], hint)?;
        failed
            .into_iter()
            .next()
            .map_or(Ok(watch), |(_, error)| Err(error))
    }

    /// [`new`](Self::new) for several files, which need not exist. With it come
    /// the folders that it cannot watch, and why.
    ///
    /// # Errors
    ///
    /// Fails when nothing can be watched.
    pub fn of_all(
        paths: &[impl AsRef<Path>],
        hint: impl Fn() + Send + 'static,
    ) -> io::Result<(Self, Vec<(PathBuf, io::Error)>)> {
        let mut folders: Vec<PathBuf> = Vec::new();
        let mut names: Vec<std::ffi::OsString> = Vec::new();
        let paths = paths.iter().map(AsRef::as_ref);
        // The file a save replaces: the target of a link, with its name as
        // the file system spells it, which events use. The path itself too:
        // a link can be deleted or pointed elsewhere.
        let paths = paths.flat_map(|path| {
            let resolved = watched_file(path).unwrap_or_else(|| path.to_path_buf());
            [resolved, path.to_path_buf()]
        });
        for watched in paths {
            let folder = match watched.parent() {
                Some(folder) if !folder.as_os_str().is_empty() => folder.to_path_buf(),
                _ => PathBuf::from("."),
            };
            if !folders.contains(&folder) {
                folders.push(folder);
            }
            if let Some(name) = watched.file_name()
                && !names.iter().any(|known| known == name)
            {
                names.push(name.to_owned());
            }
        }
        // By default, an open counts too: a caller that reads the file at a hint
        // would get the next one from that.
        let kinds = EventKindMask::CORE | EventKindMask::ACCESS_CLOSE;
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<notify::Event>| {
                let concerns_file = match &event {
                    // An event without paths, or an error such as a lost queue,
                    // may have hidden a change to the file.
                    Ok(event) => {
                        event.paths.is_empty()
                            || event.paths.iter().any(|changed| {
                                changed.file_name().is_some_and(|changed| {
                                    names.iter().any(|name| same_name(changed, name))
                                })
                            })
                    }
                    Err(_) => true,
                };
                if concerns_file {
                    hint();
                }
            },
            Config::default().with_event_kinds(kinds),
        )
        .map_err(io::Error::other)?;
        let mut failed = Vec::new();
        for folder in folders {
            if let Err(error) = watcher.watch(&folder, RecursiveMode::NonRecursive) {
                failed.push((folder, io::Error::other(error)));
            }
        }
        Ok((Self { _watcher: watcher }, failed))
    }
}

/// Whether two file names in one folder name the same file. Windows file
/// names ignore case: an event may spell the name otherwise than the path
/// a file was opened by, while it is missing and cannot be resolved.
fn same_name(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests;
