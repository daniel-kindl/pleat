//! The report of a panic (plan increment 14b): a text file beside the logs,
//! which has their limits.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::panic::{Location, PanicHookInfo};
use std::path::PathBuf;
use std::time::SystemTime;

use crate::{Log, is_number, time};

/// The most reports of a process in a second.
const MOST: u32 = 100;

/// What a report says of a panic. Its message is there only if it is a constant
/// of the source: one that is put together can quote a document, as the value of
/// an error can.
#[derive(Clone, Copy, Debug)]
pub struct Crash<'a> {
    /// The version of Pleat.
    pub version: &'a str,
    /// The name of the thread.
    pub thread: Option<&'a str>,
    location: Option<&'a Location<'a>>,
    message: Option<&'static str>,
}

impl<'a> Crash<'a> {
    /// The panic that a hook was called for.
    #[must_use]
    pub fn new(info: &'a PanicHookInfo<'a>, version: &'a str, thread: Option<&'a str>) -> Self {
        Self {
            version,
            thread,
            location: info.location(),
            message: info.payload().downcast_ref::<&'static str>().copied(),
        }
    }

    /// One whose place is not known.
    #[cfg(test)]
    pub(crate) const fn constant(version: &'static str) -> Crash<'static> {
        Crash {
            version,
            thread: None,
            location: None,
            message: Some("a constant"),
        }
    }

    /// The report, with the calls that led to the panic.
    fn text(&self, now: SystemTime, process: u32, calls: &str) -> String {
        let mut text = format!(
            "Pleat {} on {} {}\ntime: {}\nprocess: {process}\nthread: {}\n",
            self.version,
            std::env::consts::OS,
            std::env::consts::ARCH,
            time::utc(now),
            self.thread.unwrap_or("without a name"),
        );
        // Writing to a string does not fail.
        if let Some(location) = self.location {
            let _ = writeln!(text, "place: {location}");
        }
        let message = self
            .message
            .unwrap_or("left out, as it can have text of a document");
        let _ = writeln!(text, "message: {message}\n\n{}", calls.trim_end());
        text
    }
}

impl Log {
    /// Writes the report of a panic, and deletes what is too old or too much, as
    /// [`Self::prune`]. `calls` are the calls that led there. Returns the file of
    /// the report.
    ///
    /// The thread that panicked may be writing an entry, so this waits for none.
    ///
    /// # Errors
    /// The folder or the report cannot be written.
    pub fn crash(&self, now: SystemTime, crash: &Crash<'_>, calls: &str) -> io::Result<PathBuf> {
        std::fs::create_dir_all(&self.folder)?;
        let (mut file, path) = self.new_report(now)?;
        file.write_all(crash.text(now, self.process, calls).as_bytes())?;
        file.sync_all()?;
        // The report is there, whatever happens to the other files.
        let _ = self.prune(now);
        Ok(path)
    }

    /// A file that was not there, nor a link. A second thread can panic before
    /// the process ends, so there can be several in a second.
    fn new_report(&self, now: SystemTime) -> io::Result<(File, PathBuf)> {
        let start = format!("crash-{}-{}", time::stamp(now), self.process);
        let mut count = 1;
        loop {
            let path = self.folder.join(format!("{start}-{count}.txt"));
            let mut options = OpenOptions::new();
            match options.write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((file, path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && count < MOST => {
                    count += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }
}

/// Whether [`Log::crash`] gave a file this name.
pub fn is_report(name: &str) -> bool {
    let parts = name
        .strip_prefix("crash-")
        .and_then(|name| name.strip_suffix(".txt"));
    let parts: Vec<_> = parts.unwrap_or_default().split('-').collect();
    let [stamp, process, count] = parts[..] else {
        return false;
    };
    time::is_stamp(stamp)
        && is_number(process)
        && is_number(count)
        && count.parse().is_ok_and(|count: u32| count <= MOST)
}

#[cfg(test)]
mod tests {
    use std::panic::PanicHookInfo;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    use super::{Crash, is_report};

    type Hook = dyn Fn(&PanicHookInfo<'_>) + Send + Sync;

    const NOW: SystemTime = SystemTime::UNIX_EPOCH;

    #[test]
    fn a_report_has_what_happened_where() {
        let place = std::panic::Location::caller();
        let crash = Crash {
            thread: Some("main"),
            location: Some(place),
            ..Crash::constant("1.2.3")
        };
        let text = crash.text(NOW + Duration::from_secs(1), 7, "   0: a call\n");
        let system = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        assert_eq!(
            text,
            format!(
                "Pleat 1.2.3 on {system}\ntime: 1970-01-01T00:00:01.000Z\nprocess: 7\nthread: main\nplace: {place}\nmessage: a constant\n\n   0: a call\n"
            )
        );
    }

    #[test]
    fn a_report_has_no_message_that_was_put_together() {
        let messages = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&messages);
        let before: Arc<Hook> = std::panic::take_hook().into();
        let others = Arc::clone(&before);
        std::panic::set_hook(Box::new(move |info| {
            // Other tests can panic on their own threads.
            if std::thread::current().name() != Some("a crash") {
                others(info);
            } else if let Ok(mut kept) = kept.lock() {
                kept.push(Crash::new(info, "1", None).text(NOW, 7, ""));
            }
        }));
        let run = |panics: fn()| {
            let thread = std::thread::Builder::new().name("a crash".to_owned());
            let ended = thread.spawn(panics).map(std::thread::JoinHandle::join);
            ended.is_ok_and(|ended| ended.is_err())
        };
        let have_panicked = [
            run(|| {
                // Else the compiler puts it together.
                let text = std::hint::black_box("s3cr3t");
                panic!("the text is {text}");
            }),
            run(|| panic!("only a constant")),
        ];
        // Nothing can fail before this.
        std::panic::set_hook(Box::new(move |info| before(info)));
        assert_eq!(have_panicked, [true, true]);
        let texts = messages.lock().map(|texts| texts.clone());
        let texts = texts.unwrap_or_default();
        assert_eq!(texts.len(), 2);
        assert!(!texts[0].contains("s3cr3t"), "{}", texts[0]);
        assert!(texts[0].contains("message: left out"));
        assert!(texts[1].contains("message: only a constant"));
        assert!(texts.iter().all(|text| text.contains("crash.rs:")));
    }

    #[test]
    fn only_reports_have_their_names() {
        assert!(is_report("crash-20261227T021500Z-7-1.txt"));
        assert!(is_report("crash-20261227T021500Z-7-100.txt"));
        for name in [
            "crash-notes.txt",
            "crash-20261227T021500Z-7-.txt",
            "crash-20261227T021500Z-7.txt",
            "crash-20261227T021500Z-7-0.txt",
            "crash-20261227T021500Z-7-101.txt",
            "crash-20260231T021500Z-7-1.txt",
            "crash-20261227T021500Z-7-1.md",
            "20261227T021500Z-7-1.txt",
            "crash-2026-7-1.txt",
        ] {
            assert!(!is_report(name), "{name}");
        }
    }
}
