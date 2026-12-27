//! A window as the session keeps it, and one that comes back from it (plan
//! increment 12i, R-029).

use gpui::{App, Context, Window, WindowBounds, prelude::*};

use super::{Folder, Layout, Shell};
use crate::config::Config;
use crate::editor::{Document, Editor, Recovery};
use crate::session::{self, PaneState, WindowState};

impl Shell {
    /// The view of a window of the last session. Only the documents that it
    /// shows are read, and not the active one if it is `active` already.
    pub fn restore(
        state: WindowState,
        active: Option<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::without_tabs(window, cx);
        shell
            .tools
            .update(cx, |tools, _| tools.has_list = state.list);
        let folders = state.folders.into_iter();
        shell.workspace = state.workspace;
        shell.folders = folders.map(|state| Folder::new(state, 0)).collect();
        shell.look_for_folders(window, cx);
        let mut panes = Vec::new();
        for pane in state.panes {
            panes.push((pane.tabs.len(), pane.shown));
            for tab in pane.tabs {
                let tools = shell.tools.clone();
                let editor = cx.new(|cx| Editor::waiting(tab, tools, cx));
                let tab = Self::tab_of(editor, window, cx);
                shell.tabs.push(tab);
            }
        }
        if panes.is_empty() {
            let recovery = Recovery::start(Config::settings(cx).recovery_cap);
            let tools = shell.tools.clone();
            let editor = cx.new(|cx| Editor::new(Document::default(), None, recovery, tools, cx));
            shell.add(editor, window, cx);
        } else {
            shell.layout = Layout::of(panes, state.focus);
            if let Some(document) = active {
                let editor = &shell.tabs[shell.layout.active()].editor;
                editor.update(cx, |editor, _| editor.wait_with(document));
            }
            shell.load_shown(window, cx);
            shell.show(shell.layout.active(), window, cx);
        }
        shell
    }

    /// Reads the files of the shown documents that still wait for it.
    pub(super) fn load_shown(&self, window: &mut Window, cx: &mut Context<Self>) {
        for pane in 0..self.layout.panes() {
            let editor = &self.tabs[self.layout.shown(pane)].editor;
            editor.update(cx, |editor, cx| editor.load(window, cx));
        }
    }

    /// The window for the session, without the documents that have no file.
    pub fn state(&self, cx: &App) -> WindowState {
        let (bounds, mode) = WindowState::place_of(self.bounds);
        let mut panes = Vec::new();
        let mut focus = 0;
        // The last tab closed with its window.
        let count = if self.is_emptied {
            0
        } else {
            self.layout.panes()
        };
        for pane in 0..count {
            let active = self.layout.shown(pane);
            let mut shown = 0;
            let mut tabs = Vec::new();
            for index in self.layout.tabs(pane) {
                let Some(tab) = self.tabs[index].editor.read(cx).tab_state() else {
                    continue;
                };
                // Else the one before it, if the shown one has no file.
                if index <= active {
                    shown = tabs.len();
                }
                tabs.push(tab);
            }
            if !tabs.is_empty() {
                if pane <= self.layout.focused() {
                    focus = panes.len();
                }
                panes.push(PaneState { shown, tabs });
            }
        }
        WindowState {
            bounds,
            mode,
            list: self.has_list(cx),
            focus,
            panes,
            folders: self.folder_states(),
            workspace: self.workspace.clone(),
        }
    }

    /// Follows the place of the window.
    pub(super) fn keep_in_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moved = cx.observe_window_bounds(window, |shell, window, cx| {
            shell.note_bounds(window.window_bounds(), cx);
        });
        self.hooks.push(moved);
    }

    fn note_bounds(&mut self, bounds: WindowBounds, cx: &mut App) {
        if self.bounds != bounds {
            self.bounds = bounds;
            session::changed(cx);
        }
    }
}
