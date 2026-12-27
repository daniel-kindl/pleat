//! The log of this process (spec R-040, plan increment 14a). Standard error
//! has the full text of what went wrong. The log has the same without what a
//! plugin, a document or a setting can put in such a text.

use std::backtrace::Backtrace;
use std::io::Write as _;
use std::process::ExitCode;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use gpui::App;
use pleat_config::Settings;
use pleat_logs::{Crash, Level, Limits, Log};
use pleat_plugins::{Diagnostic, PluginError};

pub use pleat_logs::Field;

/// Names the folder in place of `logs/`.
const FOLDER_ENV: &str = "PLEAT_LOG_DIR";

/// How often old logs are looked for.
const LOOK: Duration = Duration::from_hours(1);

/// What an entry says besides its message.
type Fields<'a> = &'a [(&'static str, Field<'a>)];

static LOG: OnceLock<Log> = OnceLock::new();

/// From now on, this process has a log. Nothing is written yet.
pub fn start() {
    match crate::data::installed(FOLDER_ENV, "logs".as_ref()) {
        Ok(folder) => {
            let limits = limits(&Settings::default());
            LOG.get_or_init(|| Log::new(folder, std::process::id(), limits));
            report_panics();
        }
        Err(error) => eprintln!("pleat: there is no log: {error}"),
    }
}

/// Writes a report of a panic (plan increment 14b), which ends the process.
/// Standard error has the message, which the report leaves out.
fn report_panics() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        print(info);
        let Some(log) = LOG.get() else {
            return;
        };
        let thread = std::thread::current();
        let crash = Crash::new(info, env!("CARGO_PKG_VERSION"), thread.name());
        // A release has no names of functions, only addresses. Where the system
        // put the program differs in each process, and where `main` is tells.
        let main: fn() -> ExitCode = crate::main;
        let calls = format!("main: {main:p}\n{:#}", Backtrace::force_capture());
        let said = match log.crash(SystemTime::now(), &crash, &calls) {
            Ok(report) => format!("a report of the crash is in {}", report.display()),
            Err(error) => format!("cannot write a report of the crash: {error}"),
        };
        // `eprintln` panics when nobody reads it any more, and a panic in here
        // hides the first one.
        let _ = writeln!(std::io::stderr(), "pleat: {said}");
    }));
}

/// The user wants this much of the logs. The next look applies it.
pub fn keep(settings: &Settings) {
    if let Some(log) = LOG.get() {
        log.set_limits(limits(settings));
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
        while let Some(log) = LOG.get() {
            if let Err(error) = log.prune(SystemTime::now()) {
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

/// A command of a plugin failed.
pub fn command_failed(id: &str, failure: &PluginError) {
    let mut fields = vec![("command", Field::Name(id))];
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
    if let Some(log) = LOG.get()
        && let Err(error) = log.write(SystemTime::now(), level, message, fields)
    {
        say_once(&error);
    }
}

/// A folder that cannot be written fails with every entry.
fn say_once(error: &std::io::Error) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        eprintln!("pleat: cannot write the log: {error}");
    }
}
