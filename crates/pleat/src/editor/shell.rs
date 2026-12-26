//! The view of a window (plan increment 12f): its documents as tabs, and the
//! tools that belong to the window.
//!
//! Calls go down from here, to an editor and from it to the tools. An editor
//! that needs something from its window says so with an action.

mod document_list;
mod label;

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

pub use document_list::width as list_width;
use gpui::{
    App, Bounds, ClickEvent, Context, Div, Entity, EntityId, FocusHandle, Focusable,
    PathPromptOptions, Pixels, ScrollHandle, SharedString, Stateful, Subscription, Window, div,
    prelude::*, px, relative,
};
pub use label::{Label, folders};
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

/// The narrowest one, unless the window has no place for a single one.
const TAB_LEAST: f32 = 120.;

/// The least of the name of a document that a tab or a line shows.
pub const NAME_LEAST: f32 = 24.;

/// The most of a tab or a line that the folder takes.
const FOLDER_MOST: f32 = 0.4;

/// The button for the tabs that do not fit.
const MORE_WIDTH: Pixels = px(48.);

/// The root of each window.
pub struct Shell {
    /// Never empty: the window closes with the last one.
    tabs: Vec<Tab>,
    active: usize,
    /// The first tab that the bar shows.
    first: usize,
    tools: Entity<WindowTools>,
    /// The keyboard is in the document list.
    list_focus: FocusHandle,
    /// The line of the list that the keyboard is on.
    selected: EntityId,
    list_scroll: ScrollHandle,
    /// What the window's title says now.
    title: String,
    /// Hooks on the configuration and the plugins, once a document needs them.
    hooks: Vec<Subscription>,
    drawn: Rc<RefCell<Drawn>>,
}

struct Tab {
    editor: Entity<Editor>,
    label: Label,
    _follow: Subscription,
}

/// Where the last frame drew what the smoke driver clicks.
#[derive(Default)]
struct Drawn {
    /// The one that shows and hides the document list.
    button: Option<Bounds<Pixels>>,
    tabs: Vec<Bounds<Pixels>>,
    /// The one for the tabs that do not fit.
    more: Option<Bounds<Pixels>>,
    /// The parts of each tab and of each line of the document list; none of one
    /// that the frame left out.
    tab_parts: Vec<Vec<Bounds<Pixels>>>,
    line_parts: Vec<Vec<Bounds<Pixels>>>,
}

/// The tabs that a bar of this width shows, of `count`: `active` is one of
/// them, and `first` is the first one if it can be.
fn fitting(first: usize, active: usize, count: usize, width: Pixels) -> Range<usize> {
    let room = |width: Pixels| {
        let tabs = (1..count).take_while(|tabs| px(TAB_LEAST) * (tabs + 1) <= width);
        tabs.count() + 1
    };
    if room(width) == count {
        return 0..count;
    }
    let shown = room(width - MORE_WIDTH);
    let first = first.clamp((active + 1).saturating_sub(shown), active);
    let first = first.min(count - shown);
    first..first + shown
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
            first: 0,
            tools: tools.clone(),
            list_focus: cx.focus_handle(),
            // The first document takes its place.
            selected: cx.entity_id(),
            list_scroll: ScrollHandle::new(),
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
        self.selected = shown;
        self.list_scroll.scroll_to_item(index);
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
        if document == self.editor().entity_id() {
            // The window draws the status line and the panel for it.
            cx.notify();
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
        let was_selected = index == self.selected();
        self.tabs.remove(index);
        self.active = next;
        if was_active {
            self.show(next, window, cx);
        } else if was_selected {
            // The next line takes its place, in view.
            self.select(index, cx);
        }
        cx.notify();
    }

    fn close_palette(&self, window: &mut Window, cx: &mut App) {
        self.editor().update(cx, |editor, cx| {
            editor.close_palette(window, cx);
        });
    }

    fn folders(&self) -> Vec<Option<SharedString>> {
        folders(&self.tabs.iter().map(|tab| &tab.label).collect::<Vec<_>>())
    }

    /// What the tabs show, and which one is active, for the smoke driver.
    pub fn labels(&self) -> (Vec<(Label, Option<SharedString>)>, usize) {
        let labels = self.tabs.iter().map(|tab| tab.label.clone());
        (labels.zip(self.folders()).collect(), self.active)
    }

    /// Where the last frame drew the tab at `index`, for the smoke driver.
    pub fn drawn_tab(&self, index: usize) -> Option<Bounds<Pixels>> {
        let place = index.checked_sub(self.first)?;
        self.drawn.borrow().tabs.get(place).copied()
    }

    /// Where it drew the line of the document list at `index`.
    pub fn drawn_line(&self, index: usize) -> Option<Bounds<Pixels>> {
        let bounds = self.list_scroll.bounds_for_item(index)?;
        Some(bounds + self.list_scroll.offset())
    }

    /// Where it drew the button that shows and hides the document list.
    pub fn drawn_list_button(&self) -> Option<Bounds<Pixels>> {
        self.drawn.borrow().button
    }

    /// Where it drew the button for the tabs that do not fit.
    pub fn drawn_more_button(&self) -> Option<Bounds<Pixels>> {
        self.drawn.borrow().more
    }

    /// Where it drew the parts of the tab at `index`; none if it left the tab
    /// out.
    pub fn drawn_tab_parts(&self, index: usize) -> Vec<Bounds<Pixels>> {
        let drawn = self.drawn.borrow();
        drawn.tab_parts.get(index).cloned().unwrap_or_default()
    }

    /// Where it drew the parts of the line at `index`.
    pub fn drawn_line_parts(&self, index: usize) -> Vec<Bounds<Pixels>> {
        let drawn = self.drawn.borrow();
        drawn.line_parts.get(index).cloned().unwrap_or_default()
    }

    /// How many tabs the last frame left out, for the smoke driver.
    pub fn hidden_tabs(&self) -> usize {
        self.tabs.len() - self.drawn.borrow().tabs.len()
    }

    fn tab_bar(
        &mut self,
        folders: &[Option<SharedString>],
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let width = window.viewport_size().width;
        let has_list = self.has_list(cx);
        let taken = if has_list { list_width(width) } else { px(36.) };
        let count = self.tabs.len();
        let shown = fitting(self.first, self.active, count, width - taken);
        self.first = shown.start;
        let hidden = count - shown.len();
        self.drawn.borrow_mut().tab_parts = vec![Vec::new(); count];
        let drawn = Rc::clone(&self.drawn);
        // A single one shrinks: the buttons stay in the window.
        let least = if shown.len() == 1 { 0. } else { TAB_LEAST };
        let tabs = shown.map(|index| {
            let tab = self.tab(index, folders[index].clone(), cx);
            tab.min_w(px(least))
        });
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
            .on_children_prepainted(move |mut bounds, _, _| {
                let mut drawn = drawn.borrow_mut();
                if !has_list && !bounds.is_empty() {
                    drawn.button = Some(bounds.remove(0));
                }
                drawn.more = if hidden > 0 { bounds.pop() } else { None };
                drawn.tabs = bounds;
            })
            .when(!has_list, |bar| bar.child(Self::list_button(cx)))
            .children(tabs)
            .when(hidden > 0, |bar| bar.child(Self::more_button(hidden, cx)))
    }

    fn tab(&self, index: usize, folder: Option<SharedString>, cx: &Context<Self>) -> Stateful<Div> {
        let tab = &self.tabs[index];
        let is_active = index == self.active;
        let document = tab.editor.entity_id();
        let accent = color(Token::Accent, cx);
        let show = cx.listener(move |shell, _: &ClickEvent, window, cx| {
            shell.show_document(document, window, cx);
        });
        let close = cx.listener(move |shell, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            shell.close(document, window, cx);
        });
        let drawn = Rc::clone(&self.drawn);
        div()
            .on_children_prepainted(move |bounds, _, _| {
                drawn.borrow_mut().tab_parts[index] = bounds;
            })
            .id(("tab", index))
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
            .children(tab.parts(folder, cx))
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

impl Tab {
    /// The name of the document, its folder if it needs one, and the dot of
    /// unsaved edits.
    fn parts(&self, folder: Option<SharedString>, cx: &App) -> impl Iterator<Item = Div> + use<> {
        // The name keeps some room beside a long folder.
        let name = div().flex_1().min_w(px(NAME_LEAST)).truncate();
        let name = name.child(self.label.name.clone());
        let folder = folder.map(|folder| {
            let muted = color(Token::Muted, cx);
            let part = div().min_w_0().max_w(relative(FOLDER_MOST));
            let part = part.truncate().text_color(muted);
            part.child(folder)
        });
        let accent = color(Token::Accent, cx);
        let dot = self.label.edited.then(|| {
            let dot = div().flex_none().size(px(8.));
            dot.rounded_full().bg(accent)
        });
        [Some(name), folder, dot].into_iter().flatten()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folders = self.folders();
        let bar = self.tab_bar(&folders, window, cx);
        let list = self.has_list(cx);
        let list = list.then(|| self.document_list(&folders, window, cx));
        let shown = self.editor().read(cx);
        div()
            .size_full()
            .flex()
            .flex_row()
            .on_action(cx.listener(|_, _: &Open, window, cx| Self::open(window, cx)))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::toggle_list))
            .on_action(cx.listener(|shell, _: &Close, window, cx| {
                shell.close(shell.editor().entity_id(), window, cx);
            }))
            .children(list)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_row()
                            // Also those of the panel.
                            .bg(color(Token::Background, cx))
                            .text_color(color(Token::Text, cx))
                            .text_size(px(15.))
                            .line_height(px(21.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(self.editor().clone()),
                            )
                            .children(shown.panel_element(cx)),
                    )
                    .child(shown.status_line(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::{after_close, fitting};

    #[test]
    fn tabs_that_do_not_fit_are_left_out_but_never_the_shown_one() {
        assert_eq!(fitting(0, 0, 1, px(10.)), 0..1);
        // Exactly three of 120, and three beside the button of 48.
        assert_eq!(fitting(0, 2, 3, px(360.)), 0..3);
        assert_eq!(fitting(0, 0, 4, px(408.)), 0..3);
        assert_eq!(fitting(0, 0, 4, px(407.)), 0..2);
        // They move only as far as the shown one needs.
        assert_eq!(fitting(0, 3, 9, px(408.)), 1..4);
        assert_eq!(fitting(1, 2, 9, px(408.)), 1..4);
        assert_eq!(fitting(5, 2, 9, px(408.)), 2..5);
        // No place stays empty after some closed.
        assert_eq!(fitting(6, 6, 7, px(408.)), 4..7);
        assert_eq!(fitting(0, 4, 9, px(1.)), 4..5);
    }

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
