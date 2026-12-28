//! The text view of the prototype (plan increments 4a, 4b and 4c): one file
//! over the kernel, with typing, a caret and a selection, bidirectional text,
//! scrolling, the clipboard, open and save through the platform's file
//! dialog, and the sample plugin's command.
//!
//! The kernel owns the text and the selection. This view lays out only the
//! visible lines and keeps the scroll position.

mod autosave;
mod banner;
mod color_marks;
mod colors;
mod commands;
mod document;
mod external;
pub mod file_picker;
mod files;
mod input;
mod palette;
mod panel;
mod panels;
mod plugin_folder;
mod plugin_host;
mod probe;
mod profile;
mod quarantine;
mod recovery;
mod rendering;
mod safe_mode;
mod shell;
mod shortcuts;
mod status;
mod text;
mod text_line;
mod view;
mod waiting;
mod window_tools;
mod windows;
mod work;
mod workspaces;

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClipboardItem, Context, CursorStyle, Div, Entity, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, SharedString, Size, Subscription, Window, actions, div, prelude::*, px,
};
use pleat_files::ReadOnlyReason;
use pleat_kernel::{Buffer, Clipboard, Selection};

use crate::config::Config;
use crate::log;
use crate::save_target::SaveTarget;
use autosave::AutosaveState;
use colors::Colors;
use document::read_only_warning;
use external::External;
use palette::Palette;
use text::{Layout, TextElement, floor_to_line, line_to_f32};
use view::{DocumentView, TEXT_MARGIN};
use window_tools::WindowTools;

use crate::strings;
pub use commands::bind_keys;
pub use document::{Document, files_read, load, read_file};
pub use panel::PaintedText;
pub use recovery::{Recovery, end_at_quit, offer_edits};
pub use safe_mode::Plugins;
pub use shell::{NAME_LEAST, Shell};
use waiting::Waiting;
pub use windows::{document_showing, last_used, show_in, window_states};

actions!(
    editor,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        Home,
        End,
        SelectHome,
        SelectEnd,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        Up,
        Down,
        SelectUp,
        SelectDown,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        Newline,
        Undo,
        Redo,
        Save,
        SaveAs,
        SaveAsUtf8,
        ReopenWithNextEncoding,
        Dismiss,
        Recover,
        DiscardRecovery,
        ReloadFromDisk,
        Overwrite,
        CompareWithDisk,
        Open,
        OpenFolder,
        CloseFolder,
        OpenWorkspace,
        SaveWorkspace,
        NewWindow,
        Copy,
        Cut,
        Paste,
        ShowPalette,
        ShowPanel,
        ShowPreview,
        ShowSplitView,
        KeepPluginsOff,
        TurnPluginsOn,
        Close,
        NextTab,
        PreviousTab,
        ShowDocumentList,
        SplitPane,
        NextPane,
        PreviousPane,
        ShowPluginMetrics,
        ToggleProfile,
        CloseBanner,
    ]
);

/// The platform clipboard as the kernel's clipboard port.
struct AppClipboard<'a>(&'a mut App);

impl Clipboard for AppClipboard<'_> {
    fn read_text(&mut self) -> Option<String> {
        self.0.read_from_clipboard().and_then(|item| item.text())
    }

    fn write_text(&mut self, text: String) {
        self.0.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

/// The text view.
pub struct Editor {
    buffer: Buffer,
    /// The file, the encoding and BOM a save writes, and the Save as UTF-8
    /// offer.
    target: SaveTarget,
    /// Set when the file opened with bytes a save would not keep: edits and
    /// saves are refused.
    read_only: Option<ReadOnlyReason>,
    /// The buffer's revision when it was opened or last saved.
    saved_revision: u64,
    focus_handle: FocusHandle,
    /// The text that an input method is composing, as a byte range.
    marked_range: Option<Range<usize>>,
    /// The first visible line, in lines from the top. Fractional while a
    /// pixel scroll is between lines.
    scroll_lines: f32,
    /// How far the text is scrolled to the left.
    scroll_x: Pixels,
    /// Set when the caret moved: the next frame scrolls sideways to show it.
    follow_caret_x: bool,
    layout: Option<Layout>,
    status: SharedString,
    selecting: bool,
    /// How many frames painted the text, for the smoke driver.
    paint_count: u64,
    /// The window's content size when the text was last painted.
    painted_viewport: Size<Pixels>,
    /// How many mouse presses and releases the text received, for the smoke
    /// driver.
    mouse_downs: u64,
    mouse_ups: u64,
    /// The plugins, the panels and the shortcuts of the window.
    tools: Entity<WindowTools>,
    /// The list of all commands, while it is open.
    palette: Option<Entity<Palette>>,
    /// The content key of the last painted frame, and the first frame that
    /// showed it, as GPUI numbers frames: for the benchmark hooks.
    painted_content: ((u64, u64), u64),
    /// What the highlighters of plugins say about the text.
    colors: Colors,
    /// What a renderer of a plugin shows, in place of the text or beside it.
    view: Option<DocumentView>,
    /// Recovery checkpoints of the document, and the offer of what a crash
    /// left.
    recovery: Recovery,
    /// The focus, window and quit hooks of the recovery checkpoints.
    subscriptions: Vec<Subscription>,
    /// The watch on the file and what a change on disk did.
    external: External,
    /// Why the last save wrote nothing, until one does or the user knows it.
    save_failure: Option<String>,
    drawn_banners: banner::SharedDrawn,
    /// When the text is saved without a key press, if autosave is on.
    autosave: AutosaveState,
    /// Set in the window that shows the file as it is on disk, for Compare:
    /// edits and saves are refused.
    comparison: bool,
    /// Set for a tab of the last session until its file is read: there is no text
    /// yet, and nothing may be saved.
    waiting: Option<Waiting>,
}

impl Editor {
    /// A view over `document`, saved to `path`.
    pub fn new(
        document: Document,
        path: Option<PathBuf>,
        recovery: Recovery,
        tools: Entity<WindowTools>,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = Config::settings(cx);
        let mut buffer = document.buffer;
        buffer.set_undo_budget(settings.undo_budget);
        let status = document
            .read_only
            .map_or_default(|reason| read_only_warning(reason, document.format));
        let mut editor = Self {
            saved_revision: buffer.revision(),
            buffer,
            target: SaveTarget::new(path, document.format, document.known),
            read_only: document.read_only,
            focus_handle: cx.focus_handle(),
            marked_range: None,
            scroll_lines: 0.,
            scroll_x: px(0.),
            follow_caret_x: false,
            layout: None,
            status: status.into(),
            selecting: false,
            paint_count: 0,
            painted_viewport: Size::default(),
            mouse_downs: 0,
            mouse_ups: 0,
            tools,
            palette: None,
            painted_content: ((u64::MAX, u64::MAX), 0),
            colors: Colors::default(),
            view: None,
            recovery,
            subscriptions: Vec::new(),
            external: External::new(settings.reload),
            save_failure: None,
            drawn_banners: banner::SharedDrawn::default(),
            autosave: AutosaveState::new(&settings),
            comparison: false,
            waiting: None,
        };
        editor.sync_shortcuts(cx);
        editor
    }

    /// A read-only view of `document`, the file at `path` as it is on disk,
    /// for Compare. It has no recovery and no watch.
    fn comparison(
        document: Document,
        path: PathBuf,
        tools: Entity<WindowTools>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            comparison: true,
            status: strings::COMPARISON_OPENED.into(),
            ..Self::new(document, Some(path), Recovery::none(), tools, cx)
        }
    }

    /// Hooks the recovery checkpoints to `window`: a checkpoint when the
    /// text or the window loses the focus, and the end of the session when
    /// the window closes or the app quits.
    pub fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting.is_some() || !self.subscriptions.is_empty() {
            return;
        }
        let blur = cx.on_blur(&self.focus_handle, window, |editor, _, cx| {
            editor.checkpoint_on_focus_loss(cx);
        });
        let activation = cx.observe_window_activation(window, |editor, window, cx| {
            if window.is_window_active() {
                // Back from another program, which may have changed the
                // file while the watch missed it.
                editor.check_file(window, cx);
            } else {
                editor.checkpoint_on_focus_loss(cx);
            }
        });
        // GPUI reports a blur only in the active window; in one that never
        // became active, as under X11 without a window manager, the focus
        // can still leave the text, and this catches it.
        let focus_lost = cx.on_focus_lost(window, |editor, _, cx| {
            editor.checkpoint_on_focus_loss(cx);
        });
        self.close_recovery_at_the_end(cx);
        self.watch_file(window, cx);
        let config = cx.observe_global_in::<Config>(window, Self::configure);
        self.subscriptions = vec![blur, activation, focus_lost, config];
    }

    /// Follows a changed configuration (R-027).
    fn configure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = Config::settings(cx);
        self.buffer.set_undo_budget(settings.undo_budget);
        self.external.set_reload(settings.reload);
        self.configure_autosave(&settings, window, cx);
        cx.notify();
    }

    /// The same for the tools of the window, which the window asks one of its
    /// documents to do: a call of a plugin needs a text.
    fn configure_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.configure_plugins(&Config::settings(cx), window, cx);
        self.sync_shortcuts(cx);
        cx.notify();
    }

    /// The document's name in messages: its file, or "untitled".
    fn document_name(&self) -> String {
        self.target.path().map_or_else(
            || strings::THE_UNTITLED_DOCUMENT.to_owned(),
            |path| path.display().to_string(),
        )
    }

    /// The window title: the name of the document and of the program.
    pub fn title(&self) -> String {
        strings::window_title(&self.name())
    }

    /// The file name, or "untitled".
    fn name(&self) -> String {
        let name = self
            .target
            .path()
            .and_then(Path::file_name)
            .map_or_else(|| strings::UNTITLED.into(), |name| name.to_string_lossy());
        if self.comparison {
            strings::on_disk(&name)
        } else {
            name.into_owned()
        }
    }

    /// The first visible line, counted from 0.
    fn top_line(&self) -> usize {
        floor_to_line(self.scroll_lines)
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        self.buffer.delete_backward();
        self.text_changed(window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        self.buffer.delete_forward();
        self.text_changed(window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.move_left(false);
        self.selection_changed(window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.move_right(false);
        self.selection_changed(window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.move_left(true);
        self.selection_changed(window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.move_right(true);
        self.selection_changed(window, cx);
    }

    /// Runs a caret movement of the kernel and shows the result.
    fn navigate(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        movement: impl FnOnce(&mut Buffer),
    ) {
        movement(&mut self.buffer);
        self.selection_changed(window, cx);
    }

    /// Registers the caret movements of the kernel on `element`.
    fn with_movements(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &Home, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_line_start(false));
            }))
            .on_action(cx.listener(|this, _: &End, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_line_end(false));
            }))
            .on_action(cx.listener(|this, _: &SelectHome, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_line_start(true));
            }))
            .on_action(cx.listener(|this, _: &SelectEnd, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_line_end(true));
            }))
            .on_action(cx.listener(|this, _: &WordLeft, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_word_left(false));
            }))
            .on_action(cx.listener(|this, _: &WordRight, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_word_right(false));
            }))
            .on_action(cx.listener(|this, _: &SelectWordLeft, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_word_left(true));
            }))
            .on_action(cx.listener(|this, _: &SelectWordRight, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_word_right(true));
            }))
            .on_action(cx.listener(|this, _: &Up, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_vertical(-1, false));
            }))
            .on_action(cx.listener(|this, _: &Down, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_vertical(1, false));
            }))
            .on_action(cx.listener(|this, _: &SelectUp, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_vertical(-1, true));
            }))
            .on_action(cx.listener(|this, _: &SelectDown, window, cx| {
                this.navigate(window, cx, |buffer| buffer.move_vertical(1, true));
            }))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| {
                let rows = this.page_rows();
                this.navigate(window, cx, |buffer| buffer.move_vertical(-rows, false));
            }))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| {
                let rows = this.page_rows();
                this.navigate(window, cx, |buffer| buffer.move_vertical(rows, false));
            }))
            .on_action(cx.listener(|this, _: &SelectPageUp, window, cx| {
                let rows = this.page_rows();
                this.navigate(window, cx, |buffer| buffer.move_vertical(-rows, true));
            }))
            .on_action(cx.listener(|this, _: &SelectPageDown, window, cx| {
                let rows = this.page_rows();
                this.navigate(window, cx, |buffer| buffer.move_vertical(rows, true));
            }))
    }

    /// The number of whole text rows the view shows, at least 1: one page.
    fn page_rows(&self) -> isize {
        let rows = self.layout.as_ref().map_or(1., |layout| {
            (f32::from(layout.bounds.size.height) / f32::from(layout.line_height)).floor()
        });
        // Truncation is intended: a view never shows billions of rows.
        #[allow(clippy::cast_possible_truncation)]
        let rows = rows.max(1.) as isize;
        rows
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.set_selection(Selection::new(0, self.buffer.len()));
        self.selection_changed(window, cx);
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        self.buffer.insert(status::new_line(&self.buffer));
        self.text_changed(window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.buffer.undo() {
            self.text_changed(window, cx);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.buffer.redo() {
            self.text_changed(window, cx);
        }
    }

    /// Closes the banner of a save that failed; a read-only warning stays.
    fn dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        self.target.withdraw_offer();
        self.save_failure = None;
        let format = self.target.format();
        self.status = self
            .read_only
            .map_or_default(|reason| read_only_warning(reason, format))
            .into();
        cx.notify();
    }

    fn path_display(&self) -> String {
        self.target
            .path()
            .map_or_else(String::new, |path| path.display().to_string())
    }

    /// Shows a failure in the status line and on standard error.
    fn report(&mut self, message: String, cx: &mut Context<Self>) {
        eprintln!("pleat: {message}");
        self.status = message.into();
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.buffer.copy(&mut AppClipboard(cx));
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.buffer.cut(&mut AppClipboard(cx)) {
            self.text_changed(window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.buffer.paste(&mut AppClipboard(cx)) {
            self.text_changed(window, cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mouse_downs += 1;
        let Some(offset) = self.offset_for_position(event.position) else {
            return;
        };
        self.selecting = true;
        let anchor = if event.modifiers.shift {
            self.buffer.selection().anchor()
        } else {
            offset
        };
        self.set_selection(Selection::new(anchor, offset));
        self.selection_changed(window, cx);
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.mouse_ups += 1;
        self.selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selecting || event.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        if let Some(offset) = self.offset_for_position(event.position) {
            let anchor = self.buffer.selection().anchor();
            self.set_selection(Selection::new(anchor, offset));
            self.selection_changed(window, cx);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let lines = match event.delta {
            ScrollDelta::Lines(delta) => -delta.y,
            ScrollDelta::Pixels(delta) => -f32::from(delta.y) / f32::from(window.line_height()),
        };
        self.scroll_to(self.scroll_lines + lines);
        // The frame clamps the right end, where it knows the line widths.
        let sideways = event.delta.pixel_delta(window.line_height()).x;
        self.scroll_x = (self.scroll_x - sideways).max(px(0.));
        cx.notify();
    }

    fn scroll_to(&mut self, lines: f32) {
        let last = self.buffer.line_count().saturating_sub(1);
        self.scroll_lines = lines.clamp(0., line_to_f32(last));
    }

    /// Sets a selection that the view computed from the kernel's own
    /// offsets, so the kernel accepts it.
    fn set_selection(&mut self, selection: Selection) {
        if let Err(error) = self.buffer.set_selection(selection) {
            eprintln!("pleat: rejected selection {selection:?}: {error}");
            log::error("rejected a selection", &[]);
        }
    }

    /// Clears the status line, and a pending Save as UTF-8 offer: the offer was
    /// for the text as it was.
    fn text_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        self.status = SharedString::default();
        self.withdraw_utf8_offer();
        self.move_colors();
        self.scroll_to_caret();
        window.notify_text_input_changed(&self.focus_handle);
        self.schedule_checkpoint(cx);
        self.text_edited(window, cx);
        cx.notify();
    }

    fn selection_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_caret();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    /// Scrolls the least distance that shows the caret's whole line; the
    /// next frame scrolls sideways to the caret.
    fn scroll_to_caret(&mut self) {
        self.follow_caret_x = true;
        let Ok(line) = self.buffer.line_of(self.buffer.selection().head()) else {
            return;
        };
        let rows = self.layout.as_ref().map_or(1., |layout| {
            (f32::from(layout.bounds.size.height) / f32::from(layout.line_height)).floor()
        });
        let line = line_to_f32(line);
        if line < self.scroll_lines {
            self.scroll_to(line);
        } else if line + 1. > self.scroll_lines + rows {
            self.scroll_to(line + 1. - rows.max(1.));
        }
    }

    /// The text offset nearest to a window position, from the last layout.
    fn offset_for_position(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let line = layout
            .lines
            .iter()
            .find(|line| position.y < line.origin.y + layout.line_height)
            .or_else(|| layout.lines.last())?;
        let index = line.geometry.offset_for_x(position.x - line.origin.x);
        Some(line.range.start + index)
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = Rc::clone(&self.drawn_banners);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .on_children_prepainted(move |children, _, _| drawn.borrow_mut().note(children))
            .on_action(cx.listener(Self::press))
            .children(self.banner_elements(cx))
            .child(self.content(cx))
            .children(self.palette.clone())
    }
}

impl Editor {
    /// The text, the view of a renderer, or both.
    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(problem) = self.missing() {
            return self.placeholder(problem, cx);
        }
        match self.view_element(cx) {
            Some(view) if self.has_preview() => self.preview_area(view, cx),
            view => {
                let content = div().flex_1().min_h_0().w_full().flex().flex_row();
                // Around it, so its margins do not make it wider than the view.
                let text = div().flex_1().min_w_0().flex().child(self.text_area(cx));
                let content = content.child(text);
                content.children(view).into_any_element()
            }
        }
    }

    /// Registers the commands that do not need the text in view on `element`.
    fn with_commands(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::save_as_utf8))
            .on_action(cx.listener(Self::reopen_with_next_encoding))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::recover))
            .on_action(cx.listener(Self::discard_recovery))
            .on_action(cx.listener(Self::reload_from_disk))
            .on_action(cx.listener(Self::overwrite))
            .on_action(cx.listener(Self::compare_with_disk))
            .on_action(cx.listener(Self::show_palette))
            .on_action(cx.listener(Self::show_panels))
            .on_action(cx.listener(Self::show_preview))
            .on_action(cx.listener(Self::show_split_view))
            .on_action(|_: &KeepPluginsOff, _, cx| safe_mode::choose(Plugins::Off, cx))
            .on_action(|_: &TurnPluginsOn, _, cx| safe_mode::choose(Plugins::On, cx))
    }

    /// The text with its keys and its mouse.
    fn text_area(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .px(px(TEXT_MARGIN))
            .key_context("Editor")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .map(|element| Self::with_movements(element, cx))
            .map(|element| Self::with_commands(element, cx))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(TextElement {
                editor: cx.entity(),
            })
    }
}
