//! The log of this process (spec R-040, plan increment 14a). Standard error
//! has the full text of what went wrong. The log has the same without what a
//! plugin, a document or a setting can put in such a text.

use std::backtrace::Backtrace;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, SystemTime};

use gpui::App;
use pleat_config::Settings;
use pleat_logs::{Crash, Entry, Level, Limits, Log};
use pleat_plugins::{Diagnostic, PluginError};

pub use pleat_logs::Field;

/// Names the folder in place of `logs/`.
const FOLDER_ENV: &str = "PLEAT_LOG_DIR";

/// How often old logs are looked for.
const LOOK: Duration = Duration::from_hours(1);

/// What an entry says besides its message.
type Fields<'a> = &'a [(&'static str, Field<'a>)];

/// How many entries can wait for the disk. More are lost.
const WAITING: usize = 1024;

/// How long the end of the process waits for the disk.
const END: Duration = Duration::from_secs(1);

/// A thread that writes the entries, so that no window waits for the disk.
struct Writer {
    orders: Sender<Order>,
    /// How many entries wait.
    waiting: Arc<AtomicUsize>,
    thread: ThreadId,
}

enum Order {
    Write(Entry),
    /// Tells when all before it is written.
    Tell(Sender<()>),
}

impl Writer {
    /// `write` gets each entry on a thread of its own.
    fn begin(mut write: impl FnMut(&Entry) + Send + 'static) -> std::io::Result<Self> {
        let (orders, received) = channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let left = Arc::clone(&waiting);
        let run = move || {
            for order in received {
                match order {
                    Order::Write(entry) => {
                        write(&entry);
                        left.fetch_sub(1, Ordering::Relaxed);
                    }
                    // Nobody may wait any more.
                    Order::Tell(done) => {
                        let _ = done.send(());
                    }
                }
            }
        };
        let thread = std::thread::Builder::new().name("log".to_owned());
        let thread = thread.spawn(run)?.thread().id();
        Ok(Self {
            orders,
            waiting,
            thread,
        })
    }

    /// The entry is lost if too many wait, so only if the disk does not answer.
    fn write(&self, entry: Entry) {
        if self.waiting.fetch_add(1, Ordering::Relaxed) >= WAITING
            || self.orders.send(Order::Write(entry)).is_err()
        {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Waits for all entries before it, but not for long. The thread that writes
    /// them does not wait for itself.
    fn finish(&self) {
        if std::thread::current().id() == self.thread {
            return;
        }
        let (done, is_done) = channel();
        if self.orders.send(Order::Tell(done)).is_ok() {
            let _ = is_done.recv_timeout(END);
        }
    }
}

/// The log of the process, and the thread that writes it.
struct Own {
    log: Arc<Log>,
    writer: Writer,
}

static LOG: OnceLock<Own> = OnceLock::new();

/// The report of a fault that this process has begun.
static FAULT_REPORT: OnceLock<PathBuf> = OnceLock::new();

/// From now on, this process has a log. Nothing is written yet, and nothing is
/// deleted before [`keep`].
pub fn start() {
    let folder = match crate::data::installed(FOLDER_ENV, "logs".as_ref()) {
        Ok(folder) => folder,
        Err(error) => return eprintln!("pleat: there is no log: {error}"),
    };
    let log = Arc::new(Log::new(folder, std::process::id()));
    let to = Arc::clone(&log);
    let writer = Writer::begin(move |entry| {
        if let Err(error) = to.write(entry) {
            say_once(&error);
        }
    });
    match writer {
        Ok(writer) => {
            let own = LOG.get_or_init(|| Own { log, writer });
            report_panics();
            report_faults(&own.log);
        }
        Err(error) => eprintln!("pleat: there is no log: {error}"),
    }
}

/// Waits until what was said before is written, but not for long. The process
/// ends after this.
pub fn finish() {
    if let Some(own) = LOG.get() {
        own.writer.finish();
    }
}

/// Begins the report of a crash that is no panic (plan increment 14h), such as
/// one in a native plugin. A folder that cannot be written gets none, and
/// nothing is said: the log says it if there is something to write.
fn report_faults(log: &Log) {
    let Ok((file, path)) = log.begin_fault_report(SystemTime::now(), env!("CARGO_PKG_VERSION"))
    else {
        return;
    };
    let _ = FAULT_REPORT.set(path);
    if pleat_os::fault::report_to(file).is_err() {
        no_fault();
    }
}

/// There was no fault, so its report goes: the process ends as it should, or with
/// a panic, which has a report of its own.
pub fn no_fault() {
    if let Some(path) = FAULT_REPORT.get() {
        // The next start deletes it otherwise.
        let _ = std::fs::remove_file(path);
    }
}

/// Writes a report of a panic (plan increment 14b), which ends the process.
/// Standard error has the message, which the report leaves out.
fn report_panics() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        print(info);
        let Some(own) = LOG.get() else {
            return;
        };
        let thread = std::thread::current();
        let crash = Crash::new(info, env!("CARGO_PKG_VERSION"), thread.name());
        // A release has no names of functions, only addresses. Where the system
        // put the program differs in each process, and where `main` is tells.
        let main: fn() -> ExitCode = crate::main;
        let calls = format!("main: {main:p}\n{:#}", Backtrace::force_capture());
        let said = match own.log.crash(SystemTime::now(), &crash, &calls) {
            Ok(report) => {
                // The end after this is an abort, which the first report explains.
                no_fault();
                let name = report.file_name().unwrap_or_default().to_string_lossy();
                error("Pleat crashed", &[("report", Field::Name(&name))]);
                format!("a report of the crash is in {}", report.display())
            }
            Err(error) => format!("cannot write a report of the crash: {error}"),
        };
        // `eprintln` panics when nobody reads it any more, and a panic in here
        // hides the first one.
        let _ = writeln!(std::io::stderr(), "pleat: {said}");
        // What went wrong before it can say why.
        finish();
    }));
}

/// The user wants this much of the logs. The next look applies it.
pub fn keep(settings: &Settings) {
    if let Some(own) = LOG.get() {
        own.log.set_limits(Limits {
            age: settings.log_age,
            size: settings.log_size,
        });
    }
}

/// Names the reports of faults that an earlier process left, and deletes old
/// logs now and then, as long as the app runs.
pub fn delete_old(cx: &App) {
    let background = cx.background_executor().clone();
    let look = async move {
        if let Some(own) = LOG.get() {
            for report in own.log.new_fault_reports(SystemTime::now()) {
                error(
                    "an earlier Pleat crashed",
                    &[("report", Field::Name(&report))],
                );
            }
        }
        while let Some(own) = LOG.get() {
            if let Err(error) = own.log.prune(SystemTime::now()) {
                say_once(&error);
            }
            background.timer(LOOK).await;
        }
    };
    cx.background_executor().spawn(look).detach();
}

/// Something that the user asked for, or that Pleat owes them, failed.
pub fn error(message: &'static str, fields: Fields<'_>) {
    write(Level::Error, message, fields);
}

/// Pleat goes on without something.
pub fn warning(message: &'static str, fields: Fields<'_>) {
    write(Level::Warning, message, fields);
}

/// Nothing is wrong, but it explains what the user sees.
pub fn info(message: &'static str, fields: Fields<'_>) {
    write(Level::Info, message, fields);
}

/// Something about a plugin.
pub fn diagnostic(diagnostic: &Diagnostic) {
    let problem = &diagnostic.problem;
    let mut fields = vec![
        ("plugin", Field::Name(&diagnostic.plugin)),
        ("problem", Field::Name(problem.kind())),
    ];
    add(&mut fields, problem.error());
    warning("a problem with a plugin", &fields);
}

/// A command or a transform of this plugin failed. Which one is not said, since
/// the plugin gives it a name while it runs.
pub fn command_failed(plugin: &str, failure: &PluginError) {
    let mut fields = vec![("plugin", Field::Name(plugin))];
    add(&mut fields, Some(failure));
    error("a command of a plugin failed", &fields);
}

fn add(fields: &mut Vec<(&'static str, Field<'_>)>, error: Option<&PluginError>) {
    if let Some(error) = error {
        fields.push(("error", Field::Name(error.kind())));
        let status = error.status();
        fields.extend(status.map(|status| ("status", Field::Number(status.into()))));
    }
}

fn write(level: Level, message: &'static str, fields: Fields<'_>) {
    if let Some(own) = LOG.get() {
        own.writer
            .write(Entry::new(SystemTime::now(), level, message, fields));
    }
}

/// A folder that cannot be written fails with every entry.
fn say_once(error: &std::io::Error) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        eprintln!("pleat: cannot write the log: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::channel;
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant, SystemTime};

    use pleat_logs::{Entry, Level};

    use super::{END, WAITING, Writer};

    #[test]
    fn the_end_waits_also_when_as_many_entries_wait_as_can() {
        let written = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&written);
        let (answer, answers) = channel();
        let writer = Writer::begin(move |_| {
            if count.fetch_add(1, Ordering::Relaxed) == 0 {
                // Until then, the disk does not answer.
                let _ = answers.recv();
            }
        });
        let writer = writer.unwrap_or_else(|error| panic!("{error}"));
        for _ in 0..WAITING + 10 {
            writer.write(Entry::new(SystemTime::now(), Level::Error, "failed", &[]));
        }
        let disk = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            answer.send(())
        });
        writer.finish();
        assert!(disk.join().is_ok_and(|sent| sent.is_ok()));
        // The others were too many.
        assert_eq!(written.load(Ordering::Relaxed), WAITING);
    }

    /// It can panic, and the hook waits for the log.
    #[test]
    fn the_thread_that_writes_does_not_wait_for_itself() {
        let own = Arc::new(OnceLock::<Writer>::new());
        let same = Arc::clone(&own);
        let (took, taken) = channel();
        let writer = Writer::begin(move |_| {
            let start = Instant::now();
            same.wait().finish();
            let _ = took.send(start.elapsed());
        });
        let writer = own.get_or_init(|| writer.unwrap_or_else(|error| panic!("{error}")));
        writer.write(Entry::new(SystemTime::now(), Level::Error, "failed", &[]));
        assert!(taken.recv().is_ok_and(|took| took < END));
    }
}
