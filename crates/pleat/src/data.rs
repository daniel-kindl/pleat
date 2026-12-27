//! Where Pleat keeps its own files: in the installation folder, most of them
//! in its `data/` (spec R-001 and D-004).

use crate::strings;
use std::io;
use std::path::{Path, PathBuf};

/// The path of `name` in `data/`, unless `variable` names another one, as for
/// [`installed`].
pub fn path(variable: &str, name: &str) -> io::Result<PathBuf> {
    installed(variable, &Path::new("data").join(name))
}

/// The path of `name` in the installation folder, unless the environment
/// `variable` names another one, for the smoke suite and the benchmark
/// harness, whose runs must not see each other's files.
pub fn installed(variable: &str, name: &Path) -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os(variable) {
        if path.is_empty() {
            // Not the working folder: files there would be written anywhere.
            return Err(io::Error::other(strings::variable_is_empty(&variable)));
        }
        return Ok(PathBuf::from(path));
    }
    let program = std::env::current_exe()?;
    let installation = program
        .parent()
        .ok_or_else(|| io::Error::other(strings::PROGRAM_FOLDER_UNKNOWN))?;
    Ok(installation.join(name))
}
