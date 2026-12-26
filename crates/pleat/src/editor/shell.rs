//! The view of a window (plan increment 12f): its documents as tabs, and the
//! tools that belong to the window.
//!
//! Calls go down from here, to an editor and from it to the tools. An editor
//! that needs something from its window says so with an action.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, Bounds, ClickEvent, Context, Div, Entity, EntityId, FocusHandle, Focusable,
    PathPromptOptions, Pixels, SharedString, Subscription, Window, div, prelude::*, px,
};
use pleat_config::Token;

use super::window_tools::WindowTools;
use super::windows::{document_showing, register, show_in, unregister};
use super::{
    Close, Document, Editor, NextTab, Open, Plugins, PreviousTab, Recovery, plugin_folder,
    read_file,
};
use crate::config::Config;
use crate::theme::color;

/// The widest tab, in logical pixels.
const TAB_WIDTH: f32 = 220.;

/// The root of each window.
pub struct Shell {
    /// Never empty: the window closes with the last one.
    tabs: Vec<Tab>,
    active: usize,
    tools: Entity<WindowTools>,
    /// What the window's title says now.
    title: String,
    /// Hooks on the configuration and the plugins, once a document needs them.
    hooks: Vec<Subscription>,
    /// Where the last frame drew the tabs, for the smoke driver.
    drawn: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

struct Tab {
    editor: Entity<Editor>,
    label: Label,
    _follow: Subscription,
}

/// What a tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: SharedString,
    /// Whether the document has unsaved edits.
    pub edited: bool,
}

impl Label {
    fn of(editor: &Editor) -> Self {
        Self {
            name: editor.name().into(),
            edited: editor.is_modified(),
        }
    }
}

/// The tab that shows after the one at `closed`, of `count`, has closed: the
/// next one, or the last one. `active` showed before.
const fn after_close(closed: usize, active: usize, count: usize) -> usize {
    if closed < active || active + 1 == count {
        active.saturating_sub(1)
    } else {
        active
    }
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
        let mut shell = Self {
            tabs: Vec::new(),
            active: 0,
            tools: tools.clone(),
            title: String::new(),
            hooks: Vec::new(),
            drawn: Rc::default(),
        };
        let editor = cx.new(|cx| editor(tools, cx));
        shell.add(editor, window, cx);
        shell
    }

    /// Hooks the shown document to its file and to its recovery, and starts the
    /// plugins of the window. A Compare window has none of it.
    pub fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor()
            .clone()
            .update(cx, |editor, cx| editor.watch(window, cx));
        if !self.hooks.is_empty() {
            return;
        }
        let start = |shell: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let editor = shell.editor().clone();
            editor.update(cx, |editor, cx| editor.start_plugins(window, cx));
        };
        start(self, window, cx);
        self.hooks = vec![
            // The user may turn them on later.
            cx.observe_global_in::<Plugins>(window, start),
            cx.observe_global_in::<Config>(window, |shell, window, cx| {
                let editor = shell.editor().clone();
                editor.update(cx, |editor, cx| editor.configure_tools(window, cx));
            }),
            cx.observe_global::<plugin_folder::Files>(|shell, cx| {
                shell.editor().update(cx, |_, cx| cx.notify());
            }),
        ];
    }

    /// The document that the window shows.
    pub fn editor(&self) -> &Entity<Editor> {
        &self.tabs[self.active].editor
    }

    /// Adds a tab after the shown one, and shows it.
    fn add(&mut self, editor: Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) {
        register(&editor, window, cx);
        let follow = cx.observe_in(&editor, window, |shell, editor, window, cx| {
            shell.follow(editor.entity_id(), window, cx);
        });
        let tab = Tab {
            label: Label::of(editor.read(cx)),
            editor,
            _follow: follow,
        };
        let index = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(index, tab);
        self.show(index, window, cx);
    }

    /// Shows the tab at `index`. The plugins of the window see its document from
    /// now on.
    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let leaves = index != self.active;
        self.editor().clone().update(cx, |editor, cx| {
            editor.close_palette(window, cx);
            if leaves {
                editor.ask_again_to_close();
            }
        });
        self.active = index;
        let editor = self.editor().clone();
        let shown = editor.entity_id();
        let is_new = self.tools.update(cx, |tools, _| tools.show(shown));
        if is_new {
            editor.update(cx, |editor, cx| editor.sync_panel(window, cx));
        }
        window.focus(&editor.focus_handle(cx), cx);
        self.show_title(window, cx);
        cx.notify();
    }

    /// Follows a document that changed.
    fn follow(&mut self, document: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let mut tabs = self.tabs.iter_mut();
        if let Some(tab) = tabs.find(|tab| tab.editor.entity_id() == document) {
            let label = Label::of(tab.editor.read(cx));
            if tab.label != label {
                tab.label = label;
                cx.notify();
            }
        }
        self.show_title(window, cx);
    }

    fn show_title(&mut self, window: &mut Window, cx: &App) {
        let title = self.editor().read(cx).title();
        if self.title != title {
            window.set_window_title(&title);
            self.title = title;
        }
    }

    /// Shows the tab of `document`, if the window has it.
    pub fn show_document(
        &mut self,
        document: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let index = self.index_of(document);
        if let Some(index) = index {
            self.show(index, window, cx);
        }
        index.is_some()
    }

    /// The place of the tab of `document`. A click names the document: the tabs
    /// may have changed since the frame that it was made on.
    fn index_of(&self, document: EntityId) -> Option<usize> {
        let mut tabs = self.tabs.iter();
        tabs.position(|tab| tab.editor.entity_id() == document)
    }

    /// Asks for a file in the platform's open dialog, then opens it.
    fn open(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |shell, window, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        shell.open_path(path, window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    shell.report(format!("Cannot show the open dialog: {error:#}"), cx);
                }
                Err(_) => shell.report("The open dialog closed without an answer".to_owned(), cx),
            })
        })
        .detach();
    }

    fn report(&self, message: String, cx: &mut Context<Self>) {
        self.editor()
            .update(cx, |editor, cx| editor.report(message, cx));
    }

    /// Shows the file at `path`: the tab or the other window that has it open,
    /// or a new tab.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((other, document)) = document_showing(&path, None, cx) {
            if !self.show_document(document, window, cx) {
                show_in(other, document, cx);
                self.report(format!("{} is open in another window", path.display()), cx);
            }
            return;
        }
        match read_file(&path) {
            Ok(document) => self.open_document(document, path, window, cx),
            Err(error) => self.report(format!("Cannot open {}: {error}", path.display()), cx),
        }
    }

    /// Shows `document` in a new tab, or in place of an untitled one without
    /// edits.
    fn open_document(
        &mut self,
        document: Document,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor().read(cx).is_untouched() {
            self.editor().clone().update(cx, |editor, cx| {
                editor.show_document(document, path, window, cx);
            });
            return;
        }
        // The first document of the process offers what a crash left.
        let recovery = Recovery::start_without_offers(Config::settings(cx).recovery_cap);
        let tools = self.tools.clone();
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(document, Some(path), recovery, tools, cx);
            editor.say_opened();
            editor
        });
        self.add(editor, window, cx);
        self.watch(window, cx);
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show((self.active + 1) % self.tabs.len(), window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len();
        self.show((self.active + count - 1) % count, window, cx);
    }

    /// Closes the tab of `document`, and the window with the last one. A
    /// document with unsaved edits first says so.
    fn close(&mut self, document: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(document) else {
            return;
        };
        let editor = self.tabs[index].editor.clone();
        if !editor.update(cx, Editor::may_close) {
            // The user sees what the edits are of.
            self.show(index, window, cx);
            return;
        }
        // The last frame holds the document until the next one.
        unregister(document, cx);
        if self.tabs.len() == 1 {
            window.remove_window();
            return;
        }
        let next = after_close(index, self.active, self.tabs.len());
        let was_active = index == self.active;
        self.tabs.remove(index);
        self.active = next;
        if was_active {
            self.show(next, window, cx);
        }
        cx.notify();
    }

    /// What the tabs show, and which one is active, for the smoke driver.
    pub fn labels(&self) -> (Vec<Label>, usize) {
        let labels = self.tabs.iter().map(|tab| tab.label.clone());
        (labels.collect(), self.active)
    }

    /// Where the last frame drew the tab at `index`, for the smoke driver.
    pub fn drawn_tab(&self, index: usize) -> Option<Bounds<Pixels>> {
        self.drawn.borrow().get(index).copied()
    }

    fn tab_bar(&self, cx: &Context<Self>) -> Div {
        let drawn = Rc::clone(&self.drawn);
        let tabs = self.tabs.iter().enumerate();
        div()
            .flex_none()
            .h(px(36.))
            .flex()
            .flex_row()
            .overflow_hidden()
            .bg(color(Token::Surface, cx))
            .text_color(color(Token::Muted, cx))
            .text_size(px(13.))
            .line_height(px(20.))
            .on_children_prepainted(move |bounds, _, _| *drawn.borrow_mut() = bounds)
            .children(tabs.map(|(index, tab)| self.tab(index, tab, cx)))
    }

    fn tab(&self, index: usize, tab: &Tab, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_active = index == self.active;
        let label = &tab.label;
        let document = tab.editor.entity_id();
        let accent = color(Token::Accent, cx);
        let show = cx.listener(move |shell, _: &ClickEvent, window, cx| {
            shell.show_document(document, window, cx);
        });
        let close = cx.listener(move |shell, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            shell.close(document, window, cx);
        });
        div()
            .id(("tab", index))
            .min_w_0()
            .max_w(px(TAB_WIDTH))
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .border_t_2()
            // The line of a tab that is not active has the color of the ground.
            .border_color(color(Token::Surface, cx))
            .when(is_active, |tab| {
                tab.border_color(accent)
                    .bg(color(Token::Background, cx))
                    .text_color(color(Token::Text, cx))
            })
            .on_click(show)
            .child(div().min_w_0().truncate().child(label.name.clone()))
            .when(label.edited, |tab| {
                tab.child(div().flex_none().size(px(8.)).rounded_full().bg(accent))
            })
            .child(
                div()
                    .id(("close", index))
                    .flex_none()
                    .w(px(16.))
                    .text_center()
                    .on_click(close)
                    .child("\u{d7}"),
            )
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor().focus_handle(cx)
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|_, _: &Open, window, cx| Self::open(window, cx)))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(|shell, _: &Close, window, cx| {
                shell.close(shell.editor().entity_id(), window, cx);
            }))
            .child(self.tab_bar(cx))
            .child(div().flex_1().min_h_0().child(self.editor().clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::after_close;

    #[test]
    fn a_closed_tab_gives_its_place_to_the_next_one() {
        // The shown one: the next one takes its place, or the last one.
        assert_eq!(after_close(0, 0, 3), 0);
        assert_eq!(after_close(1, 1, 3), 1);
        assert_eq!(after_close(2, 2, 3), 1);
        // Another one: the shown one stays.
        assert_eq!(after_close(0, 2, 3), 1);
        assert_eq!(after_close(0, 1, 3), 0);
        assert_eq!(after_close(2, 1, 3), 1);
        assert_eq!(after_close(2, 0, 3), 0);
    }
}
