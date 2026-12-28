//! What the plugins keep (plan increment 13c, spec R-014): one file for each
//! plugin in `data/plugins/`, which all windows share. A plugin gets its values
//! from memory, and the file is written after each call that changed them.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gpui::{App, Global, Task};
use pleat_files::external::{self, Known};
use pleat_plugins::{Storages, Stored, StoredValues};

use crate::log::{self, Field};
use crate::startup::ReadOnly;
use crate::strings;
use pleat_strings::files::{CHANGED_ON_DISK, NOT_A_REGULAR_FILE};

/// Names the folder in place of `data/plugins`, for the smoke suite.
const FOLDER_ENV: &str = "PLEAT_PLUGIN_DATA";

/// More than any plugin can keep, also with spaces that somebody added.
const MOST: u64 = 4_000_000;

/// The storages of this process, and where they are written.
pub struct PluginData {
    storages: Storages,
    /// None if they end with the process.
    files: Option<Arc<Files>>,
}

impl Global for PluginData {}

struct Files {
    folder: PathBuf,
    /// What is known of each file that was read or written, by plugin. A file
    /// that is another one now is not written over: nobody has read it.
    known: Mutex<BTreeMap<String, Known>>,
    /// The values that could not be written, by plugin. Only one writes at a
    /// time, so a file never gets older values after newer ones.
    failed: Mutex<BTreeMap<String, StoredValues>>,
}

impl PluginData {
    /// A smoke run has files only if the suite names their folder. A read-only
    /// installation has what was kept before, and keeps nothing new.
    pub fn at_start(is_driven: bool, read_only: ReadOnly) -> Self {
        if is_driven && std::env::var_os(FOLDER_ENV).is_none() {
            return Self::in_memory();
        }
        match crate::data::path(FOLDER_ENV, "plugins") {
            Ok(folder) => {
                let mut data = Self::in_folder(folder);
                if read_only.0 {
                    data.files = None;
                }
                data
            }
            Err(error) => {
                eprintln!("pleat: {error}");
                log::warning(
                    "cannot find the folder of what plugins keep",
                    &[("error", Field::Io(&error))],
                );
                Self::in_memory()
            }
        }
    }

    fn in_memory() -> Self {
        Self {
            storages: Storages::default(),
            files: None,
        }
    }

    fn in_folder(folder: PathBuf) -> Self {
        let files = Arc::new(Files::new(folder));
        let reader = Arc::clone(&files);
        Self {
            storages: Storages::new(move |id| reader.read(id)),
            files: Some(files),
        }
    }

    /// Writes what changed, and what could not be written before. Returns the
    /// problems. Waits for another write that has begun.
    fn write(storages: &Storages, files: &Files) -> Vec<String> {
        let mut failed = files.failed.lock().unwrap_or_else(PoisonError::into_inner);
        failed.extend(storages.take_changed());
        let mut problems = Vec::new();
        failed.retain(|id, values| {
            let Err(error) = files.replace(id, values) else {
                return false;
            };
            let path = files.path(id);
            log::warning(
                "cannot write what a plugin keeps",
                &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
            );
            let problem = strings::cannot_write_file(&path.display(), &error);
            eprintln!("pleat: {problem}");
            problems.push(problem);
            true
        });
        problems
    }
}

impl Files {
    fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            known: Mutex::default(),
            failed: Mutex::default(),
        }
    }

    /// The prefix keeps an identifier such as `con` from naming a device on
    /// Windows.
    fn path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("plugin-{id}.json"))
    }

    /// The lock is never held while another one is taken.
    fn known(&self) -> MutexGuard<'_, BTreeMap<String, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self, id: &str) -> Stored {
        let path = self.path(id);
        match read_values(&path) {
            Ok((values, known)) => {
                self.known().insert(id.to_owned(), known);
                Stored::Values(values)
            }
            Err(error) => {
                eprintln!("pleat: {}: {error}", path.display());
                log::warning(
                    "cannot read what a plugin keeps",
                    &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
                );
                Stored::Unreadable
            }
        }
    }

    fn replace(&self, id: &str, values: &StoredValues) -> io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let known = self.known().get(id).copied().unwrap_or_default();
        let (path, bytes) = (self.path(id), format!("{values}\n"));
        let saved = pleat_files::save_own(&path, bytes.as_bytes(), known);
        let known = match &saved {
            Ok(stamp) => Known::Present(*stamp),
            // The disk can fail after the new file took its place.
            Err(_) => match external::read_at_most(&path, MOST) {
                Ok((found, now)) if found == bytes.as_bytes() => now,
                _ => known,
            },
        };
        self.known().insert(id.to_owned(), known);
        saved.map(drop)
    }
}

/// The storages, for the plugins of a new window.
pub fn storages(cx: &App) -> Storages {
    let data = cx.try_global::<PluginData>();
    data.map_or_default(|data| data.storages.clone())
}

/// Writes in the background what the plugins changed, if they did. The task has
/// the first problem.
pub fn write_changed(cx: &App) -> Option<Task<Option<String>>> {
    let data = cx.try_global::<PluginData>()?;
    let files = Arc::clone(data.files.as_ref()?);
    if !data.storages.is_changed() {
        return None;
    }
    let storages = data.storages.clone();
    let write = async move { PluginData::write(&storages, &files).into_iter().next() };
    Some(cx.background_executor().spawn(write))
}

/// Writes now what is not written yet: the app may end.
pub fn write_at_the_end(cx: &App) {
    let data = cx.try_global::<PluginData>();
    if let Some((storages, Some(files))) = data.map(|data| (&data.storages, &data.files)) {
        PluginData::write(storages, files);
    }
}

/// The values in the file at `path`, and what is known of it then.
fn read_values(path: &Path) -> io::Result<(StoredValues, Known)> {
    if !is_there(path)? {
        return Ok((StoredValues::default(), Known::Absent));
    }
    let (bytes, known) = external::read_at_most(path, MOST)?;
    // What was read is what is there: neither a link nor another file that took
    // its place meanwhile.
    if !is_there(path)? || known == Known::Unknown || Known::at(path)? != known {
        return Err(io::Error::other(CHANGED_ON_DISK));
    }
    let invalid = |reason: String| io::Error::new(io::ErrorKind::InvalidData, reason);
    let text = str::from_utf8(&bytes).map_err(|error| invalid(error.to_string()))?;
    let values = StoredValues::parse(text).map_err(|error| invalid(error.to_string()))?;
    Ok((values, known))
}

/// Whether there is a file. Anything else there, also a link, is an error.
fn is_there(path: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            NOT_A_REGULAR_FILE,
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use pleat_plugins::{Stored, StoredValues};

    use super::Files;

    /// The plugin of the tests.
    const ID: &str = "con";

    /// A new folder that does not exist yet, and the file of the plugin in it.
    fn files(name: &str) -> (Files, PathBuf) {
        let folder = format!("pleat-plugin-data-{name}-{}", std::process::id());
        let files = Files::new(std::env::temp_dir().join(folder));
        let path = files.path(ID);
        (files, path)
    }

    fn values(text: &str) -> StoredValues {
        StoredValues::parse(text).unwrap_or_else(|error| panic!("{error}"))
    }

    fn text(path: &std::path::Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }

    #[test]
    fn a_file_has_what_was_written() {
        let (files, path) = files("round");
        assert_eq!(files.read(ID), Stored::Values(StoredValues::default()));
        for kept in [r#"{"a":[1,"é"],"b":null}"#, "{}"].map(values) {
            assert!(files.replace(ID, &kept).is_ok());
            assert_eq!(files.read(ID), Stored::Values(kept));
        }
        // A file that somebody deleted comes back.
        assert!(fs::remove_file(&path).is_ok());
        assert!(files.replace(ID, &values("{}")).is_ok());
        assert_eq!(text(&path).as_deref(), Some("{}\n"));
        assert!(fs::remove_dir_all(&files.folder).is_ok());
    }

    #[test]
    fn what_cannot_be_read_stays() {
        let (files, path) = files("broken");
        assert!(fs::create_dir(&files.folder).is_ok());
        let too_large = format!(r#"{{"a":"{}"}}"#, "a".repeat(900_000));
        for broken in ["", "{", "[]", r#"{"":1}"#, &too_large] {
            assert!(fs::write(&path, broken).is_ok());
            assert_eq!(files.read(ID), Stored::Unreadable);
            assert!(files.replace(ID, &values("{}")).is_err());
            assert_eq!(text(&path).as_deref(), Some(broken));
        }
        assert!(fs::remove_file(&path).is_ok() && fs::create_dir(&path).is_ok());
        assert_eq!(files.read(ID), Stored::Unreadable);
        assert!(files.replace(ID, &values("{}")).is_err());
        assert!(fs::remove_dir_all(&files.folder).is_ok());
    }

    #[test]
    fn what_somebody_else_wrote_later_stays() {
        let (files, path) = files("later");
        assert_eq!(files.read(ID), Stored::Values(StoredValues::default()));
        let new = values(r#"{"a":1}"#);
        // First the plugin had no file, then the one that Pleat wrote.
        for other in ["{broken", r#"{"b":"of another process"}"#] {
            assert!(fs::create_dir_all(&files.folder).is_ok());
            assert!(fs::write(&path, other).is_ok());
            assert!(files.replace(ID, &new).is_err());
            assert_eq!(text(&path).as_deref(), Some(other));
            assert!(fs::remove_file(&path).is_ok());
            assert!(files.replace(ID, &new).is_ok());
        }
        assert!(fs::remove_dir_all(&files.folder).is_ok());
    }

    /// As after a save that failed when the file was in its place already.
    #[test]
    fn a_file_with_the_same_values_is_known() {
        let (files, path) = files("same");
        assert!(files.replace(ID, &values("{}")).is_ok());
        let new = values(r#"{"a":1}"#);
        assert!(fs::write(&path, "{\"a\":1}\n").is_ok());
        assert!(files.replace(ID, &new).is_err());
        assert!(files.replace(ID, &new).is_ok());
        assert!(fs::remove_dir_all(&files.folder).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn no_link_is_followed() {
        let (files, path) = files("link");
        let target = path.with_file_name("target.json");
        assert!(fs::create_dir(&files.folder).is_ok());
        assert!(fs::write(&target, "{}").is_ok());
        assert!(std::os::unix::fs::symlink(&target, &path).is_ok());
        assert_eq!(files.read(ID), Stored::Unreadable);
        assert!(files.replace(ID, &values(r#"{"a":1}"#)).is_err());
        assert_eq!(text(&target).as_deref(), Some("{}"));
        assert!(fs::remove_dir_all(&files.folder).is_ok());
    }
}
