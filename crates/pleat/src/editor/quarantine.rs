//! The file of the plugins that Pleat disabled because they failed too often
//! (plan increment 10c, spec R-022). All windows share what it says.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::strings;
use gpui::{App, Global};
use pleat_plugins::Quarantine;

/// Names the file in place of `data/quarantine.toml` in the installation
/// directory, for the smoke suite, whose cases must not disable each other's
/// plugins.
const FILE_ENV: &str = "PLEAT_QUARANTINE_FILE";

/// The record, once a window has read it.
struct Shared {
    quarantine: Quarantine,
    file: PathBuf,
}

impl Global for Shared {}

/// The user enabled a plugin: each window starts its plugins anew.
pub struct Enabled;

impl Global for Enabled {}

/// What the banners of all windows say.
#[derive(Default)]
struct Shown {
    /// The disabled plugins whose banner the user closed.
    closed: BTreeSet<String>,
    /// Why the file does not say that a plugin is enabled.
    unsaved: Option<String>,
}

impl Global for Shown {}

/// Lets the plugin `id`, which the user knows as `name`, run again in all
/// windows, from now on.
pub fn enable(id: &str, name: &str, cx: &mut App) {
    let Some(Shared { quarantine, file }) = cx.try_global() else {
        return;
    };
    quarantine.enable(id);
    let unsaved = write(file, quarantine).err().map(|error| {
        // The banner says it, and not each call of a plugin after it. The next
        // plugin that is disabled writes the whole record.
        quarantine.saved();
        let error = strings::cannot_write_file(&file.display(), &error);
        strings::off_again_after_restart(&name, &error)
    });
    let shown = cx.default_global::<Shown>();
    shown.closed.remove(id);
    shown.unsaved = unsaved;
    cx.set_global(Enabled);
    cx.refresh_windows();
}

/// Closes the banner of the disabled plugin `id` in all windows.
pub fn close(id: String, cx: &mut App) {
    cx.default_global::<Shown>().closed.insert(id);
    cx.refresh_windows();
}

/// Why the file does not say that a plugin is enabled, until the user has read
/// it.
pub fn unsaved(cx: &App) -> Option<String> {
    cx.try_global::<Shown>()?.unsaved.clone()
}

pub fn read_unsaved(cx: &mut App) {
    cx.default_global::<Shown>().unsaved = None;
    cx.refresh_windows();
}

pub fn is_closed(id: &str, cx: &App) -> bool {
    let shown = cx.try_global::<Shown>();
    shown.is_some_and(|shown| shown.closed.contains(id))
}

/// The record of this Pleat, read from the file on first use. A file that
/// cannot be read is tried again on the next use, and never written.
pub fn shared(cx: &mut App) -> Result<Quarantine, String> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return Ok(shared.quarantine.clone());
    }
    let file = crate::data::path(FILE_ENV, "quarantine.toml")
        .map_err(|error| strings::plugins_are_off_because(&error))?;
    let quarantine = read(&file)
        .map_err(|error| strings::cannot_read_file(&file.display(), &error))
        .map_err(|error| strings::plugins_are_off_because(&error))?;
    cx.set_global(Shared {
        quarantine: quarantine.clone(),
        file,
    });
    Ok(quarantine)
}

/// Writes the file if a plugin was disabled since the last time.
pub fn save(cx: &App) -> Result<(), String> {
    let Some(Shared { quarantine, file }) = cx.try_global() else {
        return Ok(());
    };
    write(file, quarantine).map_err(|error| strings::cannot_write_file(&file.display(), &error))
}

fn read(file: &Path) -> Result<Quarantine, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Quarantine::parse(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Quarantine::default()),
        Err(error) => Err(error.to_string()),
    }
}

fn write(file: &Path, quarantine: &Quarantine) -> io::Result<()> {
    let Some(text) = quarantine.unsaved() else {
        return Ok(());
    };
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    pleat_files::save(file, text.as_bytes())?;
    quarantine.saved();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{read, write};

    #[test]
    fn a_missing_file_disables_nothing_and_is_not_written() {
        let folder = std::env::temp_dir().join(format!("pleat-quarantine-{}", std::process::id()));
        let file = folder.join("quarantine.toml");
        let quarantine = read(&file).unwrap_or_else(|error| panic!("{error}"));
        assert!(write(&file, &quarantine).is_ok());
        assert!(!folder.exists());
    }

    #[test]
    fn a_file_that_is_wrong_says_where() {
        let name = format!("pleat-quarantine-{}.toml", std::process::id());
        let file = std::env::temp_dir().join(name);
        assert!(fs::write(&file, "\nplugins = [").is_ok());
        let error = read(&file).err().unwrap_or_default();
        assert!(fs::remove_file(&file).is_ok());
        assert!(error.starts_with("line 2: "), "{error}");
    }
}
