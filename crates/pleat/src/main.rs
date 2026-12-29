//! Pleat desktop text editor.
//!
//! Feasibility prototype (spec R-048, plan increment 4a): one window with a
//! text view over the kernel. Usage: [`strings::USAGE`];
//! `docs/configuration.md` lists the keys. Under the benchmark harness
//! (`PLEAT_BENCH_EVENTS`), the benchmark hooks of [`bench`] run. One process
//! runs per installation: a later launch hands its file to it ([`launch`]).

mod bench;
mod caret;
mod config;
mod data;
mod editor;
mod follow;
mod launch;
mod log;
mod plugin_data;
mod save_target;
mod session;
mod smoke;
mod startup;
mod synthetic;
mod theme;
mod verify;

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

use gpui::{App, QuitMode};

use config::Config;
use editor::{Document, Plugins};
use log::Field;
use pleat_config::Settings;
use pleat_strings::shell as strings;
use startup::Startup;

fn main() -> ExitCode {
    let code = run();
    log::finish();
    log::no_fault();
    code
}

/// Starts the log, except in a read-only installation: that keeps none, also if only
/// their folder takes files. Then reads the configuration.
fn log_and_configuration(startup: &Startup, flags: Vec<String>) -> Config {
    if !startup.read_only().0 {
        log::start();
    }
    startup.log_problem();
    let config = Config::at_start(flags);
    log::keep(config.current());
    config
}

fn run() -> ExitCode {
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
    let Arguments {
        safe_mode,
        settings: flags,
        file,
        verify,
    } = match arguments(words) {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("pleat: {error}\nusage: {}", strings::USAGE);
            return ExitCode::from(2);
        }
    };
    // Before anything that looks for a running Pleat or writes.
    if verify {
        return verify::run();
    }
    // Absolute from the start: a recovery checkpoint of the document must
    // name this file even if a later launch runs in another folder.
    let mut path = file.map(|path| std::path::absolute(&path).unwrap_or(path));
    // Before anything that reads the document or writes, such as the recovery
    // store: a launch that hands its file over leaves no trace.
    let driven = ["PLEAT_SMOKE_SCRIPT", "PLEAT_BENCH_EVENTS"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    // The running process may have plugins and other settings, so safe mode and
    // a flag need their own.
    let own_process = driven || safe_mode || !flags.is_empty();
    let requests = match launch::claim(path.as_deref(), own_process) {
        Ok(Some(requests)) => requests,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pleat: {error}");
            return ExitCode::FAILURE;
        }
    };
    let startup = Startup::begin();
    let read_only = startup.read_only();
    let config = log_and_configuration(&startup, flags);
    let is_safe = safe_mode || startup.offers_safe_mode();
    let plugins = Plugins::at_start(safe_mode, startup.offers_safe_mode());
    let startup = Rc::new(RefCell::new(Some(startup)));
    let bench = match bench::Bench::from_env(process_start) {
        Ok(bench) => bench,
        Err(error) => {
            eprintln!("pleat: benchmark: {error}");
            return ExitCode::from(2);
        }
    };
    // A session that Pleat cannot start with must not come back in safe mode. The
    // file then stays as it is.
    let keeps = !is_safe && bench.is_none();
    let session = keeps.then(|| session::Store::at_start(driven)).flatten();
    let folders = keeps.then(|| session::Folders::at_start(driven)).flatten();
    let plugin_data = plugin_data::PluginData::at_start(driven, read_only);
    if let Some(bench) = &bench {
        path = bench.startup_file().or(path);
    }
    let Some(document) = document_at_start(path.as_deref()) else {
        return ExitCode::FAILURE;
    };
    let steps = match smoke::begin() {
        Ok(steps) => steps,
        Err(error) => {
            eprintln!("smoke: FAIL: {error}");
            return ExitCode::FAILURE;
        }
    };
    let smoke_run = steps.is_some();

    let outcome: smoke::Outcome = Rc::new(RefCell::new(None));
    let start = launch::Start {
        steps,
        bench,
        outcome: Rc::clone(&outcome),
        startup: Rc::clone(&startup),
        session,
        requests,
    };
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            editor::bind_keys(cx);
            editor::end_at_quit(cx);
            config::follow(config, cx);
            cx.set_global(plugins);
            cx.set_global(read_only);
            cx.set_global(plugin_data);
            if let Some(folders) = folders {
                folders.keep(cx);
            }
            launch::open_first_window(document, path, start, cx);
        });

    // The app ended before the window was there: this is no failed start. A
    // task of the app may still hold the cell.
    drop(startup.take());

    end(smoke_run, outcome.borrow_mut().take())
}

/// Says how the app ended, and gives the status for it.
fn end(smoke_run: bool, outcome: Option<Result<String, String>>) -> ExitCode {
    match outcome_report(smoke_run, outcome) {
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

/// The document of the first window, unless its file cannot be read.
fn document_at_start(path: Option<&Path>) -> Option<Document> {
    let Some(path) = path else {
        return Some(Document::default());
    };
    let document = editor::load(path);
    if let Err(error) = &document {
        eprintln!("pleat: cannot open {}: {error}", path.display());
        let fields = [("file", Field::Path(path)), ("error", Field::Io(error))];
        log::error("cannot open a file", &fields);
    }
    document.ok()
}

/// What the user asks for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Arguments {
    safe_mode: bool,
    /// The settings for this process alone, each `<key>=<value>` and valid.
    settings: Vec<String>,
    /// The file to open.
    file: Option<PathBuf>,
    /// Check the files of this installation and do nothing else.
    verify: bool,
}

/// Reads the words after the program, or says what is wrong with them.
fn arguments(mut words: impl Iterator<Item = OsString>) -> Result<Arguments, String> {
    let mut arguments = Arguments::default();
    while let Some(word) = words.next() {
        if word == "--verify" {
            arguments.verify = true;
        } else if word == "--safe-mode" {
            arguments.safe_mode = true;
        } else if word == "--set" {
            let setting = words.next().ok_or(strings::NO_SETTING)?;
            let setting = setting
                .into_string()
                .map_err(|setting| strings::setting_not_utf_8(&setting.display()))?;
            // Whether it is valid does not depend on the other settings.
            Settings::default()
                .set(&setting)
                .map_err(|error| strings::wrong_setting(&error))?;
            arguments.settings.push(setting);
        } else if arguments.file.replace(PathBuf::from(word)).is_some() {
            return Err(strings::MORE_THAN_ONE_FILE.to_owned());
        }
    }
    let others = arguments.safe_mode || !arguments.settings.is_empty() || arguments.file.is_some();
    if arguments.verify && others {
        return Err(strings::VERIFY_ALONE.to_owned());
    }
    Ok(arguments)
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
    use super::{Arguments, arguments, outcome_report};

    fn parse(given: &[&str]) -> Result<Arguments, String> {
        arguments(given.iter().map(Into::into))
    }

    #[test]
    fn safe_mode_is_asked_for_before_or_after_the_file() {
        let expected = |safe_mode, file: Option<&str>| {
            Ok(Arguments {
                safe_mode,
                file: file.map(Into::into),
                ..Arguments::default()
            })
        };
        assert_eq!(parse(&[]), expected(false, None));
        assert_eq!(parse(&["--safe-mode"]), expected(true, None));
        assert_eq!(parse(&["a.txt"]), expected(false, Some("a.txt")));
        for given in [["--safe-mode", "a.txt"], ["a.txt", "--safe-mode"]] {
            assert_eq!(parse(&given), expected(true, Some("a.txt")));
        }
        assert!(parse(&["a.txt", "b.txt"]).is_err());
    }

    #[test]
    fn verify_is_asked_for_alone() {
        let verify = Arguments {
            verify: true,
            ..Arguments::default()
        };
        assert_eq!(parse(&["--verify"]), Ok(verify));
        for given in [
            &["--verify", "a.txt"][..],
            &["a.txt", "--verify"],
            &["--verify", "--safe-mode"],
            &["--set", "files.autosave=true", "--verify"],
        ] {
            assert!(parse(given).is_err(), "{given:?}");
        }
    }

    #[test]
    fn each_setting_is_taken_in_its_order_and_a_wrong_one_is_refused() {
        let (first, second) = ("files.autosave=true", "recovery.cap=2");
        let expected = Arguments {
            settings: vec![first.to_owned(), second.to_owned()],
            file: Some("a.txt".into()),
            ..Arguments::default()
        };
        let given = ["--set", first, "a.txt", "--set", second];
        assert_eq!(parse(&given), Ok(expected));
        // A key of a later Pleat gives a warning.
        assert!(parse(&["--set", "files.later=1"]).is_ok());
        for wrong in [
            &["--set"][..],
            &["--set", "a.txt"],
            &["--set", "recovery.cap=0"],
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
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
