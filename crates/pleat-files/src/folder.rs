//! Reading inside one folder and never outside it (plan increment 13d;
//! `docs/abi/v1.md`, section 11.12): each step of a path goes from the folder
//! before it, and none follows a link, also if something is replaced meanwhile.

use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use linux::{Step, is_same, open_file, open_folder, real_path};
#[cfg(not(any(target_os = "linux", windows)))]
use other::{Step, is_same, open_file, open_folder, real_path};
#[cfg(windows)]
use windows::{Step, is_same, open_file, open_folder, real_path};

/// The most bytes of a [`RelativePath`].
pub const MAX_PATH_LENGTH: usize = 32_768;

/// A folder that stays the one that it was when it was opened.
#[derive(Debug)]
pub struct Folder {
    path: PathBuf,
    root: File,
}

/// A path from a [`Folder`]: its names with `/` between them on each system. The
/// empty one is the folder itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelativePath(String);

/// What an entry of a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A folder.
    Folder,
    /// A link, or what else points to another place.
    Link,
    /// A pipe or a device.
    Other,
}

/// An entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    /// Its name.
    pub name: String,
    /// What it is.
    pub kind: EntryKind,
    /// The bytes of a file, and 0 for all others.
    pub size: u64,
}

/// A part of the entries of a folder, in byte order of their names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// The entries.
    pub entries: Vec<Entry>,
    /// How many names in the whole folder are not valid Unicode.
    pub skipped: usize,
    /// Whether there are entries after these.
    pub more: bool,
}

/// Why something in a folder was not read.
#[derive(Debug)]
pub enum Problem {
    /// The path has a link in it.
    Link,
    /// It is a folder where a file has to be, or the other way round, or a pipe
    /// or a device.
    WrongKind,
    /// The one who asked wants no answer any more.
    Stopped,
    /// The system says no.
    System(io::Error),
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::System(error)
    }
}

impl RelativePath {
    /// Checks `path`. None if it is no such path on this system.
    #[must_use]
    pub fn new(path: &str) -> Option<Self> {
        Self::for_system(path, cfg!(windows))
    }

    fn for_system(path: &str, windows: bool) -> Option<Self> {
        let is_no_name = |name: &str| {
            ["", ".", ".."].contains(&name)
                || name.contains('\0')
                || (windows && is_strange_on_windows(name))
        };
        let is_path = path.is_empty() || !path.split('/').any(is_no_name);
        (is_path && path.len() <= MAX_PATH_LENGTH).then(|| Self(path.to_owned()))
    }

    /// The path of the same entry of the folder at `folder`, as this system
    /// writes it.
    #[must_use]
    pub fn under(&self, folder: &Path) -> PathBuf {
        let names = self.0.split('/').filter(|name| !name.is_empty());
        let mut path = folder.to_path_buf();
        path.extend(names);
        path
    }

    /// The names of the folders, and the last name.
    fn split(&self) -> Option<(impl Iterator<Item = &str>, &str)> {
        let mut names = self.0.split('/');
        let last = names.next_back().filter(|last| !last.is_empty())?;
        Some((names, last))
    }
}

/// Whether Windows would read `name` as something else than the name of an
/// entry: a stream, a part of a path, a device or the name without its end.
fn is_strange_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_lowercase();
    let is_port = |prefix| {
        let number = stem.strip_prefix(prefix);
        number.is_some_and(|number| {
            let mut characters = number.chars();
            let digit = characters.next();
            let is_digit = |c| matches!(c, '0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}');
            digit.is_some_and(is_digit) && characters.next().is_none()
        })
    };
    name.contains(['\\', ':'])
        || name.ends_with(['.', ' '])
        || ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&&*stem)
        || is_port("com")
        || is_port("lpt")
}

impl Folder {
    /// Opens the folder at `path`, which can be a link that the user chose.
    ///
    /// # Errors
    ///
    /// Fails if there is no folder that this user may open.
    pub fn open(path: &Path) -> io::Result<Self> {
        let root = open_folder(path)?;
        let path = path.to_path_buf();
        Ok(Self { path, root })
    }

    /// Where it was when it was opened.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where it is now, without a link on the way. The system says it of the open
    /// folder, so what comes to its path meanwhile changes nothing.
    ///
    /// # Errors
    ///
    /// Fails if the system cannot say it.
    pub fn real_path(&self) -> io::Result<PathBuf> {
        real_path(&self.root)
    }

    /// Whether `other` is the same folder, wherever each of them was opened.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        is_same(&self.root, &other.root).unwrap_or(false)
    }

    /// The first `most` entries after the name `after` of the folder at `path`. If
    /// there are more, it has at least one, which says where to go on.
    /// Asks before each entry whether it `is_stopped`.
    ///
    /// # Errors
    ///
    /// See [`Problem`].
    pub fn list(
        &self,
        path: &RelativePath,
        after: Option<&str>,
        most: usize,
        mut is_stopped: impl FnMut() -> bool,
    ) -> Result<Listing, Problem> {
        let mut folder = Step::begin(self)?;
        if let Some((folders, last)) = path.split() {
            for name in folders.chain([last]) {
                folder = folder.enter(name)?;
            }
        }
        let mut after = after.map(str::to_owned);
        loop {
            let (listing, last) = list_part(&folder, after.as_deref(), most, &mut is_stopped)?;
            if !listing.more || !listing.entries.is_empty() || last.is_none() {
                return Ok(listing);
            }
            // All of this part is gone by now.
            after = last;
        }
    }

    /// Opens the regular file at `path` for reading, without waiting for a pipe.
    ///
    /// # Errors
    ///
    /// See [`Problem`].
    pub fn open_file(&self, path: &RelativePath) -> Result<File, Problem> {
        let Some((folders, name)) = path.split() else {
            return Err(Problem::WrongKind);
        };
        let mut folder = Step::begin(self)?;
        for name in folders {
            folder = folder.enter(name)?;
        }
        open_file(&folder, name)
    }
}

/// One part of the entries of a folder, and the last name in it, also if that one is
/// gone.
fn list_part(
    folder: &Step,
    after: Option<&str>,
    most: usize,
    mut is_stopped: impl FnMut() -> bool,
) -> Result<(Listing, Option<String>), Problem> {
    let mut listing = Listing::default();
    // The greatest name first, so the ones that are too many go.
    let mut first = BinaryHeap::new();
    for entry in std::fs::read_dir(folder.path())? {
        if is_stopped() {
            return Err(Problem::Stopped);
        }
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            listing.skipped += 1;
            continue;
        };
        if after.is_some_and(|after| *name <= *after) {
            continue;
        }
        first.push(name);
        if first.len() > most {
            first.pop();
            listing.more = true;
        }
    }
    let last = first.peek().cloned();
    for name in first.into_sorted_vec() {
        if is_stopped() {
            return Err(Problem::Stopped);
        }
        // It can be gone by now.
        let Ok(metadata) = std::fs::symlink_metadata(folder.path().join(&name)) else {
            continue;
        };
        let kind = kind_of(&metadata);
        let size = if kind == EntryKind::File {
            metadata.len()
        } else {
            0
        };
        listing.entries.push(Entry { name, kind, size });
    }
    Ok((listing, last))
}

/// The part of `file` from `offset` on, at most `length` bytes. Before each 64 KiB
/// it asks with their number whether it `is_stopped`.
///
/// # Errors
///
/// See [`Problem`].
pub fn read_part(
    file: &mut File,
    offset: u64,
    length: usize,
    mut is_stopped: impl FnMut(usize) -> bool,
) -> Result<Vec<u8>, Problem> {
    const PART: usize = 64 * 1024;
    let left = file.metadata()?.len().saturating_sub(offset);
    let length = length.min(usize::try_from(left).unwrap_or(usize::MAX));
    let mut found = Vec::new();
    if length > 0 {
        file.seek(SeekFrom::Start(offset))?;
    }
    while found.len() < length {
        let next = PART.min(length - found.len());
        if is_stopped(next) {
            return Err(Problem::Stopped);
        }
        let read = file.by_ref().take(next as u64).read_to_end(&mut found)?;
        if read < next {
            // It got shorter meanwhile.
            break;
        }
    }
    Ok(found)
}

fn kind_of(metadata: &std::fs::Metadata) -> EntryKind {
    let kind = metadata.file_type();
    // Also a junction of Windows.
    if kind.is_symlink() {
        EntryKind::Link
    } else if kind.is_dir() {
        EntryKind::Folder
    } else if kind.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

/// Checks that what was opened is a file or a folder, as `expected`.
fn check(file: &File, expected: EntryKind) -> Result<(), Problem> {
    match kind_of(&file.metadata()?) {
        kind if kind == expected => Ok(()),
        EntryKind::Link => Err(Problem::Link),
        _ => Err(Problem::WrongKind),
    }
}

/// A folder is reached through the number of its handle, which the system keeps
/// for this process in `/proc/self/fd`: a name after it is looked up in that
/// folder, wherever it is now.
#[cfg(target_os = "linux")]
mod linux {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};

    use super::{EntryKind, Folder, Problem, check};

    /// A folder on the way.
    pub struct Step {
        /// None for the first one.
        handle: Option<File>,
        path: PathBuf,
    }

    pub fn open_folder(path: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        options.custom_flags(pleat_os::OPEN_FOLDER_AS_PLACE);
        options.open(path)
    }

    pub fn is_same(one: &File, other: &File) -> io::Result<bool> {
        let id = |file: &File| file.metadata().map(|m| (m.dev(), m.ino()));
        Ok(id(one)? == id(other)?)
    }

    pub fn real_path(folder: &File) -> io::Result<PathBuf> {
        let path = std::fs::read_link(path_of(folder))?;
        // A deleted folder has " (deleted)" at the end of its path, which can be the
        // name of another one. One that is not absolute is not in the tree of files
        // that this process sees.
        if path.is_absolute() && folder.metadata()?.nlink() > 0 {
            Ok(path)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn path_of(folder: &File) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()))
    }

    impl Step {
        #[expect(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
        pub fn begin(folder: &Folder) -> io::Result<Self> {
            Ok(Self {
                handle: None,
                path: path_of(&folder.root),
            })
        }

        pub fn path(&self) -> &Path {
            &self.path
        }

        pub fn enter(self, name: &str) -> Result<Self, Problem> {
            let mut options = OpenOptions::new();
            options.read(true);
            // The link itself, or whatever else is there.
            options.custom_flags(pleat_os::OPEN_PLACE_WITHOUT_LINK);
            let handle = options.open(self.path.join(name))?;
            check(&handle, EntryKind::Folder)?;
            let path = path_of(&handle);
            // Only now: the path before it needs the handle before it.
            drop(self.handle);
            let handle = Some(handle);
            Ok(Self { handle, path })
        }
    }

    pub fn open_file(folder: &Step, name: &str) -> Result<File, Problem> {
        let path = folder.path.join(name);
        let mut options = OpenOptions::new();
        options.read(true);
        options.custom_flags(pleat_os::OPEN_WITHOUT_WAITING | pleat_os::OPEN_WITHOUT_LINK);
        match options.open(&path) {
            Ok(file) => check(&file, EntryKind::File).map(|()| file),
            Err(error) => {
                let is_link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink());
                Err(if is_link {
                    Problem::Link
                } else {
                    Problem::System(error)
                })
            }
        }
    }
}

/// While the handle of a folder is open that does not share a deletion, nobody
/// can rename or replace this folder or one that it lies in. So a path by names
/// stays right while each folder on it has such a handle.
#[cfg(windows)]
mod windows {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    use super::{EntryKind, Folder, Problem, check};

    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_ALL: u32 = 7;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    /// A folder on the way, with the handles of all before it.
    pub struct Step {
        handles: Vec<File>,
        path: PathBuf,
    }

    /// Does not keep the user from renaming or deleting the folder.
    pub fn open_folder(path: &Path) -> io::Result<File> {
        let folder = options(FILE_SHARE_ALL, 0).open(path)?;
        if folder.metadata()?.is_dir() {
            Ok(folder)
        } else {
            Err(io::ErrorKind::NotADirectory.into())
        }
    }

    pub fn is_same(one: &File, other: &File) -> io::Result<bool> {
        Ok(pleat_os::file_id(one)? == pleat_os::file_id(other)?)
    }

    pub fn real_path(folder: &File) -> io::Result<PathBuf> {
        pleat_os::path_of(folder)
    }

    fn options(share: u32, flags: u32) -> OpenOptions {
        let mut options = OpenOptions::new();
        options.read(true).share_mode(share);
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | flags);
        options
    }

    impl Step {
        pub fn begin(folder: &Folder) -> io::Result<Self> {
            // The folder can be a link: its target cannot move now either.
            let path = std::fs::canonicalize(&folder.path)?;
            let handle = options(FILE_SHARE_READ, FILE_FLAG_OPEN_REPARSE_POINT).open(&path)?;
            if !is_same(&handle, &folder.root)? {
                // Another folder has this name now.
                return Err(io::ErrorKind::NotFound.into());
            }
            let handles = vec![handle];
            Ok(Self { handles, path })
        }

        pub fn path(&self) -> &Path {
            &self.path
        }

        pub fn enter(mut self, name: &str) -> Result<Self, Problem> {
            self.path.push(name);
            let options = options(FILE_SHARE_READ, FILE_FLAG_OPEN_REPARSE_POINT);
            let handle = options.open(&self.path)?;
            check(&handle, EntryKind::Folder)?;
            self.handles.push(handle);
            Ok(self)
        }
    }

    pub fn open_file(folder: &Step, name: &str) -> Result<File, Problem> {
        let path = folder.path.join(name);
        let file = options(FILE_SHARE_ALL, FILE_FLAG_OPEN_REPARSE_POINT).open(&path)?;
        check(&file, EntryKind::File)?;
        // A file in the cloud has its content only without that flag.
        let whole = options(FILE_SHARE_ALL, 0).open(&path)?;
        if is_same(&whole, &file)? {
            Ok(whole)
        } else {
            Err(Problem::Link)
        }
    }
}

/// Pleat is not built for another system yet: nothing there can be read.
#[cfg(not(any(target_os = "linux", windows)))]
mod other {
    use std::fs::File;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::{Folder, Problem};

    pub struct Step;

    pub fn open_folder(_: &Path) -> io::Result<File> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn is_same(_: &File, _: &File) -> io::Result<bool> {
        Ok(false)
    }

    pub fn real_path(_: &File) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    impl Step {
        pub fn begin(_: &Folder) -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub fn path(&self) -> &Path {
            Path::new("")
        }

        pub fn enter(self, _: &str) -> Result<Self, Problem> {
            Ok(self)
        }
    }

    pub fn open_file(_: &Step, _: &str) -> Result<File, Problem> {
        Err(Problem::System(io::ErrorKind::Unsupported.into()))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::io::{ErrorKind, Read};
    use std::path::PathBuf;

    use super::*;

    /// A new folder, which is gone at the end.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let name = format!("pleat-folder-{name}-{}", std::process::id());
            let place = Self(std::env::temp_dir().join(name));
            place.add_folder("in");
            place
        }

        fn add_folder(&self, path: &str) {
            let made = fs::create_dir_all(self.0.join(path));
            made.unwrap_or_else(|error| panic!("{path}: {error}"));
        }

        fn add(&self, path: &str, text: &str) {
            let written = fs::write(self.0.join(path), text);
            written.unwrap_or_else(|error| panic!("{path}: {error}"));
        }

        fn open(&self) -> Folder {
            Folder::open(&self.0.join("in")).unwrap_or_else(|error| panic!("{error}"))
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn path(path: &str) -> RelativePath {
        RelativePath::new(path).unwrap_or_else(|| panic!("{path:?}"))
    }

    fn list(folder: &Folder, at: &str) -> Result<Listing, Problem> {
        folder.list(&path(at), None, 100, || false)
    }

    fn names(listing: Result<Listing, Problem>) -> Vec<String> {
        let listing = listing.unwrap_or_else(|problem| panic!("{problem:?}"));
        let entries = listing.entries.into_iter();
        entries.map(|entry| entry.name).collect()
    }

    fn read(folder: &Folder, at: &str) -> Result<String, Problem> {
        let mut text = String::new();
        folder.open_file(&path(at))?.read_to_string(&mut text)?;
        Ok(text)
    }

    fn is_missing<T>(result: &Result<T, Problem>) -> bool {
        matches!(result, Err(Problem::System(error)) if error.kind() == ErrorKind::NotFound)
    }

    #[test]
    fn a_file_that_is_open_stays_the_one_that_it_was() {
        let place = Place::new("same");
        place.add("in/a", "old");
        let folder = place.open();
        let at = path("a").under(folder.path());
        assert_eq!(at, place.0.join("in").join("a"));
        assert_eq!(path("").under(folder.path()), folder.path());
        let file = folder.open_file(&path("a"));
        let file = file.unwrap_or_else(|problem| panic!("{problem:?}"));
        let read = || {
            let read = crate::external::read_open(&file);
            read.unwrap_or_else(|error| panic!("{error}"))
        };
        let first = read();
        assert_eq!(first.0, b"old");
        assert!(matches!(first.1, crate::external::Known::Present(_)));
        place.add("new", "other");
        if let Err(error) = fs::rename(place.0.join("new"), &at) {
            if cfg!(windows) {
                // It can refuse that while the file is open.
                return;
            }
            panic!("{error}");
        }
        assert_eq!(read().0, b"old");
    }

    #[test]
    fn a_folder_says_where_it_is() -> io::Result<()> {
        let place = Place::new("place");
        let folder = place.open();
        assert_eq!(folder.real_path()?, place.0.join("in").canonicalize()?);
        Ok(())
    }

    /// Not where its path leads now.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_says_its_own_place_when_a_link_takes_its_path() -> io::Result<()> {
        let place = Place::new("swap");
        place.add_folder("other");
        let folder = place.open();
        let at = place.0.canonicalize()?;
        fs::rename(place.0.join("in"), place.0.join("old"))?;
        std::os::unix::fs::symlink(at.join("other"), place.0.join("in"))?;
        assert_eq!(folder.real_path()?, at.join("old"));
        assert_eq!(place.open().real_path()?, at.join("other"));
        Ok(())
    }

    /// Linux gives the path of a deleted folder an end that a name can have too.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_deleted_folder_has_no_place() -> io::Result<()> {
        let place = Place::new("deleted");
        place.add_folder("in (deleted)");
        let folder = place.open();
        fs::remove_dir(place.0.join("in"))?;
        let real = folder.real_path().map_err(|error| error.kind());
        assert_eq!(real, Err(ErrorKind::NotFound));
        Ok(())
    }

    #[test]
    fn a_path_has_only_names() {
        for good in ["", "a", "a/b c/\u{e9}.txt", "...", "..a"] {
            assert!(RelativePath::for_system(good, false).is_some(), "{good}");
            assert!(good == "..." || RelativePath::for_system(good, true).is_some());
        }
        for bad in [
            "/", "/a", "a/", "a//b", ".", "a/.", "..", "../a", "a/../b", "a\0",
        ] {
            assert!(RelativePath::for_system(bad, false).is_none(), "{bad:?}");
            assert!(RelativePath::for_system(bad, true).is_none(), "{bad:?}");
        }
        let long = "a".repeat(MAX_PATH_LENGTH);
        assert!(RelativePath::for_system(&long, false).is_some());
        assert!(RelativePath::for_system(&(long + "a"), false).is_none());
    }

    #[test]
    fn a_name_means_the_same_on_windows() {
        for bad in [
            "a\\b",
            "C:",
            "a:b",
            "a.",
            "a ",
            "con",
            "a/NUL",
            "nul.txt",
            "Aux .c",
            "com1",
            "LPT9.a",
            "com\u{b9}",
            "CONIN$",
        ] {
            assert!(RelativePath::for_system(bad, true).is_none(), "{bad:?}");
            assert!(RelativePath::for_system(bad, false).is_some(), "{bad:?}");
        }
        for good in ["cons", "com", "com12", "coma", "a.con", ".a", "lpt"] {
            assert!(RelativePath::for_system(good, true).is_some(), "{good:?}");
        }
    }

    #[test]
    fn the_entries_come_in_parts_and_in_order() {
        let place = Place::new("parts");
        for name in ["b", "Z", "a-", "a"] {
            place.add_folder(&format!("in/{name}"));
        }
        place.add("in/c", "four");
        let folder = place.open();
        let all = names(list(&folder, ""));
        let mut sorted = all.clone();
        sorted.sort_unstable();
        assert!(all == sorted && all.len() == 5, "{all:?}");
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let part = folder.list(&path(""), after.as_deref(), 2, || false);
            let part = part.unwrap_or_else(|problem| panic!("{problem:?}"));
            assert!(part.entries.len() <= 2);
            found.extend(part.entries.iter().map(|entry| entry.name.clone()));
            after = found.last().cloned();
            if !part.more {
                break;
            }
        }
        assert_eq!(found, all);
        // A name that is not there is a place too.
        let rest = folder.list(&path(""), Some("bz"), 9, || false);
        let rest = rest.unwrap_or_else(|problem| panic!("{problem:?}"));
        let expected = Entry {
            name: "c".to_owned(),
            kind: EntryKind::File,
            size: 4,
        };
        assert_eq!(rest.entries, [expected]);
        assert_eq!(names(list(&folder, "a")), [""; 0]);
    }

    #[test]
    fn what_is_missing_or_of_another_kind_is_no_answer() {
        let place = Place::new("kinds");
        place.add_folder("in/folder");
        place.add("in/folder/file", "text");
        let folder = place.open();
        assert_eq!(read(&folder, "folder/file").ok().as_deref(), Some("text"));
        assert!(is_missing(&list(&folder, "none")));
        assert!(is_missing(&read(&folder, "folder/none")));
        for result in [
            list(&folder, "folder/file").map(drop),
            read(&folder, "folder/file/more").map(drop),
            read(&folder, "folder").map(drop),
            read(&folder, "").map(drop),
        ] {
            assert!(matches!(result, Err(Problem::WrongKind)), "{result:?}");
        }
        assert!(Folder::open(&place.0.join("in/folder/file")).is_err());
        assert!(Folder::open(&place.0.join("none")).is_err());
    }

    /// The files of the first parts go between the look at the names and that at each.
    #[test]
    fn a_part_that_is_gone_is_not_the_end() {
        let place = Place::new("gone");
        for index in 0..7 {
            place.add(&format!("in/{index}"), "");
        }
        let asked = Cell::new(0);
        let listing = place.open().list(&path(""), None, 2, || {
            asked.set(asked.get() + 1);
            if asked.get() == 8 {
                for index in 0..5 {
                    let file = place.0.join(format!("in/{index}"));
                    std::fs::remove_file(file).unwrap_or_else(|error| panic!("{error}"));
                }
            }
            false
        });
        let listing = listing.unwrap_or_else(|problem| panic!("{problem:?}"));
        assert!(!listing.more);
        assert_eq!(names(Ok(listing)), ["5", "6"]);
    }

    #[test]
    fn a_long_look_can_be_stopped() {
        let place = Place::new("stop");
        for index in 0..10 {
            place.add(&format!("in/{index}"), "");
        }
        let left = Cell::new(3);
        let result = place.open().list(&path(""), None, 100, || {
            left.set(left.get() - 1);
            left.get() == 0
        });
        assert!(matches!(result, Err(Problem::Stopped)), "{result:?}");
        assert_eq!(left.get(), 0);
    }

    #[cfg(target_os = "linux")]
    mod on_linux {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::symlink;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        use super::*;

        fn link(place: &Place, to: &str, at: &str) {
            let linked = symlink(place.0.join(to), place.0.join(at));
            linked.unwrap_or_else(|error| panic!("{at}: {error}"));
        }

        #[test]
        fn no_link_is_followed() {
            let place = Place::new("links");
            place.add_folder("out/folder");
            place.add("out/secret", "secret");
            place.add_folder("in/own");
            place.add("in/own/file", "own");
            link(&place, "out", "in/folder");
            link(&place, "out/secret", "in/file");
            link(&place, "in/own", "in/inside");
            link(&place, "none", "in/nowhere");
            let folder = place.open();
            let entries = list(&folder, "").map(|listing| listing.entries);
            let entries = entries.unwrap_or_else(|problem| panic!("{problem:?}"));
            for entry in entries.iter().filter(|entry| entry.name != "own") {
                assert_eq!((entry.kind, entry.size), (EntryKind::Link, 0), "{entry:?}");
            }
            for result in [
                list(&folder, "folder").map(drop),
                list(&folder, "folder/folder").map(drop),
                list(&folder, "inside").map(drop),
                read(&folder, "folder/secret").map(drop),
                read(&folder, "file").map(drop),
                read(&folder, "inside/file").map(drop),
                read(&folder, "nowhere").map(drop),
            ] {
                assert!(matches!(result, Err(Problem::Link)), "{result:?}");
            }
            // The user chose this one.
            link(&place, "in", "chosen");
            let chosen = Folder::open(&place.0.join("chosen"));
            let chosen = chosen.unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(read(&chosen, "own/file").ok().as_deref(), Some("own"));
        }

        #[test]
        fn the_folder_stays_the_one_that_was_opened() {
            let place = Place::new("moved");
            place.add("in/file", "first");
            let folder = place.open();
            let moved = fs::rename(place.0.join("in"), place.0.join("moved"));
            assert!(moved.is_ok());
            place.add_folder("in");
            place.add("in/file", "second");
            assert_eq!(read(&folder, "file").ok().as_deref(), Some("first"));
            assert_eq!(names(list(&folder, "")), ["file"]);
            let again = Folder::open(&place.0.join("moved"));
            assert!(again.is_ok_and(|again| again.is_same(&folder)));
            assert!(!place.open().is_same(&folder));
        }

        /// Sets its value when it goes, also when an assertion fails.
        struct OnDrop<'a>(&'a AtomicBool);

        impl Drop for OnDrop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        /// While a folder and a link take each other's place, no answer has what
        /// is behind the link.
        #[test]
        fn a_replaced_folder_leads_nowhere_else() {
            let place = Place::new("race");
            place.add_folder("out");
            place.add("out/file", "secret");
            place.add("out/foreign", "secret");
            place.add_folder("in/real");
            place.add("in/real/file", "own");
            link(&place, "out", "in/link");
            let folder = place.open();
            let ends = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let at = |name: &str| place.0.join("in").join(name);
                    while !ends.load(Ordering::Relaxed) {
                        for (name, back) in [("real", "a"), ("link", "b")] {
                            let _ = fs::rename(at(name), at("now"));
                            let _ = fs::rename(at("now"), at(back));
                            let _ = fs::rename(at(back), at(name));
                        }
                    }
                });
                let _ends = OnDrop(&ends);
                let (mut own, mut listed, mut links) = (0, 0, 0);
                // On a busy computer the other thread may get no time at first,
                // so only the tries after each answer has come once count.
                let end = Instant::now() + Duration::from_secs(60);
                let mut tries = 0;
                while tries < 20_000 {
                    if own > 0 && listed > 0 && links > 0 {
                        tries += 1;
                    } else {
                        assert!(Instant::now() < end, "{own} {listed} {links}");
                    }
                    match read(&folder, "now/file") {
                        Ok(text) => {
                            own += 1;
                            assert_eq!(text, "own");
                        }
                        Err(Problem::Link) => links += 1,
                        Err(Problem::System(_)) => {}
                        Err(problem) => panic!("{problem:?}"),
                    }
                    let found = folder.list(&path("now"), None, 9, || false);
                    match found {
                        Ok(_) => {
                            listed += 1;
                            assert_eq!(names(found), ["file"]);
                        }
                        Err(Problem::Link) => links += 1,
                        Err(Problem::System(_)) => {}
                        Err(problem) => panic!("{problem:?}"),
                    }
                }
            });
        }

        #[test]
        fn a_pipe_is_not_read_and_a_wrong_name_is_counted() {
            let place = Place::new("strange");
            let pipe = place.0.join("in/pipe");
            let made = std::process::Command::new("mkfifo").arg(&pipe).status();
            assert!(made.is_ok_and(|status| status.success()));
            let wrong = place.0.join("in").join(OsStr::from_bytes(b"\xff"));
            assert!(fs::write(wrong, "").is_ok());
            let folder = place.open();
            let listing = list(&folder, "");
            let listing = listing.unwrap_or_else(|problem| panic!("{problem:?}"));
            assert_eq!(listing.skipped, 1);
            assert_eq!(listing.entries.len(), 1);
            assert_eq!(listing.entries[0].kind, EntryKind::Other);
            for result in [
                read(&folder, "pipe").map(drop),
                list(&folder, "pipe").map(drop),
                read(&folder, "pipe/a").map(drop),
            ] {
                assert!(matches!(result, Err(Problem::WrongKind)), "{result:?}");
            }
        }
    }

    #[cfg(windows)]
    mod on_windows {
        use super::*;

        /// A junction needs no right that a link of Windows needs.
        #[test]
        fn no_junction_is_followed() {
            let place = Place::new("junction");
            place.add_folder("out/folder");
            place.add("out/secret", "secret");
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([place.0.join("in\\folder"), place.0.join("out")])
                .output();
            assert!(made.is_ok_and(|made| made.status.success()));
            assert!(place.0.join("in\\folder\\secret").exists());
            let folder = place.open();
            let entries = list(&folder, "").map(|listing| listing.entries);
            let entries = entries.unwrap_or_else(|problem| panic!("{problem:?}"));
            let kinds: Vec<_> = entries.iter().map(|entry| entry.kind).collect();
            assert_eq!(kinds, [EntryKind::Link]);
            for result in [
                list(&folder, "folder").map(drop),
                list(&folder, "folder/folder").map(drop),
                read(&folder, "folder/secret").map(drop),
            ] {
                assert!(matches!(result, Err(Problem::Link)), "{result:?}");
            }
        }
    }
}
