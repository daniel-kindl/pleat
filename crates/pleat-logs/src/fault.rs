//! The file for the report of a crash that is no panic (plan increment 14h). A
//! process begins it at its start, since a broken one can do little more than
//! write a few numbers to a file that is open. `pleat-os` does that.
//!
//! The process holds a lock on the file as long as it runs, however it ends, so
//! the number of the process, which another one can get later, tells nothing.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pleat_os::fault::FAULT;

use crate::{Log, is_number, is_same, time};

/// How often a process looks for a name that is free.
const TRIES: u64 = 10;

/// More than a report has.
const LONGEST: u64 = 1 << 20;

/// How the line begins that says when the log named the report.
const NOTED: &str = "noted: ";

impl Log {
    /// Begins the report of a fault of this process and returns its open file, to
    /// which [`pleat_os::fault::report_to`] writes, and its path. The file must stay open.
    ///
    /// # Errors
    /// The folder or the file cannot be written.
    pub fn begin_fault_report(
        &self,
        now: SystemTime,
        version: &str,
    ) -> io::Result<(File, PathBuf)> {
        std::fs::create_dir_all(&self.folder)?;
        for later in 0..TRIES {
            let stamp = time::stamp(now + Duration::from_secs(later));
            let name = format!("crash-{stamp}-{}-fault.txt", self.process);
            let path = self.folder.join(name);
            // Windows locks no file that is open to append alone.
            let mut options = OpenOptions::new();
            options.read(true).append(true).create_new(true);
            let mut file = match options.open(&path) {
                Ok(file) => file,
                // In a container each process can have the same number.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            // Not every file system has locks. Without one, no process deletes the
            // file before it is old.
            let _ = file.lock();
            // Another process can have deleted it before that.
            if !is_same(&file, &path).unwrap_or(false) {
                continue;
            }
            let (system, processor) = (std::env::consts::OS, std::env::consts::ARCH);
            let started = time::utc(now);
            let process = self.process;
            let text = format!(
                "Pleat {version} on {system} {processor}\nstarted: {started}\nprocess: {process}\n"
            );
            file.write_all(text.as_bytes())?;
            return Ok((file, path));
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// The names of the reports that processes left since this was called last.
    /// A file of a process that is gone without a fault is deleted.
    #[must_use]
    pub fn new_fault_reports(&self, now: SystemTime) -> Vec<String> {
        let entries = std::fs::read_dir(&self.folder).into_iter().flatten();
        let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        let mut new: Vec<_> = names
            .filter(|name| is_report(name))
            // One that cannot be read stays, as long as the limits let it.
            .filter(|name| is_new(&self.folder.join(name), now).unwrap_or(false))
            .collect();
        new.sort();
        new
    }
}

/// Whether the file has a fault that no process has seen, and notes that one has
/// now. Deletes a file without a fault, unless its process runs.
fn is_new(path: &Path, now: SystemTime) -> io::Result<bool> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Ok(false);
    }
    let mut file = OpenOptions::new().read(true).append(true).open(path)?;
    file.try_lock()?;
    let mut text = Vec::new();
    (&file).take(LONGEST).read_to_end(&mut text)?;
    let has = |start: &[u8]| {
        text.split(|&byte| byte == b'\n')
            .any(|line| line.starts_with(start))
    };
    if !has(FAULT) {
        std::fs::remove_file(path)?;
        return Ok(false);
    }
    if has(NOTED.as_bytes()) {
        return Ok(false);
    }
    file.write_all(format!("{NOTED}{}\n", time::utc(now)).as_bytes())?;
    Ok(true)
}

/// Whether the process that began this report runs. It does not count on a file
/// system without locks.
pub fn is_in_use(path: &Path) -> bool {
    let tried = File::open(path).map(|file| file.try_lock());
    matches!(tried, Ok(Err(TryLockError::WouldBlock)))
}

/// Whether [`Log::begin_fault_report`] gave a file this name.
pub fn is_report(name: &str) -> bool {
    let parts = name
        .strip_prefix("crash-")
        .and_then(|name| name.strip_suffix("-fault.txt"));
    parts
        .and_then(|parts| parts.split_once('-'))
        .is_some_and(|(stamp, process)| time::is_stamp(stamp) && is_number(process))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{self, Write as _};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use super::is_report;
    use crate::{Limits, Log};

    const NOW: SystemTime = SystemTime::UNIX_EPOCH;

    fn folder(name: &str) -> io::Result<PathBuf> {
        let folder =
            std::env::temp_dir().join(format!("pleat-fault-{name}-{}", std::process::id()));
        if folder.exists() {
            std::fs::remove_dir_all(&folder)?;
        }
        Ok(folder)
    }

    /// The report of a process that ended after `more` was written to it.
    fn left(folder: &Path, process: u32, more: &str) -> io::Result<PathBuf> {
        let (mut file, path) = begin(folder, process)?;
        file.write_all(more.as_bytes())?;
        Ok(path)
    }

    fn begin(folder: &Path, process: u32) -> io::Result<(File, PathBuf)> {
        Log::new(folder.to_owned(), process).begin_fault_report(NOW, "1.2.3")
    }

    fn name(path: &Path) -> String {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    const NONE: [&str; 0] = [];

    const REPORT: &str = "\nfault: SIGSEGV\ninstruction: 0x1\n";

    #[test]
    fn a_report_begins_with_the_version_and_the_system() -> io::Result<()> {
        let folder = folder("begin")?;
        let (file, path) = begin(&folder, 7)?;
        drop(file);
        assert_eq!(name(&path), "crash-19700101T000000Z-7-fault.txt");
        assert_eq!(
            std::fs::read_to_string(&path)?,
            format!(
                "Pleat 1.2.3 on {} {}\nstarted: 1970-01-01T00:00:00.000Z\nprocess: 7\n",
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        );
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn a_fault_is_named_once_and_a_beginning_goes() -> io::Result<()> {
        let folder = folder("new")?;
        let fault = left(&folder, 7, REPORT)?;
        // The process ended in the middle of a line about a plugin.
        let torn = left(&folder, 8, &format!("module: 0x1{REPORT}"))?;
        let beginning = left(&folder, 9, "module: 0x1-0x2 fault: b.so\n")?;
        let log = Log::new(folder.clone(), 10);
        assert_eq!(log.new_fault_reports(NOW), [name(&fault), name(&torn)]);
        assert!(!beginning.exists());
        assert_eq!(log.new_fault_reports(NOW), NONE);
        let text = std::fs::read_to_string(&fault)?;
        assert!(text.ends_with(&format!("{REPORT}noted: 1970-01-01T00:00:00.000Z\n")));
        std::fs::remove_dir_all(folder)
    }

    /// Also if it has the number of one that is gone.
    #[test]
    fn the_report_of_a_process_that_runs_stays() -> io::Result<()> {
        let folder = folder("running")?;
        let gone = left(&folder, 7, REPORT)?;
        let (running, path) = begin(&folder, 7)?;
        assert_ne!(gone, path);
        let log = Log::new(folder.clone(), 7);
        assert_eq!(log.new_fault_reports(NOW), [name(&gone)]);
        // Nothing may stay, but this one may still be needed.
        log.set_limits(Limits {
            age: Duration::ZERO,
            size: 0,
        });
        log.prune(SystemTime::now())?;
        assert!(path.exists() && !gone.exists());
        drop(running);
        log.prune(SystemTime::now())?;
        assert!(!path.exists());
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn another_file_stays_as_it_is() -> io::Result<()> {
        let folder = folder("other")?;
        std::fs::create_dir_all(&folder)?;
        let notes = folder.join("crash-notes-fault.txt");
        std::fs::write(&notes, "text")?;
        std::fs::create_dir(folder.join("crash-19700101T000000Z-7-fault.txt"))?;
        assert_eq!(Log::new(folder.clone(), 7).new_fault_reports(NOW), NONE);
        assert_eq!(std::fs::read_to_string(notes)?, "text");
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn only_reports_have_their_names() {
        assert!(is_report("crash-20261227T021500Z-7-fault.txt"));
        for name in [
            "crash-20261227T021500Z-7-1.txt",
            "crash-20261227T021500Z--fault.txt",
            "crash-20261227T021500Z-7-1-fault.txt",
            "crash-20260231T021500Z-7-fault.txt",
            "crash-20261227T021500Z-7-fault.md",
            "20261227T021500Z-7-fault.txt",
        ] {
            assert!(!is_report(name), "{name}");
        }
    }
}
