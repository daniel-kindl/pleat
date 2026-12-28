//! Writes the generated files of the portable archive (spec R-001, R-002).
//! `scripts/package.sh` runs it.
//!
//! Usage: `pleat-package <folder>`, a folder with the bundled plugins in
//! `plugins/`. It gets a `pleat.toml` under which they run.

mod settings;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: pleat-package <folder>";

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing useful remains to do if stderr is closed.
            let _ = writeln!(io::stderr(), "pleat-package: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<(), String> {
    let (Some(folder), None) = (args.next(), args.next()) else {
        return Err(USAGE.into());
    };
    let folder = Path::new(&folder);
    let text = settings::of(&folder.join("plugins"))?;
    let file = folder.join("pleat.toml");
    std::fs::write(&file, text).map_err(|error| format!("{}: {error}", file.display()))
}
