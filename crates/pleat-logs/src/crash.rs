//! The report of a panic (plan increment 14b): a text file beside the logs,
//! which has their limits.

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::panic::{Location, PanicHookInfo};
use std::path::PathBuf;
use std::time::SystemTime;

use crate::{Field, Level, Log, is_number, time};

/// What a report says of a panic. Its message is there only if it is a constant
/// of the source: one that is put together can quote a document, as that of a
/// slice does.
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
    /// Writes the report of a panic, and an entry that names it. `calls` are the
    /// calls that led there. Returns the file of the report.
    ///
    /// The thread that panicked may hold the log. Then there is no entry.
    ///
    /// # Errors
    /// The folder or the report cannot be written.
    pub fn crash(&self, now: SystemTime, crash: &Crash<'_>, calls: &str) -> io::Result<PathBuf> {
        let name = format!("crash-{}-{}.txt", time::stamp(now), self.process);
        let path = self.folder.join(&name);
        std::fs::create_dir_all(&self.folder)?;
        // A second thread can panic before the process ends.
        let mut file = OpenOptions::new().append(true).create(true).open(&path)?;
        file.write_all(crash.text(now, self.process, calls).as_bytes())?;
        file.sync_all()?;
        if let Ok(mut state) = self.state.try_lock() {
            let fields = [("report", Field::Name(&name))];
            self.write_to(&mut state, now, Level::Error, "Pleat crashed", &fields)?;
        }
        Ok(path)
    }
}

/// Whether [`Log::crash`] gave a file this name.
pub fn is_report(name: &str) -> bool {
    let parts = name
        .strip_prefix("crash-")
        .and_then(|name| name.strip_suffix(".txt"));
    parts
        .and_then(|parts| parts.split_once('-'))
        .is_some_and(|(stamp, process)| time::is_stamp(stamp) && is_number(process))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    use super::{Crash, is_report};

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

    /// The message of a slice quotes the text.
    #[test]
    fn a_report_has_no_message_that_was_put_together() {
        let messages = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&messages);
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Other tests can panic on their own threads.
            let thread = std::thread::current();
            if thread.name() == Some("a crash") {
                let text = Crash::new(info, "1", None).text(NOW, 7, "");
                if let Ok(mut kept) = kept.lock() {
                    kept.push(text);
                }
            }
        }));
        let run = |panics: fn()| {
            let thread = std::thread::Builder::new().name("a crash".to_owned());
            let ended = thread.spawn(panics).map(std::thread::JoinHandle::join);
            assert!(ended.is_ok_and(|ended| ended.is_err()));
        };
        run(|| {
            let text = String::from("s3cr3t \u{e9}");
            let _ = std::hint::black_box(&text[..8]).len();
        });
        run(|| panic!("only a constant"));
        std::panic::set_hook(before);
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
        assert!(is_report("crash-20261227T021500Z-7.txt"));
        for name in [
            "crash-notes.txt",
            "crash-20261227T021500Z-.txt",
            "crash-20261227T021500Z-7.md",
            "20261227T021500Z-7.txt",
            "crash-2026-7.txt",
        ] {
            assert!(!is_report(name), "{name}");
        }
    }
}
