//! Counts the starts that did not get as far as a drawn window (plan
//! increment 10d, spec R-022), so that the next one can offer safe mode.
//!
//! The file has one byte for each such start. A start adds its own byte
//! first, and removes the file when the window is there: one that crashes or
//! is killed before that leaves the byte.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::log::{self, Field};

/// Names the file in place of `data/startup`.
const FILE_ENV: &str = "PLEAT_STARTUP_FILE";

/// After this many failed starts in a row, the next one offers safe mode.
const FAILURES: u64 = 2;

/// The start of this process. Dropped before it is ready, as when the file
/// to open cannot be read, it changes nothing: that is no failed start, and
/// no good one.
#[derive(Debug)]
pub struct Startup {
    /// None when it could not be written.
    file: Option<PathBuf>,
    failed_before: u64,
    is_read_only: bool,
    /// Why it is not counted. The log starts later.
    problem: Option<io::Error>,
}

/// Whether Pleat can write no file of its own (R-001).
#[derive(Clone, Copy, Debug)]
pub struct ReadOnly(pub bool);

impl gpui::Global for ReadOnly {}

impl ReadOnly {
    pub fn now(cx: &gpui::App) -> bool {
        cx.try_global::<Self>().is_some_and(|read_only| read_only.0)
    }
}

impl Startup {
    /// Counts this start. Pleat starts without the count if that fails, as in
    /// a read-only installation.
    pub fn begin() -> Self {
        Self::begin_at(crate::data::path(FILE_ENV, "startup"))
    }

    fn begin_at(file: io::Result<PathBuf>) -> Self {
        let folder = file.as_ref().ok().and_then(|file| file.parent());
        let folder = folder.map(Path::to_owned);
        file.and_then(Self::begin_in).unwrap_or_else(|error| {
            eprintln!("pleat: cannot count this start: {error}");
            Self {
                file: None,
                failed_before: 0,
                is_read_only: folder.is_some_and(|data| is_read_only(&data)),
                problem: Some(error),
            }
        })
    }

    fn begin_in(file: PathBuf) -> io::Result<Self> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // One that a crash left can be writable in a folder that is not. A
        // read-only installation counts nothing.
        if file.exists() && file.parent().is_some_and(is_read_only) {
            return Ok(Self {
                file: None,
                failed_before: 0,
                is_read_only: true,
                problem: None,
            });
        }
        let mut opened = OpenOptions::new().append(true).create(true).open(&file)?;
        let failed_before = opened.metadata()?.len();
        opened.write_all(b".")?;
        Ok(Self {
            file: Some(file),
            failed_before,
            is_read_only: false,
            problem: None,
        })
    }

    /// Logs why this start is not counted.
    pub fn log_problem(&self) {
        if let Some(error) = &self.problem {
            log::warning("cannot count this start", &[("error", Field::Io(error))]);
        }
    }

    /// Whether the starts before this one failed so often that this one
    /// offers safe mode.
    pub const fn offers_safe_mode(&self) -> bool {
        self.failed_before >= FAILURES
    }

    /// Whether the folder of Pleat and its `data/` refuse files, and not only the
    /// one of this count.
    pub const fn read_only(&self) -> ReadOnly {
        ReadOnly(self.is_read_only)
    }

    /// The window is there.
    pub fn ready(mut self) {
        if let Some(file) = self.file.take() {
            report(&file, clear(&file));
        }
    }

    /// The window could not open.
    pub fn failed(mut self) {
        self.file = None;
    }
}

impl Drop for Startup {
    fn drop(&mut self) {
        let Some(file) = self.file.take() else {
            return;
        };
        let restored = if self.failed_before == 0 {
            clear(&file)
        } else {
            set_count(&file, self.failed_before)
        };
        report(&file, restored);
    }
}

/// Forgets the failed starts, also where the file cannot go.
fn clear(file: &Path) -> io::Result<()> {
    std::fs::remove_file(file).or_else(|_| set_count(file, 0))
}

fn set_count(file: &Path, count: u64) -> io::Result<()> {
    let opened = OpenOptions::new().write(true).open(file)?;
    opened.set_len(count)
}

/// Whether neither `data` nor the installation that it is in takes a file.
fn is_read_only(data: &Path) -> bool {
    data.ancestors().take(2).all(refuses_files)
}

/// Whether no new file can be in `folder`, as one try shows.
fn refuses_files(folder: &Path) -> bool {
    let probe = folder.join(format!("write-test-{}", std::process::id()));
    let made = std::fs::create_dir_all(folder)
        .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&probe));
    match made {
        Ok(_) => {
            report(&probe, std::fs::remove_file(&probe));
            false
        }
        Err(error) => matches!(
            error.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
        ),
    }
}

fn report(file: &Path, result: io::Result<()>) {
    if let Err(error) = result {
        eprintln!("pleat: cannot update {}: {error}", file.display());
        log::warning(
            "cannot count this start",
            &[("file", Field::Path(file)), ("error", Field::Io(&error))],
        );
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::Startup;

    /// A file in a new folder that does not exist yet.
    fn file(name: &str) -> PathBuf {
        let folder = format!("pleat-startup-{name}-{}", std::process::id());
        std::env::temp_dir().join(folder).join("startup")
    }

    fn begin(file: &Path) -> Startup {
        Startup::begin_in(file.to_path_buf()).unwrap_or_else(|error| panic!("{error}"))
    }

    fn remove(file: &Path) {
        assert!(!file.exists());
        let folder = file.parent().map(std::fs::remove_dir);
        assert!(folder.is_some_and(|removed| removed.is_ok()));
    }

    #[test]
    fn the_start_after_two_failed_ones_offers_safe_mode() {
        let file = file("two");
        for offers in [false, false, true, true] {
            let start = begin(&file);
            assert_eq!(start.offers_safe_mode(), offers);
            // As a crash does.
            start.failed();
        }
        begin(&file).ready();
        assert!(!file.exists());
        let start = begin(&file);
        assert!(!start.offers_safe_mode());
        start.ready();
        remove(&file);
    }

    #[test]
    fn a_start_that_ends_early_changes_nothing() {
        let file = file("early");
        drop(begin(&file));
        assert!(!file.exists());
        for _ in 0..2 {
            begin(&file).failed();
        }
        for _ in 0..2 {
            let start = begin(&file);
            assert!(start.offers_safe_mode());
            drop(start);
        }
        assert_eq!(
            std::fs::metadata(&file).map(|found| found.len()).ok(),
            Some(2)
        );
        begin(&file).ready();
        remove(&file);
    }

    #[test]
    fn a_folder_that_takes_a_file_is_not_read_only() {
        // The file of the count alone cannot be written.
        let file = file("blocked");
        std::fs::create_dir_all(&file).unwrap_or_else(|error| panic!("{error}"));
        assert!(Startup::begin_in(file.clone()).is_err());
        let folder = file.parent().unwrap_or(&file);
        let start = Startup::begin_at(Ok(file.clone()));
        assert!(start.file.is_none() && !start.read_only().0);
        start.failed();
        // The try left nothing.
        assert_eq!(std::fs::read_dir(folder).map(Iterator::count).ok(), Some(1));
        std::fs::remove_dir(&file).ok();
        remove(&file);
    }
}
