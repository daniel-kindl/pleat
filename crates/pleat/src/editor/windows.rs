//! The editor's windows in one process (plan increment 8f, spec R-047): a
//! file has one window, and so one buffer, whichever way it is opened. Two
//! buffers of one file would overwrite each other's edits.

use std::path::{Path, PathBuf};

use gpui::{AnyWindowHandle, App, Context, Window, WindowHandle};
use pleat_files::external::canonical;

use super::{Editor, Shell};

/// The window whose document is the file at `path`, whatever its spelling,
/// other than `except`. A Compare window does not count: it shows the file
/// as it is on disk and saves nothing.
pub fn window_showing(
    path: &Path,
    except: Option<AnyWindowHandle>,
    cx: &App,
) -> Option<WindowHandle<Shell>> {
    let wanted = canonical(path);
    cx.windows()
        .into_iter()
        .filter(|&handle| Some(handle) != except)
        .filter_map(|handle| handle.downcast::<Shell>())
        .find(|handle| {
            handle.read(cx).is_ok_and(|shell| {
                let editor = shell.editor().read(cx);
                !editor.comparison && editor.path().is_some_and(|path| canonical(path) == wanted)
            })
        })
}

impl Editor {
    /// The other window that shows the file at `path`, if any.
    pub(super) fn other_window_showing(
        path: &Path,
        window: &Window,
        cx: &App,
    ) -> Option<WindowHandle<Shell>> {
        window_showing(path, Some(window.window_handle()), cx)
    }

    /// Whether the text may be saved to `path`: not over a file that another
    /// window has open. Says so if not.
    pub(super) fn refuse_open_elsewhere(
        &mut self,
        path: &Path,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Also for the document's own path, which a link or a new folder may
        // have led to the other window's file since it was opened.
        if Self::other_window_showing(path, window, cx).is_none() {
            return false;
        }
        self.report(
            format!(
                "Not saved: {} is open in another window. Ctrl+Shift+S: save as",
                path.display()
            ),
            cx,
        );
        true
    }

    /// Saves to `path` as if the Save As dialog had picked it, for the smoke
    /// driver.
    pub fn save_as_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.write_to(path, self.target.format(), true, window, cx);
    }
}
