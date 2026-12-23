//! The file of the plugins that Pleat disabled because they failed too often
//! (plan increment 10c, spec R-022). All windows share what it says.

use std::io;
use std::path::{Path, PathBuf};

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

/// The record of this Pleat, read from the file on first use. A file that
/// cannot be read is tried again on the next use, and never written.
pub fn shared(cx: &mut App) -> Result<Quarantine, String> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return Ok(shared.quarantine.clone());
    }
    let file = file().map_err(|error| format!("Plugins are off: {error}"))?;
    let quarantine = read(&file)
        .map_err(|error| format!("Plugins are off: cannot read {}: {error}", file.display()))?;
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
    write(file, quarantine).map_err(|error| format!("cannot write {}: {error}", file.display()))
}

fn file() -> io::Result<PathBuf> {
    if let Some(file) = std::env::var_os(FILE_ENV) {
        if file.is_empty() {
            return Err(io::Error::other(format!("{FILE_ENV} is empty")));
        }
        return Ok(PathBuf::from(file));
    }
    let program = std::env::current_exe()?;
    let installation = program
        .parent()
        .ok_or_else(|| io::Error::other("the program's folder is unknown"))?;
    Ok(installation.join("data").join("quarantine.toml"))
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
