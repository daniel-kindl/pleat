//! Pleat desktop text editor.
//!
//! Feasibility prototype (spec R-048, plan increment 4a): one window with a
//! text view over the kernel. Usage: `pleat [--safe-mode] [FILE]`. Under the benchmark
//! harness (`PLEAT_BENCH_EVENTS`), the benchmark hooks of [`bench`] run. One
//! process runs per installation: a later launch hands its file to it
//! ([`launch`]).

mod bench;
mod caret;
mod data;
mod editor;
mod launch;
mod save_target;
mod smoke;
mod startup;

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

use gpui::{App, QuitMode};

use editor::Plugins;
use startup::Startup;

fn main() -> ExitCode {
    let process_start = Instant::now();
    let mut words = std::env::args_os().skip(1).peekable();
    // Another process of Pleat asks for one picture: no window, no plugin and
    // no file of this installation.
    if words
        .next_if(|word| word == pleat_images::DECODER)
        .is_some()
    {
        return pleat_images::run_decoder(words);
    }
    let Some((safe_mode, file)) = arguments(words) else {
        eprintln!("usage: pleat [--safe-mode] [FILE]");
        return ExitCode::from(2);
    };
    // Absolute from the start: a recovery checkpoint of the document must
    // name this file even if a later launch runs in another folder.
    let mut path = file.map(|path| std::path::absolute(&path).unwrap_or(path));
    // Before anything that reads the document or writes, such as the recovery
    // store: a launch that hands its file over leaves no trace.
    let driven = ["PLEAT_SMOKE_SCRIPT", "PLEAT_BENCH_EVENTS"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    // The running process may have plugins, so safe mode needs its own.
    let requests = match launch::claim(path.as_deref(), driven || safe_mode) {
        Ok(Some(requests)) => requests,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pleat: {error}");
            return ExitCode::FAILURE;
        }
    };
    let startup = Startup::begin();
    let plugins = Plugins::at_start(safe_mode, startup.offers_safe_mode());
    let startup = Rc::new(RefCell::new(Some(startup)));
    let bench = match bench::Bench::from_env(process_start) {
        Ok(bench) => bench,
        Err(error) => {
            eprintln!("pleat: benchmark: {error}");
            return ExitCode::from(2);
        }
    };
    if let Some(bench) = &bench {
        path = bench.startup_file().or(path);
    }
    let document = match path.as_deref().map(editor::load).transpose() {
        Ok(document) => document.unwrap_or_default(),
        Err(error) => {
            let shown = path.as_deref().unwrap_or_else(|| "".as_ref()).display();
            eprintln!("pleat: cannot open {shown}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let steps = match std::env::var_os("PLEAT_SMOKE_SCRIPT") {
        Some(script) => match smoke::load(script.as_ref()) {
            Ok(steps) => Some(steps),
            Err(error) => {
                eprintln!("smoke: FAIL: {error}");
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };
    if steps.as_ref().and_then(|steps| steps.first()) == Some(&smoke::Step::Crash) {
        smoke::crash();
    }
    let smoke_run = steps.is_some();
    if smoke_run {
        smoke::start_watchdog();
    }

    let outcome: smoke::Outcome = Rc::new(RefCell::new(None));
    let start = launch::Start {
        steps,
        bench,
        outcome: Rc::clone(&outcome),
        startup: Rc::clone(&startup),
        requests,
    };
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            editor::bind_keys(cx);
            editor::end_at_quit(cx);
            cx.set_global(plugins);
            launch::open_first_window(document, path, start, cx);
        });

    // The app ended before the window was there: this is no failed start. A
    // task of the app may still hold the cell.
    drop(startup.take());

    match outcome_report(smoke_run, outcome.borrow_mut().take()) {
        Ok(Some(message)) => {
            eprintln!("{message}");
            ExitCode::SUCCESS
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Whether the user asks for safe mode, and the file to open. None if there
/// is more than one file.
fn arguments(arguments: impl Iterator<Item = OsString>) -> Option<(bool, Option<PathBuf>)> {
    let (mut safe_mode, mut file) = (false, None);
    for argument in arguments {
        if argument == "--safe-mode" {
            safe_mode = true;
        } else if file.replace(PathBuf::from(argument)).is_some() {
            return None;
        }
    }
    Some((safe_mode, file))
}

/// What pleat reports when the app ends: a message on success, if any, or a
/// failure. A failure to open the window fails every run; a smoke run fails
/// unless its script reached the end.
fn outcome_report(
    smoke_run: bool,
    outcome: Option<Result<String, String>>,
) -> Result<Option<String>, String> {
    match (smoke_run, outcome) {
        (true, Some(Ok(compositor))) => Ok(Some(format!("smoke: passed ({compositor})"))),
        (true, Some(Err(message))) => Err(format!("smoke: FAIL: {message}")),
        (true, None) => Err("smoke: FAIL: pleat quit before the script ended".to_owned()),
        (false, Some(Err(message))) => Err(format!("pleat: {message}")),
        (false, _) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::{arguments, outcome_report};

    #[test]
    fn safe_mode_is_asked_for_before_or_after_the_file() {
        let parse = |given: &[&str]| arguments(given.iter().map(Into::into));
        assert_eq!(parse(&[]), Some((false, None)));
        assert_eq!(parse(&["--safe-mode"]), Some((true, None)));
        let file = || Some("a.txt".into());
        assert_eq!(parse(&["a.txt"]), Some((false, file())));
        assert_eq!(parse(&["--safe-mode", "a.txt"]), Some((true, file())));
        assert_eq!(parse(&["a.txt", "--safe-mode"]), Some((true, file())));
        assert_eq!(parse(&["a.txt", "b.txt"]), None);
    }

    #[test]
    fn a_window_that_did_not_open_fails_every_run() {
        let failed = || Some(Err("cannot open the window: no display".to_owned()));
        assert_eq!(
            outcome_report(false, failed()),
            Err("pleat: cannot open the window: no display".to_owned())
        );
        assert_eq!(
            outcome_report(true, failed()),
            Err("smoke: FAIL: cannot open the window: no display".to_owned())
        );
    }

    #[test]
    fn a_smoke_run_passes_only_at_the_end_of_its_script() {
        assert_eq!(
            outcome_report(true, Some(Ok("X11".to_owned()))),
            Ok(Some("smoke: passed (X11)".to_owned()))
        );
        assert_eq!(
            outcome_report(true, None),
            Err("smoke: FAIL: pleat quit before the script ended".to_owned())
        );
        assert_eq!(outcome_report(false, None), Ok(None));
    }
}
