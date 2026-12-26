//! The documents that are open in this process (plan increments 8f and 12f2,
//! spec R-047): a file has one tab, and so one buffer, whichever way it is
//! opened. Two buffers of one file would overwrite each other's edits.

use std::path::{Path, PathBuf};

use gpui::{AnyWindowHandle, App, Context, Entity, EntityId, Global, WeakEntity, Window};
use pleat_files::external::canonical;

use super::{Editor, Shell};

/// The documents of all windows. A window cannot be read while it is updated,
/// so a document would not find its neighbors through it.
#[derive(Default)]
struct Open(Vec<(AnyWindowHandle, WeakEntity<Editor>)>);

impl Global for Open {}

/// Notes a new document of `window`.
pub(super) fn register(editor: &Entity<Editor>, window: &Window, cx: &mut App) {
    let open = &mut cx.default_global::<Open>().0;
    open.retain(|(_, editor)| editor.upgrade().is_some());
    open.push((window.window_handle(), editor.downgrade()));
}

/// Forgets a document whose tab closed: something may hold it a little longer.
pub(super) fn unregister(document: EntityId, cx: &mut App) {
    let open = &mut cx.default_global::<Open>().0;
    open.retain(|(_, editor)| editor.entity_id() != document);
}

/// All open documents with their windows. One of a closed window can live a
/// little longer than the window: the user has chosen to close it, so it is not
/// open.
pub(super) fn documents(cx: &App) -> Vec<(AnyWindowHandle, Entity<Editor>)> {
    let windows = cx.windows();
    let open = cx.try_global::<Open>().into_iter().flat_map(|open| &open.0);
    open.filter(|(window, _)| windows.contains(window))
        .filter_map(|(window, editor)| Some((*window, editor.upgrade()?)))
        .collect()
}

/// The document of the file at `path`, whatever its spelling, other than
/// `except`, and its window. One of a Compare window does not count: it shows
/// the file as it is on disk and saves nothing.
pub fn document_showing(
    path: &Path,
    except: Option<EntityId>,
    cx: &App,
) -> Option<(AnyWindowHandle, EntityId)> {
    let wanted = canonical(path);
    let others = documents(cx).into_iter();
    let mut others = others.filter(|(_, editor)| Some(editor.entity_id()) != except);
    others.find_map(|(window, editor)| {
        let document = editor.read(cx);
        let is_shown = !document.comparison
            && document
                .path()
                .is_some_and(|path| canonical(path) == wanted);
        is_shown.then(|| (window, editor.entity_id()))
    })
}

/// Brings `window` to the front with the tab of `document`.
pub fn show_in(window: AnyWindowHandle, document: EntityId, cx: &mut App) -> bool {
    let shown = window.update(cx, |root, window, cx| {
        window.activate_window();
        let shell = root.downcast::<Shell>().ok()?;
        Some(shell.update(cx, |shell, cx| shell.show_document(document, window, cx)))
    });
    shown.is_ok_and(|shown| shown == Some(true))
}

impl Editor {
    /// Where the file at `path` is open besides here, for a message: in another
    /// tab or in another window.
    pub(super) fn open_elsewhere(
        path: &Path,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<&'static str> {
        let (other, _) = document_showing(path, Some(cx.entity_id()), cx)?;
        Some(if other == window.window_handle() {
            "another tab"
        } else {
            "another window"
        })
    }

    /// Whether the text may be saved to `path`: not over a file that is open
    /// elsewhere. Says so if not.
    pub(super) fn refuse_open_elsewhere(
        &mut self,
        path: &Path,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Also for the document's own path, which a link or a new folder may
        // have led to the other document's file since it was opened.
        let Some(place) = Self::open_elsewhere(path, window, cx) else {
            return false;
        };
        self.report(
            format!(
                "Not saved: {} is open in {place}. Ctrl+Shift+S: save as",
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
