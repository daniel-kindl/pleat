//! The log of this process (spec R-040, plan increment 14a). Standard error
//! has the full text of what went wrong. The log has the same without what a
//! plugin, a document or a setting can put in such a text.

use std::backtrace::Backtrace;
use std::io::Write as _;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, OnceLock};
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

/// The log of the process. A thread writes it, so that no window waits for the
/// disk.
struct Writer {
    log: Arc<Log>,
    orders: SyncSender<Order>,
}

enum Order {
    Write(Entry),
    /// Tells when all before it is written.
    Tell(SyncSender<()>),
}

static LOG: OnceLock<Writer> = OnceLock::new();

/// From now on, this process has a log. Nothing is written yet.
pub fn start() {
    let folder = match crate::data::installed(FOLDER_ENV, "logs".as_ref()) {
        Ok(folder) => folder,
        Err(error) => return eprintln!("pleat: there is no log: {error}"),
    };
    let limits = limits(&Settings::default());
    let log = Arc::new(Log::new(folder, std::process::id(), limits));
    let (orders, waiting) = sync_channel(WAITING);
    let writer = Writer {
        log: Arc::clone(&log),
        orders,
    };
    let write = move || {
        for order in waiting {
            match order {
                Order::Write(entry) => {
                    if let Err(error) = log.write(&entry) {
                        say_once(&error);
                    }
                }
                // Nobody may wait any more.
                Order::Tell(done) => {
                    let _ = done.try_send(());
                }
            }
        }
    };
    let thread = std::thread::Builder::new().name("log".to_owned());
    match thread.spawn(write) {
        Ok(_) => {
            LOG.get_or_init(|| writer);
            report_panics();
        }
        Err(error) => eprintln!("pleat: there is no log: {error}"),
    }
}

/// Waits until what was said before is written, but not for long. The process
/// ends after this.
pub fn finish() {
    if let Some(writer) = LOG.get() {
        let (done, is_done) = sync_channel(1);
        if writer.orders.try_send(Order::Tell(done)).is_ok() {
            let _ = is_done.recv_timeout(END);
        }
    }
}

/// Writes a report of a panic (plan increment 14b), which ends the process.
/// Standard error has the message, which the report leaves out.
fn report_panics() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        print(info);
        let Some(writer) = LOG.get() else {
            return;
        };
        let thread = std::thread::current();
        let crash = Crash::new(info, env!("CARGO_PKG_VERSION"), thread.name());
        // A release has no names of functions, only addresses. Where the system
        // put the program differs in each process, and where `main` is tells.
        let main: fn() -> ExitCode = crate::main;
        let calls = format!("main: {main:p}\n{:#}", Backtrace::force_capture());
        let said = match writer.log.crash(SystemTime::now(), &crash, &calls) {
            Ok(report) => format!("a report of the crash is in {}", report.display()),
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
    if let Some(writer) = LOG.get() {
        writer.log.set_limits(limits(settings));
    }
}

const fn limits(settings: &Settings) -> Limits {
    Limits {
        age: settings.log_age,
        size: settings.log_size,
    }
}

/// Deletes old logs now and then, as long as the app runs.
pub fn delete_old(cx: &App) {
    let background = cx.background_executor().clone();
    let look = async move {
        while let Some(writer) = LOG.get() {
            if let Err(error) = writer.log.prune(SystemTime::now()) {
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
    if let Some(writer) = LOG.get() {
        let entry = Entry::new(SystemTime::now(), level, message, fields);
        // It is full only if the disk does not answer.
        let _ = writer.orders.try_send(Order::Write(entry));
    }
}

/// A folder that cannot be written fails with every entry.
fn say_once(error: &std::io::Error) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        eprintln!("pleat: cannot write the log: {error}");
    }
}
