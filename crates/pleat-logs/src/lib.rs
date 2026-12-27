//! The local logs of Pleat (spec R-040, plan increment 14a): one line of JSON
//! for each entry, in files that Pleat rotates and deletes. Nothing leaves the
//! computer.
//!
//! An entry never has text of a document, of the clipboard or of a setting.
//! So a message is a constant, and a [`Field`] has no kind for free text, such
//! as an error of a plugin, which can quote what the plugin read.

mod crash;
mod time;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

pub use crash::Crash;
use serde_json::Value;

/// The same entry is written once in this time.
const REPEAT: Duration = Duration::from_mins(1);

/// How many different entries are watched for repeats: the newest ones.
const WATCHED: usize = 256;

/// A file takes this part of the bytes of all files.
const FILES: u64 = 10;

/// How bad it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// Something that the user asked for, or that Pleat owes them, failed.
    Error,
    /// Pleat goes on without something.
    Warning,
}

impl Level {
    const fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// What an entry says besides its message.
#[derive(Clone, Copy, Debug)]
pub enum Field<'a> {
    /// A file or folder.
    Path(&'a Path),
    /// A count, a line or a status.
    Number(i64),
    /// A name that a manifest or Pleat gives, such as the identifier of a
    /// plugin. Never text that a plugin made while it ran.
    Name(&'a str),
    /// The kind of an error of the system and its number. Not its text, since
    /// code can make such an error with any text.
    Io(&'a io::Error),
}

impl Field<'_> {
    fn value(self) -> Value {
        match self {
            Self::Path(path) => path.display().to_string().into(),
            Self::Number(number) => number.into(),
            Self::Name(name) => name.into(),
            Self::Io(error) => match error.raw_os_error() {
                Some(code) => format!("{} (system error {code})", error.kind()).into(),
                None => error.kind().to_string().into(),
            },
        }
    }
}

/// How much is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How long after its last entry a file is kept.
    pub age: Duration,
    /// The bytes of all files.
    pub size: u64,
}

/// What a [`Log`] is to write. It is made where something went wrong, and can
/// be written on another thread.
#[derive(Clone, Debug)]
pub struct Entry {
    time: SystemTime,
    said: String,
}

impl Entry {
    /// The entry with this message and these fields, of `time`.
    #[must_use]
    pub fn new(
        time: SystemTime,
        level: Level,
        message: &'static str,
        fields: &[(&'static str, Field<'_>)],
    ) -> Self {
        let mut said = format!("\"level\":\"{}\"", level.name());
        // Writing to a string does not fail.
        let _ = write!(said, ",\"message\":{}", Value::from(message));
        for (name, field) in fields {
            let _ = write!(said, ",{}:{}", Value::from(*name), field.value());
        }
        Self { time, said }
    }
}

/// The logs of one process. Threads can share it.
#[derive(Debug)]
pub struct Log {
    folder: PathBuf,
    process: u32,
    /// Apart from the rest, so that a change does not wait for the disk.
    limits: Mutex<Limits>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    file: Option<File>,
    /// How many files this process began.
    begun: u32,
    /// When each entry was written last, and how often it came since.
    seen: HashMap<String, (SystemTime, u64)>,
}

/// The file that takes the entries of this process. It is opened for each of
/// them, so that it comes back if another process deleted it as too old.
#[derive(Debug)]
struct File {
    name: String,
    day: u64,
    size: u64,
}

impl Log {
    /// The logs of `process` in `folder`. Neither is touched before the first
    /// entry.
    #[must_use]
    pub fn new(folder: PathBuf, process: u32, limits: Limits) -> Self {
        Self {
            folder,
            process,
            limits: Mutex::new(limits),
            state: Mutex::default(),
        }
    }

    /// From now on, this much is kept. [`Self::prune`] applies it.
    pub fn set_limits(&self, limits: Limits) {
        *self.limits.lock().unwrap_or_else(PoisonError::into_inner) = limits;
    }

    fn limits(&self) -> Limits {
        *self.limits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes an entry, unless the same one was written less than a minute
    /// before it. The next one then has the count of those left out. Then
    /// deletes what is too old or too much, as [`Self::prune`].
    ///
    /// # Errors
    /// The folder or the file cannot be written.
    pub fn write(&self, entry: &Entry) -> io::Result<()> {
        self.write_to(&mut self.state(), entry)
    }

    fn write_to(&self, state: &mut State, entry: &Entry) -> io::Result<()> {
        let Entry { time, said } = entry;
        let Some(left_out) = state.due(said, *time) else {
            return Ok(());
        };
        let mut line = format!(
            "{{\"time\":\"{}\",\"process\":{},{said}",
            time::utc(*time),
            self.process
        );
        if left_out > 0 {
            let _ = write!(line, ",\"left_out\":{left_out}");
        }
        line.push_str("}\n");
        self.append(state, *time, line.as_bytes())?;
        state.written(said, *time);
        // Other processes write there too.
        self.delete_old(state, *time)
    }

    fn append(&self, state: &mut State, now: SystemTime, line: &[u8]) -> io::Result<()> {
        let length = u64::try_from(line.len()).unwrap_or(u64::MAX);
        let most = self.limits().size / FILES;
        let day = time::day(now);
        let goes_on = state
            .file
            .as_ref()
            .is_some_and(|file| file.day == day && file.size.saturating_add(length) <= most);
        if !goes_on {
            state.begun += 1;
            let (stamp, process, begun) = (time::stamp(now), self.process, state.begun);
            state.file = Some(File {
                name: format!("pleat-{stamp}-{process}-{begun}.jsonl"),
                day,
                size: 0,
            });
        }
        if let Some(file) = &mut state.file {
            // Each time: someone can delete it.
            std::fs::create_dir_all(&self.folder)?;
            let path = self.folder.join(&file.name);
            let mut opened = OpenOptions::new().append(true).create(true).open(path)?;
            // One write, so that no other thread or process splits the line.
            opened.write_all(line)?;
            file.size = file.size.saturating_add(length);
        }
        Ok(())
    }

    /// Deletes the files that are too old or too many, the oldest first, also
    /// that of this process, which then begins another. Each file that
    /// Pleat did not write stays.
    ///
    /// # Errors
    /// The folder cannot be read, or a file cannot be deleted. The other files
    /// are deleted all the same.
    pub fn prune(&self, now: SystemTime) -> io::Result<()> {
        self.delete_old(&mut self.state(), now)
    }

    fn delete_old(&self, state: &mut State, now: SystemTime) -> io::Result<()> {
        let entries = match std::fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let is_own = |name: &&str| is_log(name) || crash::is_report(name);
            let Some(name) = name.to_str().filter(is_own) else {
                continue;
            };
            // Of the entry itself: a link is no log of Pleat.
            match entry.metadata() {
                Ok(metadata) if metadata.is_file() => {
                    files.push((metadata.modified()?, name.to_owned(), metadata.len()));
                }
                Ok(_) => {}
                // Another process deleted it.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        files.sort();
        let limits = self.limits();
        let mut size: u64 = files.iter().map(|(_, _, length)| length).sum();
        let mut result = Ok(());
        for (modified, name, length) in files {
            let is_old = now
                .duration_since(modified)
                .is_ok_and(|age| age > limits.age);
            if !is_old && size <= limits.size {
                continue;
            }
            match std::fs::remove_file(self.folder.join(&name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => result = Err(error),
                _ => {
                    size -= length;
                    state.file.take_if(|file| file.name == name);
                }
            }
        }
        result
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    /// How many entries like this one were left out, or `None` if this one is
    /// too.
    fn due(&mut self, said: &str, now: SystemTime) -> Option<u64> {
        match self.seen.get_mut(said) {
            Some((at, left_out)) if is_new(*at, now) => {
                *left_out += 1;
                None
            }
            Some((_, left_out)) => Some(*left_out),
            None => Some(0),
        }
    }

    /// The entry is in the file now.
    fn written(&mut self, said: &str, now: SystemTime) {
        self.seen.insert(said.to_owned(), (now, 0));
        if self.seen.len() > WATCHED {
            let oldest = self.seen.iter().min_by_key(|(_, (at, _))| *at);
            let oldest = oldest.map(|(said, _)| said.clone());
            oldest.and_then(|said| self.seen.remove(&said));
        }
    }
}

/// Whether an entry of `at` holds up the same one. After a clock was set back it
/// does not.
fn is_new(at: SystemTime, now: SystemTime) -> bool {
    now.duration_since(at).is_ok_and(|past| past < REPEAT)
}

fn is_number(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit()) && text.parse().is_ok_and(|of: u32| of > 0)
}

/// Whether a [`Log`] gave a file this name.
fn is_log(name: &str) -> bool {
    let parts = name
        .strip_prefix("pleat-")
        .and_then(|name| name.strip_suffix(".jsonl"));
    let parts: Vec<_> = parts.unwrap_or_default().split('-').collect();
    let [stamp, process, begun] = parts[..] else {
        return false;
    };
    time::is_stamp(stamp) && is_number(process) && is_number(begun)
}

#[cfg(test)]
mod tests;
