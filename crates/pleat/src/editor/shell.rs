//! The view of a window (plan increment 12f1): its document, and the tools that
//! belong to the window.
//!
//! Calls go down from here, to the editor and from it to the tools. An editor
//! that needs something from its window says so with an event or an action.

use gpui::{App, Context, Entity, FocusHandle, Focusable, Subscription, Window, prelude::*};

use super::plugin_folder;
use super::window_tools::WindowTools;
use super::{Editor, Plugins};
use crate::config::Config;

/// The root of each window.
pub struct Shell {
    editor: Entity<Editor>,
    /// What the window's title says now.
    title: String,
    /// Hooks on the document, the configuration and the plugins.
    subscriptions: Vec<Subscription>,
}

impl Shell {
    /// The view of a window with the document that `editor` makes, which has the
    /// focus.
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        editor: impl FnOnce(Entity<WindowTools>, &mut Context<Editor>) -> Editor,
    ) -> Self {
        let tools = cx.new(|cx| WindowTools::new(cx));
        let editor = cx.new(|cx| editor(tools, cx));
        let title = editor.read(cx).title();
        window.set_window_title(&title);
        // Focus before the first frame, so that frame accepts input.
        window.focus(&editor.focus_handle(cx), cx);
        let subscriptions = vec![cx.observe_in(&editor, window, |shell, _, window, cx| {
            shell.show_title(window, cx);
        })];
        Self {
            editor,
            title,
            subscriptions,
        }
    }

    /// Hooks the document to its file and to its recovery, and starts the
    /// plugins. A Compare window has none of it.
    pub fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.watch(window, cx);
            editor.start_plugins(window, cx);
        });
        self.subscriptions.extend([
            // The user may turn them on later.
            cx.observe_global_in::<Plugins>(window, |shell, window, cx| {
                let editor = shell.editor.clone();
                editor.update(cx, |editor, cx| editor.start_plugins(window, cx));
            }),
            cx.observe_global_in::<Config>(window, |shell, window, cx| {
                let editor = shell.editor.clone();
                editor.update(cx, |editor, cx| editor.configure_tools(window, cx));
            }),
            cx.observe_global::<plugin_folder::Files>(|shell, cx| {
                shell.editor.update(cx, |_, cx| cx.notify());
            }),
        ]);
    }

    /// The document that the window shows.
    pub const fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    fn show_title(&mut self, window: &mut Window, cx: &App) {
        let title = self.editor.read(cx).title();
        if self.title != title {
            window.set_window_title(&title);
            self.title = title;
        }
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.editor.clone()
    }
}
