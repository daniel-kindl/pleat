//! Writes the generated files of the portable archive (spec R-001, R-002).
//! `scripts/package.sh` runs it.
//!
//! Usage: `pleat-package <folder> <commit>`, a folder with the program and the
//! bundled plugins in `plugins/`. It gets a `pleat.toml` under which they run,
//! `THIRD-PARTY-NOTICES.txt` with the licenses of the software of others, and
//! the `release-manifest.toml` of all files but the `pleat.toml`.
//!
//! `pleat-package --release <folder> <commit>`, the folder of the archives of a
//! release, gets the `release-manifest.toml` that lists them.

mod notices;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pleat_package::settings;
use pleat_plugins::release;

/// What the program in the archive is built for (R-003).
#[cfg(windows)]
const TARGET: &str = "x86_64-pc-windows-msvc";
/// What the manifest calls it.
#[cfg(windows)]
const SYSTEM: &str = "windows-x64";
#[cfg(not(windows))]
const SYSTEM: &str = "linux-x64";
#[cfg(not(windows))]
const TARGET: &str = "x86_64-unknown-linux-gnu";

const USAGE: &str = "usage: pleat-package [--release] <folder> <commit>";

/// The version of Pleat: each crate of the workspace has it.
const VERSION: &str = env!("CARGO_PKG_VERSION");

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

fn run(args: impl Iterator<Item = std::ffi::OsString>) -> Result<(), String> {
    let mut args = args.peekable();
    let is_release = args.next_if(|word| word == "--release").is_some();
    let (Some(folder), Some(commit), None) = (args.next(), args.next(), args.next()) else {
        return Err(USAGE.into());
    };
    let folder = Path::new(&folder);
    let commit = commit.to_str().ok_or(USAGE)?;
    let write = |name: &str, text: String| {
        let file = folder.join(name);
        std::fs::write(&file, text).map_err(|error| format!("{}: {error}", file.display()))
    };
    if is_release {
        let manifest = release::of_archives(&archives(folder)?, VERSION, commit)?;
        return write(release::MANIFEST, manifest.to_string());
    }
    let plugins = folder.join("plugins");
    write("pleat.toml", settings::of(&plugins)?)?;
    write(
        "THIRD-PARTY-NOTICES.txt",
        notices::of(TARGET, &packages(&plugins)?)?,
    )?;
    // Last: it lists what stands in the folder by now.
    let manifest = release::of_folder(folder, VERSION, commit, SYSTEM)?;
    write(release::MANIFEST, manifest.to_string())
}

/// The archives of `scripts/package.sh` in `folder`.
fn archives(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let failed = |error: io::Error| format!("{}: {error}", folder.display());
    let mut archives = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let is_archive = [".tar.gz", ".zip"].iter().any(|end| name.ends_with(end));
        if name.starts_with("pleat-") && is_archive {
            archives.push(path);
        }
    }
    if archives.is_empty() {
        return Err(format!("{}: no archive of Pleat", folder.display()));
    }
    Ok(archives)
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::run;

    #[test]
    fn the_manifest_of_a_release_lists_its_archives_alone() {
        let folder = std::env::temp_dir().join(format!("pleat-package-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        let args = || ["--release".into(), folder.clone().into(), "c0ffee".into()].into_iter();
        let empty = run(args());
        for name in [
            "pleat-1-linux-x64.tar.gz",
            "pleat-1-windows-x64.zip",
            "notes.txt",
        ] {
            fs::write(folder.join(name), name).unwrap_or_else(|error| panic!("{error}"));
        }
        let written = run(args());
        let manifest = fs::read_to_string(folder.join("release-manifest.toml"));
        // What is left in the temporary folder does not matter to the test.
        let _ = fs::remove_dir_all(&folder);

        assert!(empty.is_err());
        assert_eq!(written, Ok(()));
        let manifest = manifest.unwrap_or_else(|error| panic!("{error}"));
        let listed: Vec<_> = manifest
            .lines()
            .filter_map(|line| line.strip_prefix("path = "))
            .collect();
        assert_eq!(
            listed,
            [
                "\"pleat-1-linux-x64.tar.gz\"",
                "\"pleat-1-windows-x64.zip\""
            ]
        );
        assert!(manifest.contains("commit = \"c0ffee\""));
        assert!(!manifest.contains("system"));
    }
}
