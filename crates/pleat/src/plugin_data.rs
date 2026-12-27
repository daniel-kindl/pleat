//! What the plugins keep (plan increment 13c, spec R-014): one file for each
//! plugin in `data/plugins/`, which all windows share. A plugin gets its values
//! from memory, and the file is written after each call that changed them.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use gpui::{App, Global, Task};
use pleat_plugins::{Storages, Stored, StoredValues};

use crate::log::{self, Field};
use crate::strings;
use pleat_strings::files::NOT_A_REGULAR_FILE;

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
    /// The values that could not be written, by plugin. Only one writes at a
    /// time, so a file never gets older values after newer ones.
    failed: Mutex<BTreeMap<String, StoredValues>>,
}

impl PluginData {
    /// A smoke run has files only if the suite names their folder.
    pub fn at_start(is_driven: bool) -> Self {
        if is_driven && std::env::var_os(FOLDER_ENV).is_none() {
            return Self::in_memory();
        }
        match crate::data::path(FOLDER_ENV, "plugins") {
            Ok(folder) => Self::in_folder(folder),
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
        let files = Arc::new(Files {
            folder,
            failed: Mutex::default(),
        });
        let reader = Arc::clone(&files);
        Self {
            storages: Storages::new(move |id| read(&reader.path(id))),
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
            let path = files.path(id);
            let Err(error) = replace(&path, values) else {
                return false;
            };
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
    /// The prefix keeps an identifier such as `con` from naming a device on
    /// Windows.
    fn path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("plugin-{id}.json"))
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

fn read(path: &Path) -> Stored {
    match read_values(path) {
        Ok(values) => Stored::Values(values),
        Err(error) => {
            eprintln!("pleat: {}: {error}", path.display());
            log::warning(
                "cannot read what a plugin keeps",
                &[("file", Field::Path(path)), ("error", Field::Io(&error))],
            );
            Stored::Unreadable
        }
    }
}

fn read_values(path: &Path) -> io::Result<StoredValues> {
    if !is_there(path)? {
        return Ok(StoredValues::default());
    }
    let (bytes, _) = pleat_files::external::read_at_most(path, MOST)?;
    let invalid = |reason: String| io::Error::new(io::ErrorKind::InvalidData, reason);
    let text = str::from_utf8(&bytes).map_err(|error| invalid(error.to_string()))?;
    StoredValues::parse(text).map_err(|error| invalid(error.to_string()))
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

fn replace(path: &Path, values: &StoredValues) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    is_there(path)?;
    pleat_files::save(path, format!("{values}\n").as_bytes()).map(drop)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use pleat_plugins::{Stored, StoredValues};

    use super::{read, replace};

    /// The file of a plugin in a new folder that does not exist yet.
    fn file(name: &str) -> PathBuf {
        let folder = format!("pleat-plugin-data-{name}-{}", std::process::id());
        std::env::temp_dir().join(folder).join("plugin-con.json")
    }

    fn values(text: &str) -> StoredValues {
        StoredValues::parse(text).unwrap_or_else(|error| panic!("{error}"))
    }

    fn remove_folder(path: &std::path::Path) {
        let removed = path.parent().map(fs::remove_dir_all);
        assert!(removed.is_some_and(|removed| removed.is_ok()));
    }

    #[test]
    fn a_file_has_what_was_written() {
        let path = file("round");
        assert_eq!(read(&path), Stored::Values(StoredValues::default()));
        let kept = values(r#"{"a":[1,"é"],"b":null}"#);
        for _ in 0..2 {
            assert!(replace(&path, &kept).is_ok());
            assert_eq!(read(&path), Stored::Values(kept.clone()));
        }
        remove_folder(&path);
    }

    #[test]
    fn what_cannot_be_read_stays() {
        let path = file("broken");
        assert!(path.parent().is_some_and(|dir| fs::create_dir(dir).is_ok()));
        for text in ["", "{", "[]", r#"{"":1}"#] {
            assert!(fs::write(&path, text).is_ok());
            assert_eq!(read(&path), Stored::Unreadable, "{text}");
            assert_eq!(fs::read_to_string(&path).ok().as_deref(), Some(text));
        }
        assert!(fs::remove_file(&path).is_ok() && fs::create_dir(&path).is_ok());
        assert_eq!(read(&path), Stored::Unreadable);
        assert!(replace(&path, &values("{}")).is_err());
        remove_folder(&path);
    }

    #[cfg(unix)]
    #[test]
    fn no_link_is_followed() {
        let path = file("link");
        let target = path.with_file_name("target.json");
        assert!(path.parent().is_some_and(|dir| fs::create_dir(dir).is_ok()));
        assert!(fs::write(&target, "{}").is_ok());
        assert!(std::os::unix::fs::symlink(&target, &path).is_ok());
        assert_eq!(read(&path), Stored::Unreadable);
        assert!(replace(&path, &values(r#"{"a":1}"#)).is_err());
        assert_eq!(fs::read_to_string(&target).ok().as_deref(), Some("{}"));
        remove_folder(&path);
    }
}
