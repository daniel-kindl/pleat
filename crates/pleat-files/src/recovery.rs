//! Recovery checkpoints (spec R-009, plan increment 8d): the text of each
//! dirty document, written to disk while the user edits, so that a crash
//! loses at most the last few seconds of work.
//!
//! The store lives in one folder per installation (`data/recovery` in the
//! installation directory, spec R-001). Each process writes into a session
//! folder of its own and holds a lock on the session's lock file while it
//! runs. A session whose lock is free and that did not end cleanly belongs to
//! a process that crashed: its checkpoints are offered for recovery. A
//! session that ended cleanly is marked closed; its checkpoints are the first
//! to go when the store is over its cap.
//!
//! A checkpoint is the document's text in UTF-8, followed by a short header
//! (path, encoding, BOM) and the header's length. Each one is written with
//! the atomic save, so it is flushed to disk and never seen half-written.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::{FileFormat, TextEncoding};

/// The default cap of the store's size: 256 MB (spec R-009).
pub const DEFAULT_CAP: u64 = 256 * 1024 * 1024;

/// A checkpoint is due this long after the last edit.
pub const QUIET_DELAY: Duration = Duration::from_secs(2);

/// While edits go on, a checkpoint is due at most this long after the first
/// edit it does not hold yet.
pub const LONGEST_DELAY: Duration = Duration::from_secs(5);

const EXTENSION: &str = "checkpoint";
const LOCK_EXTENSION: &str = "lock";
const CLOSED: &str = "closed";
const MAGIC: &str = "pleat-checkpoint 1";

/// When the next checkpoint of a document is due. It holds only instants
/// given to it, so tests drive it with their own clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    /// The first edit since the last checkpoint.
    first: Option<Instant>,
    /// The last edit.
    last: Option<Instant>,
}

impl Schedule {
    /// The text changed at `now`.
    pub fn edited(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// When the next checkpoint is due: [`QUIET_DELAY`] after the last edit,
    /// but no later than [`LONGEST_DELAY`] after the first. None when no
    /// edit waits for a checkpoint.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let (first, last) = (self.first?, self.last?);
        Some((last + QUIET_DELAY).min(first + LONGEST_DELAY))
    }

    /// Whether a checkpoint is due at `now`.
    #[must_use]
    pub fn is_due(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|deadline| now >= deadline)
    }

    /// Whether an edit waits for a checkpoint; on focus loss one is taken
    /// at once.
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.first.is_some()
    }

    /// A checkpoint was taken of every edit so far.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What a checkpoint holds: enough to show the document again and save it
/// where and how it was going to be saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// The document's file; None for an untitled document.
    pub path: Option<PathBuf>,
    /// The format a save writes.
    pub format: FileFormat,
    /// The text.
    pub text: String,
}

/// A document of this session. The caller numbers its documents: each one
/// it shows gets a number it did not use before in this session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(pub u64);

/// The result of [`Store::checkpoint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The checkpoint is on disk.
    Written,
    /// A newer checkpoint, or a save, already holds this revision.
    Stale,
    /// The store is full of checkpoints it must keep: nothing was written.
    /// The documents whose latest edits are not protected.
    Skipped(Vec<DocumentId>),
}

/// The latest checkpoint of a document of a crashed session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Orphan {
    session: PathBuf,
    document: u64,
    file: PathBuf,
    modified: SystemTime,
}

impl Orphan {
    /// When the checkpoint was written.
    #[must_use]
    pub const fn modified(&self) -> SystemTime {
        self.modified
    }

    /// Reads the checkpoint.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read or is damaged.
    pub fn read(&self) -> io::Result<Checkpoint> {
        decode(fs::read(&self.file)?)
    }

    /// The document's file, from the checkpoint's header alone, so a large
    /// text is not read to name it. None for an untitled document.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read or is damaged.
    pub fn path(&self) -> io::Result<Option<PathBuf>> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = File::open(&self.file)?;
        let size = file.seek(SeekFrom::End(0))?;
        // The header is a few lines; the longest Windows path in hex makes
        // it about 128 KB.
        let tail = size.min(256 * 1024);
        file.seek(SeekFrom::Start(size - tail))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(decode_header(&bytes)?.0)
    }
}

/// The recovery store of one installation, as one process sees it.
#[derive(Debug)]
pub struct Store {
    root: PathBuf,
    session: PathBuf,
    /// Held while the process runs: a free lock means the session's process
    /// is gone.
    _lock: File,
    cap: u64,
    /// The newest revision on disk, by document.
    written: BTreeMap<u64, u64>,
    /// The revision last saved, by document: older checkpoints are stale.
    saved: BTreeMap<u64, u64>,
    /// The documents whose latest edits have no checkpoint, after a skip or
    /// a failed write.
    unprotected: BTreeSet<u64>,
}

/// How a session ended, as another process sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// This process's session.
    Own,
    /// Another process runs it.
    Live,
    /// Its process ended without closing it.
    Crashed,
    /// Its process closed it.
    Closed,
}

/// A checkpoint file found in the store.
#[derive(Clone, Debug)]
struct Entry {
    session: PathBuf,
    state: State,
    document: u64,
    revision: u64,
    file: PathBuf,
    size: u64,
    modified: SystemTime,
}

impl Store {
    /// Opens the store in `root`, creating it, and starts this process's
    /// session. `cap` is the most bytes the checkpoints may take.
    ///
    /// # Errors
    ///
    /// Fails when the folder cannot be created or written, for example in a
    /// read-only installation.
    pub fn open(root: &Path, cap: u64) -> io::Result<Self> {
        create_private_folder(root, true)?;
        let name = format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        // The lock file comes first, so whoever sees the session folder also
        // finds its lock.
        let lock = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(root.join(format!("{name}.{LOCK_EXTENSION}")))?;
        lock.lock()?;
        let session = root.join(&name);
        create_private_folder(&session, false)?;
        sync_folder(root)?;
        let store = Self {
            root: root.to_path_buf(),
            session,
            _lock: lock,
            cap,
            written: BTreeMap::new(),
            saved: BTreeMap::new(),
            unprotected: BTreeSet::new(),
        };
        store.remove_empty_sessions()?;
        Ok(store)
    }

    /// Writes `checkpoint`, the text of `document` at `revision`. Over the
    /// cap, it first removes the checkpoints of closed sessions, then older
    /// revisions of dirty documents, oldest first; never the latest
    /// checkpoint of a dirty document. If that cannot make room, it writes
    /// nothing and keeps every checkpoint there is.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot be read or the write fails; the document
    /// then counts as unprotected.
    pub fn checkpoint(
        &mut self,
        document: DocumentId,
        revision: u64,
        checkpoint: Checkpoint,
    ) -> io::Result<Outcome> {
        let id = document.0;
        let newest = self.written.get(&id).max(self.saved.get(&id));
        if newest.is_some_and(|&newest| revision <= newest) {
            return Ok(Outcome::Stale);
        }
        let bytes = encode(checkpoint);
        let written = self.write(id, revision, &bytes);
        match &written {
            Ok(Outcome::Written) => {
                self.written.insert(id, revision);
                self.unprotected.remove(&id);
            }
            Ok(_) | Err(_) => {
                self.unprotected.insert(id);
            }
        }
        written
    }

    fn write(&self, document: u64, revision: u64, bytes: &[u8]) -> io::Result<Outcome> {
        let entries = self.scan()?;
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let Some((before, after)) = evictions(&entries, &self.session, document, size, self.cap)
        else {
            let mut unprotected = self.unprotected.clone();
            unprotected.insert(document);
            return Ok(Outcome::Skipped(
                unprotected.into_iter().map(DocumentId).collect(),
            ));
        };
        for entry in before {
            remove_if_present(&entry.file)?;
        }
        crate::save(&self.session.join(file_name(document, revision)), bytes)?;
        for entry in after {
            remove_if_present(&entry.file)?;
        }
        Ok(Outcome::Written)
    }

    /// The documents whose latest edits have no checkpoint.
    pub fn unprotected(&self) -> Vec<DocumentId> {
        self.unprotected.iter().copied().map(DocumentId).collect()
    }

    /// `document` was saved at `revision`, or closed without saving: its
    /// checkpoints are removed, and older ones are not written any more.
    ///
    /// # Errors
    ///
    /// Fails when a checkpoint cannot be removed.
    pub fn forget(&mut self, document: DocumentId, revision: u64) -> io::Result<()> {
        let id = document.0;
        let saved = self.saved.entry(id).or_insert(revision);
        *saved = (*saved).max(revision);
        self.unprotected.remove(&id);
        remove_document(&self.session, id)
    }

    /// The latest checkpoint of each document of the crashed sessions,
    /// newest first: what a launch offers to recover.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot be read.
    pub fn orphans(&self) -> io::Result<Vec<Orphan>> {
        let mut latest: BTreeMap<(PathBuf, u64), Entry> = BTreeMap::new();
        for entry in self.scan()? {
            if entry.state != State::Crashed {
                continue;
            }
            let key = (entry.session.clone(), entry.document);
            if latest
                .get(&key)
                .is_none_or(|known| known.revision < entry.revision)
            {
                latest.insert(key, entry);
            }
        }
        let mut orphans: Vec<Orphan> = latest
            .into_values()
            .map(|entry| Orphan {
                session: entry.session,
                document: entry.document,
                file: entry.file,
                modified: entry.modified,
            })
            .collect();
        orphans.sort_by_key(|orphan| std::cmp::Reverse(orphan.modified));
        Ok(orphans)
    }

    /// Removes every checkpoint of the orphan's document, and its session
    /// once that holds none.
    ///
    /// # Errors
    ///
    /// Fails when a checkpoint cannot be removed.
    pub fn discard(&self, orphan: &Orphan) -> io::Result<()> {
        remove_document(&orphan.session, orphan.document)?;
        self.remove_empty_sessions()
    }

    /// Ends the session cleanly. Its checkpoints stay, marked closed, and go
    /// first when the store is full; a launch does not offer them.
    ///
    /// # Errors
    ///
    /// Fails when the marker cannot be written.
    pub fn close(self) -> io::Result<()> {
        if checkpoints_in(&self.session)?.is_empty() {
            fs::remove_dir_all(&self.session)?;
            return remove_if_present(&lock_file(&self.session));
        }
        let marker = File::create(self.session.join(CLOSED))?;
        marker.sync_all()?;
        sync_folder(&self.session)
    }

    /// Every checkpoint in the store, with the state of its session.
    fn scan(&self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            if !item.file_type()?.is_dir() {
                continue;
            }
            let session = item.path();
            let state = self.state_of(&session)?;
            for (document, revision, file) in checkpoints_in(&session)? {
                let metadata = match fs::metadata(&file) {
                    Ok(metadata) => metadata,
                    // Another process removed it since the folder was read.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                entries.push(Entry {
                    session: session.clone(),
                    state,
                    document,
                    revision,
                    file,
                    size: metadata.len(),
                    modified: metadata.modified()?,
                });
            }
        }
        Ok(entries)
    }

    fn state_of(&self, session: &Path) -> io::Result<State> {
        if session == self.session {
            return Ok(State::Own);
        }
        if session.join(CLOSED).try_exists()? {
            return Ok(State::Closed);
        }
        let lock = match File::options()
            .read(true)
            .write(true)
            .open(lock_file(session))
        {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(State::Crashed),
            Err(error) => return Err(error),
        };
        match lock.try_lock() {
            Ok(()) => Ok(State::Crashed),
            Err(TryLockError::WouldBlock) => Ok(State::Live),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Removes the sessions of other processes that hold no checkpoint and
    /// whose process is gone.
    fn remove_empty_sessions(&self) -> io::Result<()> {
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            if !item.file_type()?.is_dir() {
                continue;
            }
            let session = item.path();
            let state = self.state_of(&session)?;
            if matches!(state, State::Crashed | State::Closed)
                && checkpoints_in(&session)?.is_empty()
            {
                fs::remove_dir_all(&session)?;
                remove_if_present(&lock_file(&session))?;
            }
        }
        Ok(())
    }
}

/// Which checkpoints to remove so that one of `size` bytes fits under `cap`:
/// those to remove before the write and those to remove after it, or None
/// when no allowed removal makes room. The latest checkpoint of the document
/// being written may go, but only after the new one is on disk.
fn evictions<'a>(
    entries: &'a [Entry],
    own_session: &Path,
    document: u64,
    size: u64,
    cap: u64,
) -> Option<(Vec<&'a Entry>, Vec<&'a Entry>)> {
    let used: u64 = entries.iter().map(|entry| entry.size).sum();
    let mut excess = (used + size).saturating_sub(cap);
    if excess == 0 {
        return Some((Vec::new(), Vec::new()));
    }
    let mut latest: BTreeMap<(&Path, u64), u64> = BTreeMap::new();
    for entry in entries {
        let revision = latest
            .entry((entry.session.as_path(), entry.document))
            .or_insert(entry.revision);
        *revision = (*revision).max(entry.revision);
    }
    let is_latest = |entry: &Entry| {
        latest.get(&(entry.session.as_path(), entry.document)) == Some(&entry.revision)
    };
    let is_this_document =
        |entry: &Entry| entry.session == own_session && entry.document == document;
    let mut closed: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.state == State::Closed)
        .collect();
    let mut older: Vec<&Entry> = entries
        .iter()
        .filter(|entry| matches!(entry.state, State::Own | State::Crashed) && !is_latest(entry))
        .collect();
    closed.sort_by_key(|entry| entry.modified);
    older.sort_by_key(|entry| entry.modified);
    let replaced = entries
        .iter()
        .filter(|entry| is_this_document(entry) && is_latest(entry));
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for entry in closed.into_iter().chain(older) {
        if excess == 0 {
            break;
        }
        excess = excess.saturating_sub(entry.size);
        before.push(entry);
    }
    for entry in replaced {
        if excess == 0 {
            break;
        }
        excess = excess.saturating_sub(entry.size);
        after.push(entry);
    }
    (excess == 0).then_some((before, after))
}

fn file_name(document: u64, revision: u64) -> String {
    format!("{document}-{revision}.{EXTENSION}")
}

/// The lock file of a session folder.
fn lock_file(session: &Path) -> PathBuf {
    let mut name = session.as_os_str().to_owned();
    name.push(".");
    name.push(LOCK_EXTENSION);
    PathBuf::from(name)
}

/// The checkpoints in a session folder: document, revision and file.
fn checkpoints_in(session: &Path) -> io::Result<Vec<(u64, u64, PathBuf)>> {
    let mut found = Vec::new();
    let items = match fs::read_dir(session) {
        Ok(items) => items,
        // Another process removed the session since its parent was read.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(error),
    };
    for item in items {
        let file = item?.path();
        let parsed = file
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(&format!(".{EXTENSION}")))
            .and_then(|stem| stem.split_once('-'))
            .and_then(|(document, revision)| {
                Some((document.parse().ok()?, revision.parse().ok()?))
            });
        if let Some((document, revision)) = parsed {
            found.push((document, revision, file));
        }
    }
    Ok(found)
}

/// Removes every checkpoint of `document` in `session`.
fn remove_document(session: &Path, document: u64) -> io::Result<()> {
    for (found, _, file) in checkpoints_in(session)? {
        if found == document {
            remove_if_present(&file)?;
        }
    }
    Ok(())
}

fn remove_if_present(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Creates a folder only this user may open, as checkpoints hold the text of
/// documents. With `parents`, missing parents are created too.
fn create_private_folder(folder: &Path, parents: bool) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(parents);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// Flushes a folder's entries to disk, so a new name in it survives a crash.
#[cfg(unix)]
fn sync_folder(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}

/// Windows has no such call: NTFS journals the names.
#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)] // The same signature as the Unix one.
fn sync_folder(_: &Path) -> io::Result<()> {
    Ok(())
}

/// The bytes of a checkpoint: the text, the header and the header's length
/// as 8 bytes, little-endian. The text comes first, so its buffer is reused.
fn encode(checkpoint: Checkpoint) -> Vec<u8> {
    let path = checkpoint
        .path
        .as_deref()
        .map_or_else(|| "-".to_owned(), |path| hex(&path_bytes(path)));
    let header = format!(
        "{MAGIC}\npath {path}\nencoding {}\nbom {}\n",
        checkpoint.format.encoding.name(),
        u8::from(checkpoint.format.bom)
    );
    let mut bytes = checkpoint.text.into_bytes();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(
        &u64::try_from(header.len())
            .unwrap_or(u64::MAX)
            .to_le_bytes(),
    );
    bytes
}

fn decode(mut bytes: Vec<u8>) -> io::Result<Checkpoint> {
    let (path, format, start) = decode_header(&bytes)?;
    bytes.truncate(start);
    let text = String::from_utf8(bytes).map_err(|_| damaged())?;
    Ok(Checkpoint { path, format, text })
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the checkpoint is damaged")
}

/// The path and format in the header at the end of `bytes`, and where the
/// header starts: the text's length.
fn decode_header(bytes: &[u8]) -> io::Result<(Option<PathBuf>, FileFormat, usize)> {
    let footer = bytes.len().checked_sub(8).ok_or_else(damaged)?;
    let length: [u8; 8] = bytes[footer..].try_into().map_err(|_| damaged())?;
    let length = usize::try_from(u64::from_le_bytes(length)).map_err(|_| damaged())?;
    let start = footer.checked_sub(length).ok_or_else(damaged)?;
    let header = std::str::from_utf8(&bytes[start..footer]).map_err(|_| damaged())?;
    let mut lines = header.lines();
    if lines.next() != Some(MAGIC) {
        return Err(damaged());
    }
    let mut field = |name: &str| {
        lines
            .next()
            .and_then(|line| line.strip_prefix(name))
            .and_then(|line| line.strip_prefix(' '))
            .map(str::to_owned)
            .ok_or_else(damaged)
    };
    let path = match field("path")?.as_str() {
        "-" => None,
        text => Some(path_from_bytes(&unhex(text).ok_or_else(damaged)?).ok_or_else(damaged)?),
    };
    let encoding_name = field("encoding")?;
    let encoding = TextEncoding::ALL
        .into_iter()
        .find(|encoding| encoding.name() == encoding_name)
        .ok_or_else(damaged)?;
    let bom = match field("bom")?.as_str() {
        "0" => false,
        "1" => true,
        _ => return Err(damaged()),
    };
    Ok((path, FileFormat { encoding, bom }, start))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// A path's bytes as the OS stores them, so any path survives the trip.
#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // Windows can fail: an odd byte count.
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(OsString::from_vec(bytes.to_vec())))
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let wide: Vec<u16> = pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
    Some(PathBuf::from(OsString::from_wide(&wide)))
}

#[cfg(test)]
mod tests;
