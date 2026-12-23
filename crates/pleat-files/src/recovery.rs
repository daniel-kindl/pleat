//! Recovery checkpoints (spec R-009, plan increment 8d): the text of each
//! dirty document, written to disk while the user edits, so that a crash
//! loses at most the last few seconds of work.
//!
//! The store lives in one folder per installation (`data/recovery` in the
//! installation directory, spec R-001). Each process writes into a session
//! folder of its own and holds a lock on the session's lock file while it
//! runs. A session whose lock is free and that did not end cleanly belongs to
//! a process that crashed, or that the system ended with unsaved edits, as
//! when the user signs out: its checkpoints are offered for recovery. A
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
/// The lock file of the whole store, beside the sessions.
const STORE_LOCK: &str = "store.lock";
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
        use std::io::Read;
        let mut bytes = Vec::new();
        open_checkpoint(&self.file)?.read_to_end(&mut bytes)?;
        decode(bytes)
    }

    /// The document's file, from the checkpoint's header alone, so a large
    /// text is not read to name it. None for an untitled document.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read or is damaged.
    pub fn path(&self) -> io::Result<Option<PathBuf>> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = open_checkpoint(&self.file)?;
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
        // The store stays where it was asked for (R-001: under the
        // installation): a link in place of it or of its parent would move
        // every checkpoint somewhere else. Checked before anything is
        // created, so nothing is written through such a link either.
        let parent = root
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        for folder in parent.into_iter().chain([root]) {
            refuse_link(folder)?;
        }
        create_private_folder(root, true)?;
        refuse_link(root)?;
        let name = format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let (session, lock) = start_session(root, &name)?;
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
    /// nothing and keeps every checkpoint there is. A relative path is
    /// stored absolute: a later launch may run in another folder.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot be read or the write fails; the document
    /// then counts as unprotected.
    pub fn checkpoint(
        &mut self,
        document: DocumentId,
        revision: u64,
        mut checkpoint: Checkpoint,
    ) -> io::Result<Outcome> {
        let id = document.0;
        let newest = self.written.get(&id).max(self.saved.get(&id));
        if newest.is_some_and(|&newest| revision <= newest) {
            return Ok(Outcome::Stale);
        }
        // A relative path that cannot be made absolute is refused: saved
        // from another folder, it would name another file.
        checkpoint.path = checkpoint.path.map(std::path::absolute).transpose()?;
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
        // One process at a time counts, evicts and writes, so two together
        // never pass the cap.
        let _store = self.lock_store()?;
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
        crate::save_private(&self.session.join(file_name(document, revision)), bytes)?;
        for entry in after {
            remove_if_present(&entry.file)?;
        }
        Ok(Outcome::Written)
    }

    /// Takes the store's lock, which the processes sharing the store hold
    /// while they count and change its size.
    fn lock_store(&self) -> io::Result<File> {
        let path = self.root.join(STORE_LOCK);
        let lock = loop {
            if let Some(lock) = open_lock(&path)? {
                break lock;
            }
            // Never created through a link, which would create a file
            // somewhere else.
            if fs::symlink_metadata(&path).is_ok() {
                return Err(io::Error::other(format!(
                    "{} is not a plain file",
                    path.display()
                )));
            }
            match File::options()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(lock) => break lock,
                // Another process created it first: open that one.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        lock.lock()?;
        Ok(lock)
    }

    /// The documents whose latest edits have no checkpoint.
    pub fn unprotected(&self) -> Vec<DocumentId> {
        self.unprotected.iter().copied().map(DocumentId).collect()
    }

    /// `document` was saved at `revision`, or closed without saving: its
    /// checkpoints up to `revision` are removed, and older ones are not
    /// written any more. A checkpoint of a later edit stays.
    ///
    /// # Errors
    ///
    /// Fails when a checkpoint cannot be removed.
    pub fn forget(&mut self, document: DocumentId, revision: u64) -> io::Result<()> {
        let id = document.0;
        let saved = self.saved.entry(id).or_insert(revision);
        *saved = (*saved).max(revision);
        if self
            .written
            .get(&id)
            .is_none_or(|&written| written <= revision)
        {
            self.unprotected.remove(&id);
        }
        remove_document(&self.session, id, revision)
    }

    /// The documents before `document` were saved or closed without saving:
    /// all their checkpoints are removed, in one pass over the session.
    ///
    /// # Errors
    ///
    /// Fails when a checkpoint cannot be removed. The others are gone.
    pub fn forget_before(&mut self, document: DocumentId) -> io::Result<()> {
        self.unprotected.retain(|&id| id >= document.0);
        let mut result = Ok(());
        for (found, _, file) in checkpoints_in(&self.session)? {
            if found < document.0 {
                result = result.and(remove_if_present(&file));
            }
        }
        result
    }

    /// Makes the orphan's checkpoint the one of `document` at `revision` in
    /// this session, by moving it: a recovered document takes no second
    /// copy's space. The crashed session's other checkpoints of it go.
    ///
    /// # Errors
    ///
    /// Fails when the checkpoint is gone, for example because another
    /// launch recovered it, or cannot be moved.
    pub fn adopt(
        &mut self,
        orphan: &Orphan,
        document: DocumentId,
        revision: u64,
    ) -> io::Result<()> {
        let _store = self.lock_store()?;
        real_folder(&orphan.session)?;
        let id = document.0;
        fs::rename(&orphan.file, self.session.join(file_name(id, revision)))?;
        sync_folder(&self.session)?;
        sync_folder(&orphan.session)?;
        let written = self.written.entry(id).or_insert(revision);
        *written = (*written).max(revision);
        self.unprotected.remove(&id);
        remove_document(&orphan.session, orphan.document, u64::MAX)?;
        self.remove_empty_sessions()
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
        match real_folder(&orphan.session) {
            // Another launch, offered the same session, discarded or
            // recovered it first: it is gone, as asked.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            checked => checked?,
        }
        remove_document(&orphan.session, orphan.document, u64::MAX)?;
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
            return remove_session(&self.session);
        }
        // A new file, never one in its place: a link there must not lead the
        // write to another file.
        let marker = File::options()
            .write(true)
            .create_new(true)
            .open(self.session.join(CLOSED))?;
        marker.sync_all()?;
        sync_folder(&self.session)
    }

    /// Every checkpoint in the store, with the state of its session.
    fn scan(&self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for (session, state) in self.sessions()? {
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

    /// The sessions in the store and their states. Only a folder with a
    /// session's name and a lock file beside it is a session; anything else
    /// in the folder is not the store's and is never touched.
    fn sessions(&self) -> io::Result<Vec<(PathBuf, State)>> {
        let mut sessions = Vec::new();
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            let session = item.path();
            if !item.file_type()?.is_dir() || !is_session_name(&session) {
                continue;
            }
            if let Some(state) = self.state_of(&session)? {
                sessions.push((session, state));
            }
        }
        Ok(sessions)
    }

    /// The session's state; None when it has no lock file, so it is not a
    /// session.
    fn state_of(&self, session: &Path) -> io::Result<Option<State>> {
        if session == self.session {
            return Ok(Some(State::Own));
        }
        let Some(lock) = open_lock(&lock_file(session))? else {
            return Ok(None);
        };
        // Only a regular file marks a clean end: a link or anything else in
        // its place must not hide a crash's edits.
        let marker = session.join(CLOSED);
        if fs::symlink_metadata(&marker).is_ok_and(|metadata| metadata.is_file()) {
            return Ok(Some(State::Closed));
        }
        match lock.try_lock() {
            Ok(()) => Ok(Some(State::Crashed)),
            Err(TryLockError::WouldBlock) => Ok(Some(State::Live)),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Removes the sessions of other processes that hold no checkpoint and
    /// whose process is gone.
    fn remove_empty_sessions(&self) -> io::Result<()> {
        for (session, state) in self.sessions()? {
            if matches!(state, State::Crashed | State::Closed)
                && checkpoints_in(&session)?.is_empty()
            {
                remove_session(&session)?;
            }
        }
        Ok(())
    }
}

/// Whether a folder has a session's name: the process id and the start
/// time, as digits.
fn is_session_name(session: &Path) -> bool {
    session
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split_once('-'))
        .is_some_and(|(process, started)| written_as::<u32>(process) && written_as::<u128>(started))
}

/// Removes a session: the files the store writes there, then the folder and
/// its lock file. A file the store did not write keeps the folder.
fn remove_session(session: &Path) -> io::Result<()> {
    match real_folder(session) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        checked => checked?,
    }
    let items = match fs::read_dir(session) {
        Ok(items) => items,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for item in items {
        let item = item?;
        let name = item.file_name();
        let name = name.to_string_lossy();
        let ours = name == CLOSED || checkpoint_name(&name).is_some() || temporary_name(&name);
        if ours && item.file_type()?.is_file() {
            remove_if_present(&item.path())?;
        }
    }
    match fs::remove_dir(session) {
        Ok(()) => remove_if_present(&lock_file(session)),
        // Something the store did not write is in it: the session stays.
        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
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
        .filter(|entry| entry.state != State::Closed && !is_latest(entry))
        .collect();
    // Files written close together can share a time: the revision decides.
    closed.sort_by_key(|entry| (entry.modified, entry.revision));
    older.sort_by_key(|entry| (entry.modified, entry.revision));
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
        let item = item?;
        // A pipe or a folder with a checkpoint's name is not one: reading
        // a pipe would wait for ever.
        if !item.file_type()?.is_file() {
            continue;
        }
        let parsed = item.file_name().to_str().and_then(checkpoint_name);
        if let Some((document, revision)) = parsed {
            found.push((document, revision, item.path()));
        }
    }
    Ok(found)
}

/// The document and revision a checkpoint's file name gives, if `name` is
/// exactly a name the store writes.
fn checkpoint_name(name: &str) -> Option<(u64, u64)> {
    let (document, revision) = name
        .strip_suffix(&format!(".{EXTENSION}"))?
        .split_once('-')?;
    let parsed = (document.parse().ok()?, revision.parse().ok()?);
    (file_name(parsed.0, parsed.1) == name).then_some(parsed)
}

/// Whether `name` is exactly the name of a temporary file of a save.
fn temporary_name(name: &str) -> bool {
    name.strip_prefix(".pleat-")
        .and_then(|rest| rest.strip_suffix(crate::save::TEMPORARY_SUFFIX))
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(process, number)| written_as::<u32>(process) && written_as::<u64>(number))
}

/// Whether `text` is a number of type `T` written as the store and the save
/// write it: in range, digits only, no sign and no leading zero.
fn written_as<T: std::str::FromStr + ToString>(text: &str) -> bool {
    text.parse::<T>()
        .is_ok_and(|number| number.to_string() == text)
}

/// Opens a checkpoint for reading without waiting, and only if it is a
/// regular file: another user's pipe in its place must not hang the launch.
fn open_checkpoint(file: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(pleat_os::OPEN_WITHOUT_WAITING);
    }
    let opened = options.open(file)?;
    if opened.metadata()?.is_file() {
        Ok(opened)
    } else {
        Err(damaged())
    }
}

/// Creates the session `name` in `root`: its lock file, locked, then its
/// folder. The lock file comes first, so whoever sees the session folder
/// also finds its lock.
fn start_session(root: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    let lock_path = root.join(format!("{name}.{LOCK_EXTENSION}"));
    let lock = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&lock_path)?;
    let session = root.join(name);
    let mut created = false;
    let started = lock
        .lock()
        .and_then(|()| create_private_folder(&session, false))
        .and_then(|()| {
            created = true;
            sync_folder(root)
        });
    match started {
        Ok(()) => Ok((session, lock)),
        Err(error) => {
            // Nothing may stay of a session that never started: a lock file
            // without its folder is no session, so no launch would remove
            // it. The folder goes only if this call made it; a folder that
            // was there is not the store's. The lock is held until then.
            if created {
                // Fails, as wanted, when something is in it.
                fs::remove_dir(&session).ok();
            }
            remove_if_present(&lock_path).ok();
            drop(lock);
            Err(error)
        }
    }
}

/// Opens a session's lock file: a regular file at that very name, never one
/// a link leads to. None when there is none, so the folder is no session.
fn open_lock(path: &Path) -> io::Result<Option<File>> {
    let named = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let lock = match File::options().read(true).write(true).open(path) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // The name may have changed to a link since it was looked at.
    Ok(same_file(&lock, &named, path)?.then_some(lock))
}

#[cfg(unix)]
fn same_file(opened: &File, named: &fs::Metadata, _path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let opened = opened.metadata()?;
    Ok(opened.dev() == named.dev() && opened.ino() == named.ino())
}

#[cfg(windows)]
fn same_file(opened: &File, _named: &fs::Metadata, path: &Path) -> io::Result<bool> {
    Ok(pleat_os::file_id(opened)? == pleat_os::file_id_at(path)?)
}

#[cfg(not(any(unix, windows)))]
fn same_file(opened: &File, _named: &fs::Metadata, _path: &Path) -> io::Result<bool> {
    Ok(opened.metadata()?.is_file())
}

/// Fails unless `folder` is a folder itself, not a link or junction to one:
/// removing through a link would remove files somewhere else. The store is
/// private to its user, so only that user could swap one in afterwards.
fn real_folder(folder: &Path) -> io::Result<()> {
    if fs::symlink_metadata(folder)?.is_dir() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{} is not a plain folder",
            folder.display()
        )))
    }
}

/// Fails when `path` is a link or junction; a path that does not exist is
/// none.
fn refuse_link(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if metadata.file_type().is_symlink() {
        Err(io::Error::other(format!(
            "{} is a link: the recovery store must not move",
            path.display()
        )))
    } else {
        Ok(())
    }
}

/// Removes the checkpoints of `document` in `session` up to `revision`.
fn remove_document(session: &Path, document: u64, revision: u64) -> io::Result<()> {
    for (found, found_revision, file) in checkpoints_in(session)? {
        if found == document && found_revision <= revision {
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
    }
    // A relative path names a file against a working folder that is gone:
    // the text is recovered as untitled rather than saved over another file.
    .filter(|path| path.is_absolute());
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
