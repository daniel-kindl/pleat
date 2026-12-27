//! The view of a window (plan increment 12f): its documents as tabs, and the
//! tools that belong to the window.
//!
//! Calls go down from here, to an editor and from it to the tools. An editor
//! that needs something from its window says so with an action or an event.

mod dialog;
mod document_list;
mod label;
mod layout;
mod restoring;
mod window_banner;
mod window_folders;
mod window_workspace;

use std::cell::{Cell, RefCell};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dialog::Question;
pub use document_list::{WIDTH as LIST_WIDTH, width as list_width};
use gpui::{
    App, Bounds, ClickEvent, Context, Div, Entity, EntityId, FocusHandle, Focusable,
    MouseDownEvent, Pixels, ScrollHandle, SharedString, Stateful, Subscription, Window,
    WindowBounds, div, prelude::*, px, relative,
};
pub use label::{Label, folders};
pub use layout::Layout;
use pleat_config::Token;
use pleat_plugins::{Highlighted, Opening, Side, TextPlace};
use window_folders::Folder;

use super::banner::SharedDrawn;
use super::document::read_open;
use super::external::AskToReload;
use super::panel::{Clicked, panel_width};
use super::quarantine::Enabled;
use super::window_tools::{FileOpened, JobEnded, Pressed, WindowTools};
use super::windows::{document_showing, documents, note_use, register, show_in, unregister};
use super::workspaces::Chosen;
use super::{
    Close, CloseBanner, Document, Editor, NewWindow, NextPane, NextTab, Open, OpenFolder, Plugins,
    PreviousPane, PreviousTab, Recovery, ShowPluginMetrics, SplitPane, ToggleProfile, file_picker,
    plugin_folder, read_file,
};
use crate::config::Config;
use crate::launch;
use crate::log::{self, Field};
use crate::session::{self, WorkspaceState};
use crate::strings;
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
    /// Which pane has which of them.
    layout: Layout,
    /// Below the documents in the list.
    folders: Vec<Folder>,
    /// The one that the folders are of.
    workspace: Option<WorkspaceState>,
    /// How often it looked whether they are there.
    looks: Cell<u64>,
    tools: Entity<WindowTools>,
    /// The keyboard is in the document list.
    list_focus: FocusHandle,
    /// The line of the list that the keyboard is on.
    selected: Line,
    list_scroll: ScrollHandle,
    /// What the window asks before it goes on.
    question: Option<Question>,
    question_focus: FocusHandle,
    /// Counts the questions, and what ends a question or the close after it.
    asked: usize,
    /// What the window's title says now.
    title: String,
    /// Hooks on the configuration and the plugins, once a document needs them.
    hooks: Vec<Subscription>,
    drawn: Rc<RefCell<Drawn>>,
    drawn_banners: SharedDrawn,
    /// Where the window is, for the session.
    bounds: WindowBounds,
    /// Whether its last tab closed, which closes the window.
    is_emptied: bool,
}

/// A line of the document list, whichever place it has.
#[derive(Clone, PartialEq, Eq)]
enum Line {
    Document(EntityId),
    Folder(PathBuf),
}

struct Tab {
    editor: Entity<Editor>,
    label: Label,
    _hooks: [Subscription; 3],
}

/// Where the last frame drew what the smoke driver clicks.
#[derive(Default)]
struct Drawn {
    /// The one that shows and hides the document list.
    button: Option<Bounds<Pixels>>,
    /// None for one that its bar has no place for.
    tabs: Vec<Option<Bounds<Pixels>>>,
    /// The one of each pane for the tabs that do not fit.
    more: Vec<Option<Bounds<Pixels>>>,
    /// The parts of each tab and of each line of the document list; none of one
    /// that the frame left out.
    tab_parts: Vec<Vec<Bounds<Pixels>>>,
    line_parts: Vec<Vec<Bounds<Pixels>>>,
    /// The buttons of the dialog.
    answers: Vec<Bounds<Pixels>>,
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

impl Shell {
    /// The view of a window with the document that `editor` makes, which has the
    /// focus.
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        editor: impl FnOnce(Entity<WindowTools>, &mut Context<Editor>) -> Editor,
    ) -> Self {
        let mut shell = Self::without_tabs(window, cx);
        let tools = shell.tools.clone();
        let editor = cx.new(|cx| editor(tools, cx));
        shell.add(editor, window, cx);
        shell
    }

    /// It needs a tab before anything else.
    fn without_tabs(window: &Window, cx: &mut Context<Self>) -> Self {
        Self {
            tabs: Vec::new(),
            layout: Layout::default(),
            folders: Vec::new(),
            workspace: None,
            looks: Cell::new(0),
            tools: cx.new(|cx| WindowTools::new(cx)),
            list_focus: cx.focus_handle(),
            // The first document takes its place.
            selected: Line::Document(cx.entity_id()),
            list_scroll: ScrollHandle::new(),
            question: None,
            question_focus: cx.focus_handle(),
            asked: 0,
            title: String::new(),
            hooks: Vec::new(),
            drawn: Rc::default(),
            drawn_banners: SharedDrawn::default(),
            bounds: window.window_bounds(),
            is_emptied: false,
        }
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
        // Not every system tells that a new window is the active one.
        note_use(window.window_handle(), cx);
        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let close = shell.update(cx, |shell, cx| shell.may_close_window(window, cx));
            close.unwrap_or(true)
        });
        self.hooks = vec![
            cx.observe_window_activation(window, |shell, window, cx| {
                if window.is_window_active() {
                    note_use(window.window_handle(), cx);
                    // A file that was not there may have come back.
                    shell.load_shown(window, cx);
                    shell.look_for_folders(window, cx);
                }
            }),
            cx.subscribe_in(&self.tools, window, |shell, _, _: &JobEnded, window, cx| {
                let editor = shell.editor().clone();
                let answers = editor.update(cx, |editor, cx| editor.finish_jobs(window, cx));
                shell.take_colors(&answers, window, cx);
            }),
            cx.subscribe_in(
                &self.tools,
                window,
                |shell, _, pressed: &Pressed, window, cx| {
                    let Pressed { panel, what } = pressed;
                    let editor = shell.editor().clone();
                    editor.update(cx, |editor, cx| match what {
                        Clicked::Button(action) => editor.press_button(panel, *action, window, cx),
                        Clicked::Stop => editor.stop_jobs(panel, window, cx),
                    });
                },
            ),
            cx.subscribe_in(
                &self.tools,
                window,
                |shell, tools, _: &FileOpened, window, cx| {
                    let opening = tools.update(cx, |tools, _| tools.opening.take());
                    if let Some(Opening { path, file, place }) = opening {
                        shell.open_with(path, |_| read_open(&file), place, window, cx);
                    }
                },
            ),
            // The user may turn them on later.
            cx.observe_global_in::<Plugins>(window, start),
            cx.observe_global_in::<Enabled>(window, move |shell, window, cx| {
                if shell
                    .editor()
                    .read(cx)
                    .panel_with_keyboard(window, cx)
                    .is_some()
                {
                    window.focus(&shell.focus_handle(cx), cx);
                }
                shell.tools.update(cx, |tools, cx| tools.drop_plugins(cx));
                start(shell, window, cx);
            }),
            cx.observe_global_in::<Config>(window, |shell, window, cx| {
                let editor = shell.editor().clone();
                editor.update(cx, |editor, cx| editor.configure_tools(window, cx));
            }),
            cx.observe_global::<plugin_folder::Files>(|shell, cx| {
                shell.editor().update(cx, |_, cx| cx.notify());
            }),
        ];
        self.keep_in_session(window, cx);
    }

    /// Gives the documents the answers of highlighters. The ones that the window
    /// draws may have waited for a plugin that is free now.
    fn take_colors(&self, answers: &[Highlighted], window: &mut Window, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.editor
                .update(cx, |editor, cx| editor.take_colors(answers, cx));
        }
        for pane in 0..self.layout.panes() {
            let editor = &self.tabs[self.layout.shown(pane)].editor;
            editor.update(cx, |editor, cx| {
                editor.complete_colors(window, cx);
                editor.complete_view(window, cx);
            });
        }
    }

    /// The document that the window shows.
    pub fn editor(&self) -> &Entity<Editor> {
        &self.tabs[self.layout.active()].editor
    }

    /// Adds a tab after the shown one, and shows it.
    fn add(&mut self, editor: Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) {
        let tab = Self::tab_of(editor, window, cx);
        let index = self.layout.insert();
        self.tabs.insert(index, tab);
        self.show(index, window, cx);
    }

    fn tab_of(editor: Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) -> Tab {
        register(&editor, window, cx);
        let follow = cx.observe_in(&editor, window, |shell, editor, window, cx| {
            shell.follow(editor.entity_id(), window, cx);
        });
        let ask = cx.subscribe_in(
            &editor,
            window,
            |shell, editor, _: &AskToReload, window, cx| {
                shell.ask_to_reload(editor.entity_id(), window, cx);
            },
        );
        let choose = cx.subscribe_in(&editor, window, |shell, _, chosen: &Chosen, window, cx| {
            shell.follow_choice(chosen, window, cx);
        });
        Tab {
            label: Label::of(editor.read(cx)),
            editor,
            _hooks: [follow, ask, choose],
        }
    }

    /// Shows the tab at `index`, with the focus. The plugins of the window see its document from
    /// now on.
    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A question about another document has lost its place: that is no answer.
        self.question = None;
        self.asked += 1;
        self.close_palette(window, cx);
        self.layout.show(index);
        let editor = self.editor().clone();
        let shown = editor.entity_id();
        self.selected = Line::Document(shown);
        self.list_scroll.scroll_to_item(index);
        editor.update(cx, |editor, cx| editor.load(window, cx));
        session::changed(cx);
        let is_new = self.tools.update(cx, |tools, _| tools.show(shown));
        if is_new {
            editor.update(cx, |editor, cx| editor.sync_panels(window, cx));
        }
        window.focus(&editor.focus_handle(cx), cx);
        self.show_title(window, cx);
        cx.notify();
    }

    /// Follows a document that changed.
    fn follow(&mut self, document: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        session::changed(cx);
        let mut tabs = self.tabs.iter_mut();
        if let Some(tab) = tabs.find(|tab| tab.editor.entity_id() == document) {
            let label = Label::of(tab.editor.read(cx));
            if tab.label != label {
                tab.label = label;
                cx.notify();
            }
        }
        if document == self.editor().entity_id() {
            // The window draws the status line and the panels for it.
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

    /// Asks for a file, then opens it.
    fn open(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = file_picker::ask_to_open(cx);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |shell, window, cx| match chosen {
                Ok(Some(path)) => shell.open_path(path, window, cx),
                Ok(None) => {}
                Err(problem) => {
                    log::error("cannot show the open dialog", &[]);
                    shell.report(problem, cx);
                }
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
        self.open_with(path, read_file, None, window, cx);
    }

    /// The same for a file whose text `read` gives, with the caret at `place`.
    fn open_with(
        &mut self,
        path: PathBuf,
        read: impl FnOnce(&Path) -> io::Result<Document>,
        place: Option<TextPlace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((other, document)) = document_showing(&path, None, cx) {
            if !self.show_document(document, window, cx) {
                show_in(other, document, cx);
                self.report(strings::open_in_another_window(&path.display()), cx);
            }
            let editors = documents(cx).into_iter().map(|(_, editor)| editor);
            for editor in editors.filter(|editor| editor.entity_id() == document) {
                editor.update(cx, |editor, cx| editor.select_place(place, window, cx));
            }
            return;
        }
        match read(&path) {
            Ok(document) => {
                self.open_document(document, path, window, cx);
                let editor = self.editor().clone();
                editor.update(cx, |editor, cx| editor.select_place(place, window, cx));
                // Also if it took the place of a document that was shown.
                window.focus(&editor.focus_handle(cx), cx);
            }
            Err(error) => {
                log::error(
                    "cannot open a file",
                    &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
                );
                self.report(strings::cannot_open(&path.display(), &error), cx);
            }
        }
    }

    /// Shows `document` in a new tab, or in place of an untitled one without
    /// edits.
    pub fn open_document(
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
        self.add_document(document, Some(path), window, cx);
    }

    /// Shows `document` in a new tab.
    fn add_document(
        &mut self,
        document: Document,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let recovery = Recovery::start(Config::settings(cx).recovery_cap);
        let tools = self.tools.clone();
        let editor = cx.new(|cx| {
            let is_file = path.is_some();
            let mut editor = Editor::new(document, path, recovery, tools, cx);
            if is_file {
                editor.say_opened();
            }
            editor
        });
        self.add(editor, window, cx);
        self.watch(window, cx);
    }

    fn show_plugin_metrics(
        &mut self,
        _: &ShowPluginMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.tools.read(cx).plugin_metrics();
        self.add_document(Document::with_text(&text), None, window, cx);
    }

    fn toggle_profile(&mut self, _: &ToggleProfile, window: &mut Window, cx: &mut Context<Self>) {
        match self.tools.update(cx, |tools, _| tools.toggle_profile()) {
            Some(text) => {
                self.add_document(Document::with_text(&text), None, window, cx);
            }
            None => self.report(strings::PROFILE_RUNS.to_owned(), cx),
        }
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show(self.layout.tab_after(1), window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show(self.layout.tab_after(-1), window, cx);
    }

    fn next_pane(&mut self, _: &NextPane, window: &mut Window, cx: &mut Context<Self>) {
        self.show(self.layout.pane_after(1), window, cx);
    }

    fn previous_pane(&mut self, _: &PreviousPane, window: &mut Window, cx: &mut Context<Self>) {
        self.show(self.layout.pane_after(-1), window, cx);
    }

    /// Moves the shown tab into a new pane on the right.
    fn split(&mut self, _: &SplitPane, window: &mut Window, cx: &mut Context<Self>) {
        let Some((from, to)) = self.layout.split() else {
            self.report(strings::ONLY_ONE_TAB.to_owned(), cx);
            return;
        };
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        // The pane shows another tab now.
        self.load_shown(window, cx);
        self.show(to, window, cx);
    }

    /// Closes the tab of `document`, and the window with the last one. A
    /// document with unsaved edits asks first.
    fn close(&mut self, document: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(document) else {
            return;
        };
        if self.may_close_tab(index, window, cx) {
            self.remove(index, window, cx);
        }
    }

    /// Closes the tab at `index` with what is in it.
    fn remove(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.tabs[index].editor.entity_id();
        // The last frame holds the document until the next one.
        unregister(document, cx);
        session::changed(cx);
        if self.tabs.len() == 1 {
            self.is_emptied = true;
            session::window_closes(self.state(cx), cx);
            window.remove_window();
            return;
        }
        let was_active = index == self.layout.active();
        let was_selected = index == self.selected();
        self.tabs.remove(index);
        self.layout.close(index);
        if was_active {
            self.show(self.layout.active(), window, cx);
        } else if was_selected {
            // The next line takes its place, in view.
            self.select(index, cx);
        }
        // A pane without the focus may show another one.
        self.load_shown(window, cx);
        cx.notify();
    }

    fn close_palette(&self, window: &mut Window, cx: &mut App) {
        self.editor().update(cx, |editor, cx| {
            editor.close_palette(window, cx);
        });
    }

    fn folder_names(&self) -> Vec<Option<SharedString>> {
        folders(&self.tabs.iter().map(|tab| &tab.label).collect::<Vec<_>>())
    }

    /// What the tabs show, and in which panes they are, for the smoke driver.
    pub fn labels(&self) -> (Vec<(Label, Option<SharedString>)>, &Layout) {
        let labels = self.tabs.iter().map(|tab| tab.label.clone());
        (labels.zip(self.folder_names()).collect(), &self.layout)
    }

    /// Where the last frame drew the tab at `index`, for the smoke driver.
    pub fn drawn_tab(&self, index: usize) -> Option<Bounds<Pixels>> {
        self.drawn.borrow().tabs.get(index).copied().flatten()
    }

    /// Where it drew the line of the document list at `index`.
    pub fn drawn_line(&self, index: usize) -> Option<Bounds<Pixels>> {
        let bounds = self.list_scroll.bounds_for_item(self.part_of(index))?;
        Some(bounds + self.list_scroll.offset())
    }

    /// Where it drew the button that shows and hides the document list.
    pub fn drawn_list_button(&self) -> Option<Bounds<Pixels>> {
        self.drawn.borrow().button
    }

    /// Where it drew the button for the tabs that do not fit, in the pane with
    /// the focus.
    pub fn drawn_more_button(&self) -> Option<Bounds<Pixels>> {
        let pane = self.layout.focused();
        self.drawn.borrow().more.get(pane).copied().flatten()
    }

    /// The document that `pane` shows.
    pub fn editor_of(&self, pane: usize) -> Option<&Entity<Editor>> {
        let tab = (pane < self.layout.panes()).then(|| self.layout.shown(pane))?;
        Some(&self.tabs[tab].editor)
    }

    /// Where it drew the text of `pane`.
    pub fn drawn_text(&self, pane: usize, cx: &App) -> Option<Bounds<Pixels>> {
        if pane >= self.layout.panes() {
            return None;
        }
        let shown = &self.tabs[self.layout.shown(pane)];
        shown.editor.read(cx).text_bounds()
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

    /// How many tabs of the pane with the focus the last frame left out, for the
    /// smoke driver.
    pub fn hidden_tabs(&self) -> usize {
        let tabs = &self.drawn.borrow().tabs[self.layout.tabs(self.layout.focused())];
        tabs.iter().filter(|tab| tab.is_none()).count()
    }

    /// The tabs of `pane`, in a bar of this width.
    fn tab_bar(
        &mut self,
        pane: usize,
        width: Pixels,
        folders: &[Option<SharedString>],
        cx: &Context<Self>,
    ) -> Div {
        // The first thing of the first bar.
        let has_button = pane == 0 && !self.has_list(cx);
        let room = width - if has_button { px(36.) } else { px(0.) };
        let shown = self.layout.fit(pane, |first, shown, count| {
            fitting(first, shown, count, room)
        });
        let hidden = self.layout.tabs(pane).len() - shown.len();
        let drawn = Rc::clone(&self.drawn);
        // A single one shrinks: the buttons stay in the window.
        let least = if shown.len() == 1 { 0. } else { TAB_LEAST };
        let start = shown.start;
        let tabs = shown.map(|index| {
            let tab = self.tab(index, pane, folders[index].clone(), cx);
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
                if has_button && !bounds.is_empty() {
                    drawn.button = Some(bounds.remove(0));
                }
                drawn.more[pane] = if hidden > 0 { bounds.pop() } else { None };
                for (index, bounds) in bounds.into_iter().enumerate() {
                    drawn.tabs[start + index] = Some(bounds);
                }
            })
            .when(has_button, |bar| bar.child(Self::list_button(cx)))
            .children(tabs)
            .when(hidden > 0, |bar| {
                bar.child(Self::more_button(pane, hidden, cx))
            })
    }

    fn tab(
        &self,
        index: usize,
        pane: usize,
        folder: Option<SharedString>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let tab = &self.tabs[index];
        let is_shown = index == self.layout.shown(pane);
        let has_focus = pane == self.layout.focused();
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
            .when(is_shown, |tab| tab.bg(color(Token::Background, cx)))
            .when(is_shown && has_focus, |tab| {
                tab.border_color(accent).text_color(color(Token::Text, cx))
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

impl Shell {
    /// The panes side by side, in a room of this width.
    fn panes(
        &mut self,
        room: Pixels,
        folders: &[Option<SharedString>],
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = self.layout.panes();
        {
            let mut drawn = self.drawn.borrow_mut();
            drawn.tabs = vec![None; self.tabs.len()];
            drawn.tab_parts = vec![Vec::new(); self.tabs.len()];
            drawn.more = vec![None; count];
        }
        #[expect(clippy::cast_precision_loss, reason = "a window has few panes")]
        let width = room / count as f32;
        let panes = (0..count).map(|pane| {
            // The line between two panes.
            let line = if pane > 0 { px(1.) } else { px(0.) };
            let bar = self.tab_bar(pane, width - line, folders, cx);
            let editor = self.tabs[self.layout.shown(pane)].editor.clone();
            let document = editor.entity_id();
            // Not the focus event: GPUI sends none in a window that is not
            // active, and else a frame late.
            let press = cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                if shell.editor().entity_id() != document {
                    shell.show_document(document, window, cx);
                }
            });
            let text = div().flex_1().min_h_0().child(editor);
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .border_l(line)
                .border_color(color(Token::Line, cx))
                .child(bar)
                .child(text.capture_any_mouse_down(press))
        });
        let panes: Vec<_> = panes.collect();
        div().flex_1().min_w_0().h_full().flex().children(panes)
    }

    /// The panels of plugins beside the panes, together as high as their texts.
    fn panels(&self, room: Pixels, window: &Window, cx: &App) -> Option<Div> {
        let panels = Editor::panel_column(self.editor(), Side::Right, false, window, cx)?;
        let bar = div().flex_none().h(px(36.));
        let column = div().flex_none().w(panel_width(room)).h_full();
        let column = column.flex().flex_col();
        Some(
            column
                .child(bar.bg(color(Token::Surface, cx)))
                .child(div().flex_1().min_h_0().child(panels)),
        )
    }
}

impl Shell {
    /// The document list and the panels below it.
    fn left_column(
        &self,
        folders: &[Option<SharedString>],
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let has_list = self.has_list(cx);
        let panels = Editor::panel_column(self.editor(), Side::Left, has_list, window, cx);
        if !has_list && panels.is_none() {
            return None;
        }
        let list = has_list.then(|| {
            let list = self.document_list(folders, window, cx);
            div().flex_1().min_h_0().child(list)
        });
        // As high as the tabs beside it.
        let bar = div().flex_none().h(px(36.)).bg(color(Token::Surface, cx));
        let panels = panels.map(|panels| {
            let panels = Self::with_text_style(div(), cx).child(panels);
            panels.flex_1().min_h_0()
        });
        let column = div()
            .flex_none()
            .w(list_width(window.viewport_size().width))
            .h_full();
        let column = column.flex().flex_col().children(list);
        Some(
            column
                .when(!has_list, |column| column.child(bar))
                .children(panels),
        )
    }

    /// The ground and the text of the documents and the panels.
    fn with_text_style(element: Div, cx: &App) -> Div {
        element
            .bg(color(Token::Background, cx))
            .text_color(color(Token::Text, cx))
            .text_size(px(15.))
            .line_height(px(21.))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folders = self.folder_names();
        let left = self.left_column(&folders, window, cx);
        let mut room = window.viewport_size().width;
        if left.is_some() {
            room -= list_width(room);
        }
        let panels = self.panels(room, window, cx);
        let taken = panels.as_ref().map_or(px(0.), |_| panel_width(room));
        let texts = self.panes(room - taken, &folders, cx);
        let drawn = Rc::clone(&self.drawn_banners);
        let window = div()
            .size_full()
            .flex()
            .flex_row()
            .on_action(cx.listener(|_, _: &Open, window, cx| Self::open(window, cx)))
            .on_action(cx.listener(|_, _: &OpenFolder, window, cx| Self::open_folder(window, cx)))
            .on_action(cx.listener(Self::close_folder))
            .on_action(cx.listener(Self::show_workspaces))
            .on_action(cx.listener(Self::save_workspace))
            .on_action(|_: &NewWindow, _, cx| launch::open_new_window(cx))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::split))
            .on_action(cx.listener(Self::next_pane))
            .on_action(cx.listener(Self::previous_pane))
            .on_action(cx.listener(Self::toggle_list))
            .on_action(cx.listener(Self::show_plugin_metrics))
            .on_action(cx.listener(|shell, _: &CloseBanner, _, cx| shell.close_banner(cx)))
            .on_action(cx.listener(Self::toggle_profile))
            .on_action(cx.listener(|shell, _: &Close, window, cx| {
                shell.close(shell.editor().entity_id(), window, cx);
            }))
            .children(left)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .on_children_prepainted(move |children, _, _| drawn.borrow_mut().note(children))
                    .children(self.banner_elements(cx))
                    .child(
                        Self::with_text_style(div(), cx)
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_row()
                            .child(texts)
                            .children(panels),
                    )
                    .child(self.editor().read(cx).status_line(cx)),
            );
        // Beside it: a key in the dialog never gets to a command of the window.
        div()
            .size_full()
            .child(window)
            .children(self.dialog_element(cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::fitting;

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
}
