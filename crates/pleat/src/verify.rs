//! `pleat --verify` (spec R-038a): checks the files next to the program against
//! the signed release manifest. It opens no window, starts and writes nothing
//! and does not look for a running Pleat.

use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;

use pleat_plugins::release;
use pleat_strings::shell as strings;

/// What the check says on standard output and, if something is wrong, on
/// standard error.
#[derive(Debug, Default)]
struct Report {
    said: Vec<String>,
    wrong: Vec<String>,
}

/// Checks the installation of this program.
pub fn run() -> ExitCode {
    let program = std::env::current_exe().and_then(std::fs::canonicalize);
    let report = match program.as_deref().ok().and_then(Path::parent) {
        Some(folder) => report(folder, release::RELEASE_KEY, release::SYSTEM),
        None => Report {
            wrong: vec![strings::not_verified(&strings::PROGRAM_FOLDER_UNKNOWN)],
            ..Report::default()
        },
    };
    // Nothing useful remains to do if the streams are closed: the status says
    // the result.
    for line in &report.said {
        let _ = writeln!(io::stdout(), "{line}");
    }
    for line in &report.wrong {
        let _ = writeln!(io::stderr(), "pleat: {line}");
    }
    if report.wrong.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn report(folder: &Path, key: Option<&str>, system: &str) -> Report {
    let mut report = Report::default();
    let checked = match release::check(folder, key, system) {
        Ok(checked) => checked,
        Err(refusal) => {
            report.wrong.push(strings::not_verified(&refusal));
            return report;
        }
    };
    let signed = strings::signed_release(&checked.version, &checked.commit, &system);
    report.said.push(signed);
    for path in &checked.added_plugins {
        let path = path.escape_debug();
        report.said.push(strings::added_plugin(&path));
    }
    for (path, problem) in &checked.problems {
        let line = strings::file_not_as_signed(path, problem);
        report.wrong.push(line);
    }
    if checked.problems.is_empty() {
        report.said.push(strings::files_as_signed(&checked.files));
    } else {
        let count = checked.problems.len();
        let line = strings::files_not_as_signed(&count, &checked.files);
        report.wrong.push(line);
    }
    report.said.push(strings::NOT_CHECKED.to_owned());
    report
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::report;

    const KEY: &str = "RWQ9Wv+U0BOvkm0uP+2yBf24TRchM8fQnxeyLwHKVjEVcf7cN4obXupQ";

    /// The installation of the signed manifest in the tests of the verifier.
    #[test]
    fn a_changed_file_and_an_added_plugin_are_named() {
        let folder = std::env::temp_dir().join(format!("pleat-verify-{}", std::process::id()));
        let write = |name: &str, content: &str| {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap_or(&folder))
                .unwrap_or_else(|error| panic!("{error}"));
            fs::write(file, content).unwrap_or_else(|error| panic!("{error}"));
        };
        write(
            "release-manifest.toml",
            include_str!("../../pleat-plugins/src/release/fixtures/good.toml"),
        );
        write(
            "release-manifest.toml.minisig",
            include_str!("../../pleat-plugins/src/release/fixtures/good.minisig"),
        );
        write("LICENSE", "the license\n");
        write("pleat", "the program\n");
        write("plugins/search.wasm", "a plugin\n");
        let right = report(&folder, Some(KEY), "linux-x64");
        write("pleat", "another program\n");
        write("plugins/mine.wasm", "of the user\n");
        let wrong = report(&folder, Some(KEY), "linux-x64");
        let unsigned = report(&folder, None, "linux-x64");
        // What is left in the temporary folder does not matter to the test.
        let _ = fs::remove_dir_all(&folder);

        assert_eq!(right.wrong, [""; 0]);
        assert!(right.said.contains(&"3 files are as signed".to_owned()));
        assert_eq!(
            wrong.wrong,
            [
                "pleat: is not the file of the release",
                "Not verified: 1 of 3 files are not as signed",
            ]
        );
        assert!(
            wrong
                .said
                .contains(&"plugins/mine.wasm: not part of the release, so not checked".to_owned())
        );
        assert_eq!(unsigned.said, [""; 0]);
        assert_eq!(
            unsigned.wrong,
            ["Not verified: this build has no release key, so nothing can be checked against it"]
        );
    }
}
