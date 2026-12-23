//! Where Pleat keeps its own files: in `data/` of the installation folder
//! (spec R-001 and D-004).

use std::io;
use std::path::PathBuf;

/// The path of `name` in `data/`, unless the environment `variable` names
/// another one, for the smoke suite and the benchmark harness, whose runs
/// must not see each other's files.
pub fn path(variable: &str, name: &str) -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os(variable) {
        if path.is_empty() {
            // Not the working folder: files there would be written anywhere.
            return Err(io::Error::other(format!("{variable} is empty")));
        }
        return Ok(PathBuf::from(path));
    }
    let program = std::env::current_exe()?;
    let installation = program
        .parent()
        .ok_or_else(|| io::Error::other("the program's folder is unknown"))?;
    Ok(installation.join("data").join(name))
}
