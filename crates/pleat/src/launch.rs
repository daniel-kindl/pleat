//! One process per installation (plan increment 8f, spec R-047): the first
//! launch runs, and opens the files of the later ones in its windows.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AsyncApp, Bounds, Focusable, Window, WindowBounds, WindowHandle, WindowOptions,
    prelude::*, px, size,
};
use pleat_instance::{Endpoint, Error, Launch, Request, Server};

use crate::config::Config;
use crate::editor::{self, Editor, Recovery};
use crate::startup::Startup;
use crate::{bench, smoke};

/// How long a launch waits for the running process to open its file.
const LIMIT: Duration = Duration::from_secs(10);

/// The requests of later launches, in the order they came.
pub type Requests = async_channel::Receiver<Request>;

/// What the first window needs besides its document.
pub struct Start {
    pub steps: Option<Vec<smoke::Step>>,
    pub bench: Option<bench::Bench>,
    pub outcome: smoke::Outcome,
    /// Until the window is there.
    pub startup: Rc<RefCell<Option<Startup>>>,
    pub requests: Requests,
}

/// Becomes the running process of this installation, or hands `file` to the
/// one that runs: then None, and this launch is done. A launch about its
/// `own_process`, as in safe mode, of the smoke suite or of the benchmark,
/// never hands over.
///
/// # Errors
///
/// Fails when the file could not be opened there, and when nothing tells
/// whether it was. Such a launch must not run: a second process would not
/// know of the first one's edits.
pub fn claim(file: Option<&Path>, own_process: bool) -> Result<Option<Requests>, String> {
    let endpoint = installation()
        .and_then(|folder| Endpoint::of(&folder))
        .map_err(|error| format!("cannot find the installation: {error}"))?;
    let server = if own_process {
        endpoint
            .claim()
            .map_err(|error| error.to_string())?
            .ok_or("Pleat already runs from this installation: close it first")?
    } else {
        let files: Vec<PathBuf> = file.map(Path::to_path_buf).into_iter().collect();
        match endpoint.launch(&files, LIMIT) {
            Ok(Launch::First(server)) => server,
            Ok(Launch::Forwarded) => return Ok(None),
            Err(Error::Refused(message)) => return Err(message),
            Err(error) => return Err(error.to_string()),
        }
    };
    serve(server)
        .map(Some)
        .map_err(|error| format!("cannot wait for later launches: {error}"))
}

/// The folder of the program, with links resolved.
fn installation() -> std::io::Result<PathBuf> {
    let program = std::fs::canonicalize(std::env::current_exe()?)?;
    program
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| std::io::Error::other("the program's folder is unknown"))
}

fn serve(server: Server) -> std::io::Result<Requests> {
    let (sender, requests) = async_channel::unbounded();
    server.serve(move |request| {
        // It fails once the app has ended. The request is dropped then, so
        // its launch tries again and runs itself.
        sender.try_send(request).ok();
    })?;
    Ok(requests)
}

/// Opens the first window, and then the files of later launches.
pub fn open_first_window(
    document: editor::Document,
    path: Option<PathBuf>,
    start: Start,
    cx: &mut App,
) {
    crate::theme::start(cx);
    let Start {
        steps,
        bench,
        outcome,
        startup,
        requests,
    } = start;
    let opening = open_window(
        document,
        path,
        Recovery::start(Config::settings(cx).recovery_cap),
        bench,
        cx,
    );
    cx.spawn(async move |cx| {
        let result = match opening.await {
            Ok(handle) => handle.update(cx, |_, window, cx| {
                ready_when_drawn(Rc::clone(&startup), window);
                if let Some(steps) = steps {
                    smoke::start(steps, cx.entity(), Rc::clone(&outcome), window);
                }
            }),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            if let Some(startup) = startup.take() {
                startup.failed();
            }
            *outcome.borrow_mut() = Some(Err(format!("cannot open the window: {error:#}")));
            cx.update(|cx| cx.quit());
            return;
        }
        // One at a time, so two launches with one file give one window.
        while let Ok(request) = requests.recv().await {
            if let Some(result) = open_files(&request.files, cx).await {
                request.answer(result);
            }
        }
    })
    .detach();
    cx.activate(true);
}

/// Ends the start when the window has drawn a frame.
fn ready_when_drawn(startup: Rc<RefCell<Option<Startup>>>, window: &Window) {
    window.on_next_frame(move |window, _| {
        if window.frames_drawn() == 0 {
            window.refresh();
            ready_when_drawn(startup, window);
        } else if let Some(startup) = startup.take() {
            startup.ready();
        }
    });
}

/// Opens a window that shows `document`.
fn open_window(
    document: editor::Document,
    path: Option<PathBuf>,
    recovery: Recovery,
    bench: Option<bench::Bench>,
    cx: &mut App,
) -> impl Future<Output = gpui::Result<WindowHandle<Editor>>> + use<> {
    let bounds = Bounds::centered(None, size(px(900.), px(650.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..WindowOptions::default()
    };
    cx.open_window(options, |window, cx| {
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(document, path, recovery, cx);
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
    })
}

/// Opens the files of a later launch, or shows a window when there are none.
/// None when the app is ending, and cannot: its last window closed.
async fn open_files(files: &[PathBuf], cx: &mut AsyncApp) -> Option<Result<(), String>> {
    if cx.update(|cx| cx.windows().is_empty()) {
        return None;
    }
    if files.is_empty() {
        cx.update(|cx| {
            let window = cx.active_window().or_else(|| cx.windows().first().copied());
            if let Some(window) = window {
                window
                    .update(cx, |_, window, _| window.activate_window())
                    .ok();
            }
            cx.activate(true);
        });
    }
    let mut failures = Vec::new();
    for file in files {
        if let Err(error) = open_file(file, cx).await {
            failures.push(format!("cannot open {}: {error}", file.display()));
        }
    }
    Some(if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    })
}

/// Shows the window that has `file` open, with its edits, or opens one.
async fn open_file(file: &Path, cx: &mut AsyncApp) -> Result<(), String> {
    let shown = cx.update(|cx| {
        let window = editor::window_showing(file, None, cx)?;
        window
            .update(cx, |_, window, _| window.activate_window())
            .ok()?;
        cx.activate(true);
        Some(())
    });
    if shown.is_some() {
        return Ok(());
    }
    // As at startup: a file that does not exist is a new document.
    let document = editor::load(file).map_err(|error| error.to_string())?;
    let opening = cx.update(|cx| {
        let path = Some(file.to_path_buf());
        // The first window offers what a crash left.
        let recovery = Recovery::start_without_offers(Config::settings(cx).recovery_cap);
        open_window(document, path, recovery, None, cx)
    });
    opening.await.map_err(|error| format!("{error:#}"))?;
    cx.update(|cx| cx.activate(true));
    Ok(())
}
