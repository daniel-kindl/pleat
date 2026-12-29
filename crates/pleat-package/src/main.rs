//! Writes the generated files of the portable archive (spec R-001, R-002).
//! `scripts/package.sh` runs it.
//!
//! Usage: `pleat-package <folder>`, a folder with the bundled plugins in
//! `plugins/`. It gets a `pleat.toml` under which they run, and
//! `THIRD-PARTY-NOTICES.txt` with the licenses of the software of others.

mod notices;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use pleat_package::settings;

/// What the program in the archive is built for (R-003).
#[cfg(windows)]
const TARGET: &str = "x86_64-pc-windows-msvc";
#[cfg(not(windows))]
const TARGET: &str = "x86_64-unknown-linux-gnu";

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
    let write = |name: &str, text: String| {
        let file = folder.join(name);
        std::fs::write(&file, text).map_err(|error| format!("{}: {error}", file.display()))
    };
    let plugins = folder.join("plugins");
    write("pleat.toml", settings::of(&plugins)?)?;
    write(
        "THIRD-PARTY-NOTICES.txt",
        notices::of(TARGET, &packages(&plugins)?)?,
    )
}

/// The packages that `scripts/build-plugins.sh` has compiled to the files in
/// `folder`: `pleat-search` is `search.wasm`.
fn packages(folder: &Path) -> Result<Vec<String>, String> {
    let failed = |error: io::Error| format!("{}: {error}", folder.display());
    let mut packages = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        packages.push(format!("pleat-{name}"));
    }
    Ok(packages)
}
