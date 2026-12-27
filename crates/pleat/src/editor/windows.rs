//! The documents that are open in this process (plan increments 8f and 12f2,
//! spec R-047): a file has one tab, and so one buffer, whichever way it is
//! opened. Two buffers of one file would overwrite each other's edits.

use std::path::{Path, PathBuf};

use gpui::{
    AnyWindowHandle, App, Context, Entity, EntityId, Global, WeakEntity, Window, WindowHandle,
};
use pleat_files::external::canonical;

use super::{Editor, Shell};
use crate::session::{self, WindowState};
use crate::strings;

/// The documents of all windows. A window cannot be read while it is updated,
/// so a document would not find its neighbors through it.
#[derive(Default)]
struct Open(Vec<(AnyWindowHandle, WeakEntity<Editor>)>);

impl Global for Open {}

/// The windows that the user works in, the one used last at the end. A Compare
/// window is none of them.
#[derive(Default)]
struct Used(Vec<AnyWindowHandle>);

impl Global for Used {}

/// Notes that the user turned to `window`, or that it opened.
pub(super) fn note_use(window: AnyWindowHandle, cx: &mut App) {
    let open = cx.windows();
    let used = &mut cx.default_global::<Used>().0;
    // A window that is new or in use may not be listed.
    used.retain(|other| *other != window && open.contains(other));
    used.push(window);
    session::changed(cx);
}

/// The windows that the user works in, in the order of their use, for the
/// session.
pub fn window_states(cx: &App) -> Vec<WindowState> {
    let open = cx.windows();
    let used = cx.try_global::<Used>().into_iter().flat_map(|used| &used.0);
    let used = used.filter(|window| open.contains(window));
    let shells = used.filter_map(|window| window.downcast::<Shell>()?.read(cx).ok());
    shells.map(|shell| shell.state(cx)).collect()
}

/// The window that the user used last, of those that are open. One that shows
/// only a file as it is on disk does not count: a document that the user opened
/// in a Compare window can be closed again.
pub fn last_used(cx: &App) -> Option<WindowHandle<Shell>> {
    let documents = documents(cx).into_iter();
    let documents = documents.filter(|(_, editor)| !editor.read(cx).comparison);
    let windows: Vec<_> = documents.map(|(window, _)| window).collect();
    let mut used = cx.try_global::<Used>()?.0.iter().rev();
    used.find(|window| windows.contains(window))?.downcast()
}

/// Notes a new document of `window`.
pub(super) fn register(editor: &Entity<Editor>, window: &Window, cx: &mut App) {
    let open = &mut cx.default_global::<Open>().0;
    open.retain(|(_, editor)| editor.upgrade().is_some());
    open.push((window.window_handle(), editor.downgrade()));
}

/// Forgets a document whose tab closed, whatever still holds it.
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
        let shown = shell.update(cx, |shell, cx| shell.show_document(document, window, cx));
        note_use(window.window_handle(), cx);
        Some(shown)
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
            strings::ANOTHER_TAB
        } else {
            strings::ANOTHER_WINDOW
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
        self.report(strings::not_saved_open(&path.display(), &place), cx);
        true
    }

    /// Saves to `path` as if the Save As dialog had picked it, for the smoke
    /// driver.
    pub fn save_as_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.write_to(path, self.target.format(), true, window, cx);
    }
}
