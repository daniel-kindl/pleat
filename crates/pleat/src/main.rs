//! Pleat desktop text editor.
//!
//! Feasibility prototype (spec R-048, plan increment 4a): one window with a
//! text view over the kernel. Usage: `pleat [FILE]`.

mod editor;
mod smoke;

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use gpui::{App, Bounds, Focusable, QuitMode, WindowBounds, WindowOptions, prelude::*, px, size};

use crate::editor::Editor;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let path = arguments.next().map(PathBuf::from);
    if arguments.next().is_some() {
        eprintln!("usage: pleat [FILE]");
        return ExitCode::from(2);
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
            open_window(buffer, path, steps, app_outcome, cx);
        });

    if !smoke_run {
        return ExitCode::SUCCESS;
    }
    match outcome.borrow_mut().take() {
        Some(Ok(compositor)) => {
            eprintln!("smoke: passed ({compositor})");
            ExitCode::SUCCESS
        }
        Some(Err(message)) => {
            eprintln!("smoke: FAIL: {message}");
            ExitCode::FAILURE
        }
        None => {
            eprintln!("smoke: FAIL: pleat quit before the script ended");
            ExitCode::FAILURE
        }
    }
}

fn open_window(
    buffer: pleat_kernel::Buffer,
    path: Option<PathBuf>,
    steps: Option<Vec<smoke::Step>>,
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
        editor
    });
    cx.spawn(async move |cx| {
        let result = match opening.await {
            Ok(handle) => handle.update(cx, |editor, window, cx| {
                window.focus(&editor.focus_handle(cx), cx);
                if let Some(steps) = steps {
                    smoke::start(steps, cx.entity(), Rc::clone(&outcome), window);
                }
            }),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            eprintln!("pleat: cannot open the window: {error:#}");
            *outcome.borrow_mut() = Some(Err(format!("cannot open the window: {error:#}")));
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    cx.activate(true);
}
