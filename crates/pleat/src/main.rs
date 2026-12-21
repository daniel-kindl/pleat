//! Pleat desktop text editor.
//!
//! Feasibility prototype (spec R-048, plan increment 4a): one window with a
//! text view over the kernel. Usage: `pleat [FILE]`. Under the benchmark
//! harness (`PLEAT_BENCH_EVENTS`), the benchmark hooks of [`bench`] run.

mod bench;
mod caret;
mod editor;
mod save_target;
mod smoke;

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

use gpui::{App, Bounds, Focusable, QuitMode, WindowBounds, WindowOptions, prelude::*, px, size};

use crate::editor::Editor;

fn main() -> ExitCode {
    let process_start = Instant::now();
    let mut arguments = std::env::args_os().skip(1);
    // Absolute from the start: a recovery checkpoint of the document must
    // name this file even if a later launch runs in another folder.
    let mut path = arguments
        .next()
        .map(PathBuf::from)
        .map(|path| std::path::absolute(&path).unwrap_or(path));
    if arguments.next().is_some() {
        eprintln!("usage: pleat [FILE]");
        return ExitCode::from(2);
    }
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
    let smoke_run = steps.is_some();
    if smoke_run {
        smoke::start_watchdog();
    }

    let outcome: smoke::Outcome = Rc::new(RefCell::new(None));
    let app_outcome = Rc::clone(&outcome);
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            editor::bind_keys(cx);
            open_window(document, path, steps, bench, app_outcome, cx);
        });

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

fn open_window(
    document: editor::Document,
    path: Option<PathBuf>,
    steps: Option<Vec<smoke::Step>>,
    bench: Option<bench::Bench>,
    outcome: smoke::Outcome,
    cx: &mut App,
) {
    let bounds = Bounds::centered(None, size(px(900.), px(650.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..WindowOptions::default()
    };
    let opening = cx.open_window(options, |window, cx| {
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(document, path, editor::Recovery::start(), cx);
            editor.watch(window, cx);
            editor
        });
        window.set_window_title(&editor.read(cx).title());
        // Focus before the first frame, so that frame accepts input.
        window.focus(&editor.focus_handle(cx), cx);
        if let Some(bench) = bench {
            bench.start(editor.clone(), window, cx);
        }
        editor
    });
    cx.spawn(async move |cx| {
        let result = match opening.await {
            Ok(handle) => handle.update(cx, |_, window, cx| {
                if let Some(steps) = steps {
                    smoke::start(steps, cx.entity(), Rc::clone(&outcome), window);
                }
            }),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            *outcome.borrow_mut() = Some(Err(format!("cannot open the window: {error:#}")));
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    cx.activate(true);
}

#[cfg(test)]
mod tests {
    use super::outcome_report;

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
