//! One process per installation (plan increment 8f, spec R-047): the first
//! launch runs, and opens the files of the later ones in the window used last.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AsyncApp, Context, Window, WindowBounds, WindowHandle, WindowOptions, prelude::*, px, size,
};
use pleat_instance::{Endpoint, Error, Launch, Request, Server};

use crate::config::Config;
use crate::editor::{self, Editor, Recovery, Shell, offer_edits};
use crate::session::{Store, WindowState, one_tab_each};
use crate::startup::Startup;
use crate::strings;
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
    /// None if this process has no session.
    pub session: Option<Store>,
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
        .map_err(|error| strings::cannot_find_installation(&error))?;
    let server = if own_process {
        endpoint
            .claim()
            .map_err(|error| error.to_string())?
            .ok_or(strings::ALREADY_RUNS)?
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
        .map_err(|error| strings::cannot_wait_for_launches(&error))
}

/// The folder of the program, with links resolved.
fn installation() -> std::io::Result<PathBuf> {
    let program = std::fs::canonicalize(std::env::current_exe()?)?;
    program
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| std::io::Error::other(strings::PROGRAM_FOLDER_UNKNOWN))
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

/// Opens the windows of the last session with `document`, or a window with it
/// alone, and then the files of later launches.
pub fn open_first_window(
    document: editor::Document,
    path: Option<PathBuf>,
    start: Start,
    cx: &mut App,
) {
    crate::theme::start(cx);
    if start.steps.is_some() {
        editor::file_picker::script(cx);
    }
    let Start {
        steps,
        bench,
        outcome,
        startup,
        session,
        requests,
    } = start;
    let (windows, keeping) = session
        .map(Store::split)
        .map_or_default(|(session, keeping)| (session.windows, Some(keeping)));
    cx.spawn(async move |cx| {
        let opened = open_windows(windows, document, path, bench, cx).await;
        // Not before: a start that fails between two windows leaves the file as
        // it is.
        if let (Ok(_), Some(keeping)) = (&opened, keeping) {
            cx.update(|cx| keeping.start(cx));
        }
        let result = match opened {
            Ok(handle) => handle.update(cx, |shell, window, cx| {
                offer_edits(&shell.editor().clone(), cx);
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
            crate::log::error("cannot open the window", &[]);
            *outcome.borrow_mut() = Some(Err(strings::cannot_open_window(&error)));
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

/// Opens the windows of the last session, one after the other, so that the one
/// used last is in front, and shows `document` there. Gives the window that the
/// user sees.
async fn open_windows(
    mut windows: Vec<WindowState>,
    document: editor::Document,
    path: Option<PathBuf>,
    bench: Option<bench::Bench>,
    cx: &mut AsyncApp,
) -> gpui::Result<WindowHandle<Shell>> {
    let launched = one_tab_each(&mut windows, path.as_deref());
    let mut document = Some(document);
    let mut last = None;
    for (index, state) in windows.into_iter().enumerate() {
        let active = launched
            .filter(|launched| launched.window == index)
            .and_then(|launched| {
                let document = document.take();
                // A tab of the session says that its file is gone.
                document.filter(|document| launched.is_new || document.is_file())
            });
        let opening = cx.update(|cx| {
            let bounds = state.window_bounds(cx);
            open_shell(bounds, cx, |window, cx| {
                Shell::restore(state, active, window, cx)
            })
        });
        last = Some(opening.await?);
    }
    let Some(last) = last else {
        let document = document.unwrap_or_default();
        let opening = cx.update(|cx| open_window(document, path, bench, cx));
        return opening.await;
    };
    let Some(path) = path else {
        return Ok(last);
    };
    Ok(cx.update(|cx| {
        show_open(&path, cx);
        editor::last_used(cx).unwrap_or(last)
    }))
}

/// Shows the tab that has `file` open, if there is one.
fn show_open(file: &Path, cx: &mut App) -> bool {
    let shown = editor::document_showing(file, None, cx);
    shown.is_some_and(|(window, document)| editor::show_in(window, document, cx))
}

/// Ends the start when the window has drawn a frame.
fn ready_when_drawn(startup: Rc<RefCell<Option<Startup>>>, window: &Window) {
    window.on_next_frame(move |window, cx| {
        if window.frames_drawn() == 0 {
            window.refresh();
            ready_when_drawn(startup, window);
        } else if let Some(startup) = startup.take() {
            startup.ready();
            crate::log::delete_old(cx);
        }
    });
}

/// Opens a window that shows `document`.
fn open_window(
    document: editor::Document,
    path: Option<PathBuf>,
    bench: Option<bench::Bench>,
    cx: &mut App,
) -> impl Future<Output = gpui::Result<WindowHandle<Shell>>> + use<> {
    let recovery = Recovery::start(Config::settings(cx).recovery_cap);
    let bounds = WindowBounds::centered(None, size(px(900.), px(650.)), cx);
    open_shell(bounds, cx, move |window, cx| {
        let shell = Shell::new(window, cx, |tools, cx| {
            Editor::new(document, path, recovery, tools, cx)
        });
        if let Some(bench) = bench {
            bench.start(shell.editor().clone(), window, cx);
        }
        shell
    })
}

/// Opens a window with the view that `make` makes.
fn open_shell<Make>(
    bounds: WindowBounds,
    cx: &mut App,
    make: Make,
) -> impl Future<Output = gpui::Result<WindowHandle<Shell>>> + use<Make>
where
    Make: FnOnce(&mut Window, &mut Context<Shell>) -> Shell + 'static,
{
    let options = WindowOptions {
        window_bounds: Some(bounds),
        ..WindowOptions::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let mut shell = make(window, cx);
            shell.watch(window, cx);
            shell
        })
    })
}

/// Opens a window with an untitled document.
pub fn open_new_window(cx: &mut App) {
    let opening = open_window(editor::Document::default(), None, None, cx);
    cx.spawn(async move |_| {
        if let Err(error) = opening.await {
            eprintln!("pleat: {}", strings::cannot_open_window(&error));
            crate::log::error("cannot open the window", &[]);
        }
    })
    .detach();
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
            failures.push(strings::cannot_open_at_launch(&file.display(), &error));
        }
    }
    Some(if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    })
}

/// Shows the tab that has `file` open, with its edits, or opens one in the
/// window used last.
async fn open_file(file: &Path, cx: &mut AsyncApp) -> Result<(), String> {
    if cx.update(|cx| show_open(file, cx)) {
        cx.update(|cx| cx.activate(true));
        return Ok(());
    }
    // As at startup: a file that does not exist is a new document.
    let document = editor::load(file).map_err(|error| error.to_string())?;
    let window = cx.update(|cx| editor::last_used(cx));
    if let Some(window) = window {
        let path = file.to_path_buf();
        return cx.update(|cx| {
            window
                .update(cx, |shell, window, cx| {
                    window.activate_window();
                    shell.open_document(document, path, window, cx);
                })
                .map_err(|error| format!("{error:#}"))?;
            cx.activate(true);
            Ok(())
        });
    }
    // Only Compare windows are left.
    let opening = cx.update(|cx| open_window(document, Some(file.to_path_buf()), None, cx));
    opening.await.map_err(|error| format!("{error:#}"))?;
    cx.update(|cx| cx.activate(true));
    Ok(())
}
