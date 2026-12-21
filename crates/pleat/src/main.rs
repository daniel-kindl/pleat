//! Pleat desktop text editor.
//!
//! Feasibility prototype (spec R-048, plan increment 4a): one window with a
//! text view over the kernel. Usage: `pleat [FILE]`. Under the benchmark
//! harness (`PLEAT_BENCH_EVENTS`), the benchmark hooks of [`bench`] run.

mod bench;
mod caret;
mod editor;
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
    if let Some(probe) = std::env::var_os("PLEAT_SIZE_PROBE") {
        let bytes = std::fs::read(probe).unwrap_or_default();
        let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
        detector.feed(&bytes, true);
        let guess = detector.guess(None, chardetng::Utf8Detection::Allow);
        let mut total = guess.decode(&bytes).0.len();
        for encoding in [encoding_rs::WINDOWS_1252, encoding_rs::SHIFT_JIS, encoding_rs::GB18030, encoding_rs::EUC_KR, encoding_rs::UTF_16LE, encoding_rs::UTF_16BE] {
            let text = encoding.decode_without_bom_handling(&bytes).0;
            let mut encoder = encoding.new_encoder();
            let mut out = vec![0u8; text.len() * 4 + 16];
            let (_, _, written) = encoder.encode_from_utf8_without_replacement(&text, &mut out, true);
            total += written;
        }
        println!("{total}");
        return ExitCode::SUCCESS;
    }
    let mut arguments = std::env::args_os().skip(1);
    let mut path = arguments.next().map(PathBuf::from);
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
    let buffer = match path.as_deref().map(editor::load).transpose() {
        Ok(buffer) => buffer.unwrap_or_default(),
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
            open_window(buffer, path, steps, bench, app_outcome, cx);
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
    buffer: pleat_kernel::Buffer,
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
        let editor = cx.new(|cx| Editor::new(buffer, path, cx));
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
