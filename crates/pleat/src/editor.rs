//! The text view of the prototype (plan increments 4a, 4b and 4c): one file
//! over the kernel, with typing, a caret and a selection, bidirectional text,
//! scrolling, the clipboard, open and save through the platform's file
//! dialog, and the sample plugin's command.
//!
//! The kernel owns the text and the selection. This view lays out only the
//! visible lines and keeps the scroll position.

mod autosave;
mod external;
mod panel;
mod quarantine;
mod recovery;
mod safe_mode;
mod windows;

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Div, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad,
    PathPromptOptions, Pixels, Point, ScrollDelta, ScrollEvent, ShapedLine, SharedString, Size,
    Style, Subscription, TextRun, UTF16Selection, Window, actions, div, fill, point, prelude::*,
    px, relative, rgb, rgba, size,
};
use pleat_files::external::Known;
use pleat_files::{FileFormat, ReadOnlyReason, TextEncoding};
use pleat_kernel::{Buffer, Clipboard, Selection};
use pleat_plugins::{
    Diagnostic, Grants, Limits, Mode, PluginFile, PluginHost, Policy, Problem, Quarantine, Settings,
};

use crate::caret::{LineGeometry, shaping_text};
use crate::save_target::{SaveError, SaveTarget};
use autosave::AutosaveState;
use external::External;
use panel::Panel;
pub use recovery::{Recovery, end_at_quit};
pub use safe_mode::Plugins;
pub use windows::window_showing;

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
        Copy,
        Cut,
        Paste,
        RunPlugin,
        ShowPanel,
        KeepPluginsOff,
        TurnPluginsOn,
        Close,
    ]
);

/// The key bindings of the prototype (Linux and Windows).
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, None),
        KeyBinding::new("delete", Delete, None),
        KeyBinding::new("left", Left, None),
        KeyBinding::new("right", Right, None),
        KeyBinding::new("shift-left", SelectLeft, None),
        KeyBinding::new("shift-right", SelectRight, None),
        KeyBinding::new("home", Home, None),
        KeyBinding::new("end", End, None),
        KeyBinding::new("shift-home", SelectHome, None),
        KeyBinding::new("shift-end", SelectEnd, None),
        KeyBinding::new("ctrl-left", WordLeft, None),
        KeyBinding::new("ctrl-right", WordRight, None),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, None),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, None),
        KeyBinding::new("up", Up, None),
        KeyBinding::new("down", Down, None),
        KeyBinding::new("shift-up", SelectUp, None),
        KeyBinding::new("shift-down", SelectDown, None),
        KeyBinding::new("pageup", PageUp, None),
        KeyBinding::new("pagedown", PageDown, None),
        KeyBinding::new("shift-pageup", SelectPageUp, None),
        KeyBinding::new("shift-pagedown", SelectPageDown, None),
        KeyBinding::new("ctrl-a", SelectAll, None),
        KeyBinding::new("enter", Newline, None),
        KeyBinding::new("ctrl-z", Undo, None),
        KeyBinding::new("ctrl-shift-z", Redo, None),
        KeyBinding::new("ctrl-y", Redo, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-shift-s", SaveAs, None),
        KeyBinding::new("f6", ReopenWithNextEncoding, None),
        KeyBinding::new("f8", SaveAsUtf8, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("f9", Recover, None),
        KeyBinding::new("shift-f9", DiscardRecovery, None),
        KeyBinding::new("alt-r", ReloadFromDisk, None),
        KeyBinding::new("alt-o", Overwrite, None),
        KeyBinding::new("alt-c", CompareWithDisk, None),
        KeyBinding::new("ctrl-o", Open, None),
        KeyBinding::new("ctrl-c", Copy, None),
        KeyBinding::new("ctrl-x", Cut, None),
        KeyBinding::new("ctrl-v", Paste, None),
        KeyBinding::new("f4", ShowPanel, None),
        KeyBinding::new("f5", RunPlugin, None),
        KeyBinding::new("f7", KeepPluginsOff, None),
        KeyBinding::new("shift-f7", TurnPluginsOn, None),
        KeyBinding::new("ctrl-w", Close, None),
    ]);
}

/// A file's text with the format it was read in.
#[derive(Default)]
pub struct Document {
    buffer: Buffer,
    format: FileFormat,
    /// Set when the file must not be saved over (spec R-008).
    read_only: Option<ReadOnlyReason>,
    /// What was known of the file when it was read.
    known: Known,
}

/// Reads the file named at startup. A missing file gives an empty UTF-8
/// document; save creates it.
///
/// # Errors
///
/// Fails if the file cannot be read.
pub fn load(path: &Path) -> io::Result<Document> {
    match read_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Document::default()),
        result => result,
    }
}

/// Reads an existing file and detects its encoding: a missing file is an
/// error, as when the file picked in the Open dialog is gone before it is
/// read.
///
/// # Errors
///
/// Fails if the file cannot be read. Bytes that are invalid in the encoding
/// do not fail: the document opens read-only.
pub fn read_file(path: &Path) -> io::Result<Document> {
    read_file_as(path, None)
}

/// Whether `text` differs from what its file holds: `file` is the file's
/// text, or None for an untitled document. A file that does not exist yet,
/// like an untitled document, holds nothing; one that cannot be read
/// counts as different, so nothing is lost on a guess.
fn differs_from_file(text: &str, file: Option<io::Result<String>>) -> bool {
    match file {
        Some(Ok(file)) => file != text,
        Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => true,
        None | Some(Err(_)) => !text.is_empty(),
    }
}

/// Reads an existing file in `encoding`, or in the detected one.
fn read_file_as(path: &Path, encoding: Option<TextEncoding>) -> io::Result<Document> {
    let (bytes, known) = pleat_files::external::read(path)?;
    let decoded = pleat_files::decode(bytes, encoding);
    Ok(Document {
        buffer: Buffer::from_text(&decoded.text),
        format: decoded.format,
        read_only: decoded.read_only,
        known,
    })
}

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

/// The lines laid out in the last frame.
struct Layout {
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    lines: Vec<LaidOutLine>,
    /// Where the caret was drawn, if its line was laid out.
    caret: Option<Bounds<Pixels>>,
    /// How many pieces of the selection were drawn.
    selection_pieces: usize,
    /// How many pieces of the composed input method text's underline were
    /// drawn.
    marked_pieces: usize,
}

struct LaidOutLine {
    /// The line number, counted from 0.
    line: usize,
    /// Whether paint drew the line; false until then and after an error.
    painted: bool,
    /// The byte range of the line without its line break.
    range: Range<usize>,
    shaped: ShapedLine,
    /// Where each offset of the line is drawn, relative to `origin`.
    geometry: LineGeometry,
    origin: Point<Pixels>,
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
    /// The host with the sample plugin, read by the first run of its command,
    /// which also starts it: the Wasmi engine is created only then (R-013).
    plugins: Option<PluginHost>,
    /// The panel of a plugin beside the text, while it is open.
    panel: Option<Entity<Panel>>,
    /// The content key of the last painted frame, and the first frame that
    /// showed it, as GPUI numbers frames: for the benchmark hooks.
    painted_content: ((u64, u64), u64),
    /// Recovery checkpoints of the document, and the offer of what a crash
    /// left.
    recovery: Recovery,
    /// The focus, window and quit hooks of the recovery checkpoints.
    subscriptions: Vec<Subscription>,
    /// The watch on the file and what a change on disk did.
    external: External,
    /// When the text is saved without a key press, if autosave is on.
    autosave: AutosaveState,
    /// Set in the window that shows the file as it is on disk, for Compare:
    /// edits and saves are refused.
    comparison: bool,
}

/// What a message about a failure adds when a plugin does not run any more, as
/// the `new` diagnostics say, but not what it has `said` already.
fn plugin_state(new: &[Diagnostic], said: &str) -> String {
    let mut problems = new.iter().map(|diagnostic| &diagnostic.problem);
    if problems.clone().any(|p| *p == Problem::Quarantined) {
        let disabled = said.contains(&Problem::Quarantined.to_string());
        let state = if disabled { "" } else { ". It is now disabled" };
        return state.to_owned();
    }
    let restart = problems.find_map(|problem| match problem {
        Problem::Restart(error) => Some((problem.to_string(), error.to_string())),
        _ => None,
    });
    match restart {
        Some((problem, _)) if said.contains(&problem) => String::new(),
        Some((_, error)) if said.contains(&error) => ". It did not start again".to_owned(),
        Some((_, error)) => format!(". It did not start again: {error}"),
        None => String::new(),
    }
}

/// The status line: the position, then the recovery notice, which stays
/// until its cause is gone, then the last message. A message never replaces
/// the notice (spec R-009).
fn status_text(position: String, notice: Option<&str>, message: &str) -> String {
    let mut line = position;
    for part in notice.into_iter().chain([message]) {
        if !part.is_empty() {
            line = format!("{line}  ·  {part}");
        }
    }
    line
}

/// The encoding's name, and whether a BOM is written.
fn format_name(format: FileFormat) -> String {
    let name = format.encoding.name();
    if format.bom {
        format!("{name} with BOM")
    } else {
        name.to_owned()
    }
}

/// The warning a read-only document shows. Offsets count bytes from the
/// start of the file.
fn read_only_warning(reason: ReadOnlyReason, format: FileFormat) -> String {
    let encoding = format.encoding.name();
    let problem = match reason {
        ReadOnlyReason::InvalidBytes { offset } => {
            format!("invalid {encoding} bytes at byte {offset}")
        }
        ReadOnlyReason::WouldChange { offset } => {
            format!("saving as {encoding} would change the bytes from byte {offset}")
        }
    };
    format!("Read-only: {problem}. F6: reopen with another encoding")
}

/// The file name of the compiled sample plugin, which the prototype loads
/// from the folder of its own binary (plan increment 4c).
const SAMPLE_PLUGIN: &str = "uppercase.wasm";
/// Names another file in that folder, for the native sample, until
/// `pleat.toml` lists the installed plugins (plan increment 12).
const PLUGIN_FILE_ENV: &str = "PLEAT_PLUGIN_FILE";
/// `on` trusts the sample plugin to run as native code, until `pleat.toml`
/// has `native_trusted` (plan increment 12, R-025).
const PLUGIN_NATIVE_ENV: &str = "PLEAT_PLUGIN_NATIVE_TRUSTED";
/// Gives the SHA-256 of the sample plugin until `pleat.toml` records the
/// digests of the installed plugins (plan increment 12). Without it, the
/// plugin is not trusted (R-025).
const PLUGIN_DIGEST_ENV: &str = "PLEAT_PLUGIN_DIGEST";
/// Names the capabilities that the sample plugin gets, with commas between
/// them, until `pleat.toml` grants them (plan increment 12). Without it, the
/// plugin gets none (R-014).
const PLUGIN_GRANTS_ENV: &str = "PLEAT_PLUGIN_GRANTS";
/// The command that the sample plugin registers.
const SAMPLE_COMMAND: &str = "example.upper.run";

impl Editor {
    /// A view over `document`, saved to `path`.
    pub fn new(
        document: Document,
        path: Option<PathBuf>,
        recovery: Recovery,
        cx: &mut Context<Self>,
    ) -> Self {
        let status = document
            .read_only
            .map_or_default(|reason| read_only_warning(reason, document.format));
        Self {
            saved_revision: document.buffer.revision(),
            buffer: document.buffer,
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
            plugins: None,
            panel: None,
            painted_content: ((u64::MAX, u64::MAX), 0),
            recovery,
            subscriptions: Vec::new(),
            external: External::new(),
            autosave: AutosaveState::new(),
            comparison: false,
        }
    }

    /// A read-only view of `document`, the file at `path` as it is on disk,
    /// for Compare. It has no recovery and no watch.
    fn comparison(document: Document, path: PathBuf, cx: &mut Context<Self>) -> Self {
        Self {
            comparison: true,
            status: "Read-only: the file as it is on disk now".into(),
            ..Self::new(document, Some(path), Recovery::none(), cx)
        }
    }

    /// Hooks the recovery checkpoints to `window`: a checkpoint when the
    /// text or the window loses the focus, and the end of the session when
    /// the window closes or the app quits.
    pub fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        Self::stop_plugins_at_the_end(cx);
        self.watch_file(window, cx);
        self.subscriptions = vec![blur, activation, focus_lost];
    }

    /// Tells the plugins to stop when the window closes or the app quits.
    /// The recovery session is closed from its own hooks, whatever a plugin
    /// does. Fuel ends a WASM plugin that does not return.
    fn stop_plugins_at_the_end(cx: &Context<Self>) {
        cx.on_release(|editor, cx| editor.stop_plugins(cx)).detach();
        cx.on_app_quit(|editor, cx| {
            editor.stop_plugins(cx);
            std::future::ready(())
        })
        .detach();
    }

    fn stop_plugins(&mut self, cx: &App) {
        let Some(mut host) = self.plugins.take() else {
            return;
        };
        let known = host.diagnostics().len();
        host.stop();
        // No window is left to show them.
        for diagnostic in &host.diagnostics()[known..] {
            eprintln!("pleat: {diagnostic}");
        }
        if let Err(error) = quarantine::save(cx) {
            eprintln!("pleat: {error}");
        }
    }

    /// The document's name in messages: its file, or "untitled".
    fn document_name(&self) -> String {
        self.target.path().map_or_else(
            || "the untitled document".to_owned(),
            |path| path.display().to_string(),
        )
    }

    /// The window title: the file name, or "untitled".
    pub fn title(&self) -> String {
        let name = self
            .target
            .path()
            .and_then(Path::file_name)
            .map_or_else(|| "untitled".into(), |name| name.to_string_lossy());
        if self.comparison {
            format!("{name} on disk - pleat")
        } else {
            format!("{name} - pleat")
        }
    }

    /// The first visible line, counted from 0.
    fn top_line(&self) -> usize {
        floor_to_line(self.scroll_lines)
    }

    /// The first line drawn at the top of the text in the last frame,
    /// counted from 0. `None` if that line was not painted.
    pub fn painted_top_line(&self) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        layout
            .lines
            .iter()
            .find(|line| line.origin.y + layout.line_height > layout.bounds.top())
            .filter(|line| line.painted)
            .map(|line| line.line)
    }

    /// Whether the last frame drew the whole caret inside the text bounds.
    pub fn caret_drawn_inside(&self) -> bool {
        self.layout.as_ref().is_some_and(|layout| {
            layout.caret.is_some_and(|caret| {
                caret.left() >= layout.bounds.left()
                    && caret.right() <= layout.bounds.right()
                    && caret.top() >= layout.bounds.top()
                    && caret.bottom() <= layout.bounds.bottom()
            })
        })
    }

    /// Where the text was laid out in the last frame.
    pub fn text_bounds(&self) -> Option<Bounds<Pixels>> {
        self.layout.as_ref().map(|layout| layout.bounds)
    }

    /// Where the last frame drew the caret.
    pub fn painted_caret(&self) -> Option<Bounds<Pixels>> {
        self.layout.as_ref().and_then(|layout| layout.caret)
    }

    /// How many pieces of the selection the last frame drew.
    pub fn painted_selection_pieces(&self) -> usize {
        self.layout
            .as_ref()
            .map_or(0, |layout| layout.selection_pieces)
    }

    /// How many pieces of the composed text's underline the last frame drew.
    pub fn painted_marked_pieces(&self) -> usize {
        self.layout
            .as_ref()
            .map_or(0, |layout| layout.marked_pieces)
    }

    /// The selection's anchor and head, as byte offsets.
    pub fn selection(&self) -> (usize, usize) {
        let selection = self.buffer.selection();
        (selection.anchor(), selection.head())
    }

    /// How many frames painted the text.
    pub fn paint_count(&self) -> u64 {
        self.paint_count
    }

    /// How many mouse presses and releases the text received.
    pub fn mouse_clicks(&self) -> (u64, u64) {
        (self.mouse_downs, self.mouse_ups)
    }

    /// The window's content size when the text was last painted.
    pub fn painted_viewport(&self) -> Size<Pixels> {
        self.painted_viewport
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
        self.buffer.insert("\n");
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

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        let format = self.target.format();
        match self.target.path().map(Path::to_path_buf) {
            Some(path) => self.write_to(path, format, false, window, cx),
            None => self.prompt_save(format, window, cx),
        }
    }

    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_save(self.target.format(), window, cx);
    }

    /// Asks for a file name in the platform's save dialog, then saves there
    /// in `format`. The answer is dropped if another document was opened
    /// while the dialog was up.
    fn prompt_save(&mut self, format: FileFormat, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        let document = self.target.document();
        let directory = self.target.path().and_then(Path::parent).map_or_else(
            || std::env::current_dir().unwrap_or_default(),
            Path::to_path_buf,
        );
        let name = self
            .target
            .path()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        let chosen = cx.prompt_for_new_path(&directory, name.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |editor, window, cx| match chosen {
                Ok(Ok(Some(_))) if !editor.target.is_current(document) => {
                    editor.report(
                        "Not saved: another document was opened during Save As".to_owned(),
                        cx,
                    );
                }
                // Picked in the dialog: an explicit choice, also over a
                // file that changed on disk.
                Ok(Ok(Some(path))) => editor.write_to(path, format, true, window, cx),
                Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    editor.report(format!("Cannot show the save dialog: {error:#}"), cx);
                }
                Err(_) => editor.report("The save dialog closed without an answer".to_owned(), cx),
            })
        })
        .detach();
    }

    /// Asks for a file in the platform's open dialog, then opens it in place
    /// of the current one. Unsaved changes are discarded (the prototype has
    /// no prompt; R-048 leaves it open).
    fn open(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |editor, window, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        editor.open_path(path, window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    editor.report(format!("Cannot show the open dialog: {error:#}"), cx);
                }
                Err(_) => editor.report("The open dialog closed without an answer".to_owned(), cx),
            })
        })
        .detach();
    }

    /// The file the text is saved to, if any.
    pub fn path(&self) -> Option<&Path> {
        self.target.path()
    }

    /// Opens the file at `path` in place of the current one, or shows the
    /// other window that has it open.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(other) = Self::other_window_showing(&path, window, cx) {
            other
                .update(cx, |_, window, _| window.activate_window())
                .ok();
            self.report(format!("{} is open in another window", path.display()), cx);
            return;
        }
        match read_file(&path) {
            Ok(document) => self.show_document(document, path, window, cx),
            Err(error) => self.report(format!("Cannot open {}: {error}", path.display()), cx),
        }
    }

    /// Whether the text differs from the file as last opened or saved. A
    /// revision equal to the saved one means no; otherwise, since undo also
    /// counts as a revision, the file is read again and compared.
    fn has_unsaved_edits(&self, path: &Path) -> bool {
        self.buffer.revision() != self.saved_revision
            && !read_file_as(path, Some(self.target.format().encoding))
                .is_ok_and(|file| file.buffer.text() == self.buffer.text())
    }

    /// Whether showing other text would lose edits: text that differs from
    /// the file, or any text in an untitled document.
    fn has_edits_to_lose(&self) -> bool {
        if !self.is_modified() {
            return false;
        }
        let file = self.target.path().map(|path| {
            read_file_as(path, Some(self.target.format().encoding)).map(|file| file.buffer.text())
        });
        differs_from_file(&self.buffer.text(), file)
    }

    /// Whether the buffer changed since it was opened or last saved, for the
    /// smoke driver.
    pub fn is_modified(&self) -> bool {
        self.buffer.revision() != self.saved_revision
    }

    /// Reads the file again in the encoding after the current one in
    /// [`TextEncoding::ALL`]. Refused while there are unsaved edits, which
    /// the reread would discard.
    fn reopen_with_next_encoding(
        &mut self,
        _: &ReopenWithNextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.target.path().map(Path::to_path_buf) else {
            self.report("Save the file before reopening it".to_owned(), cx);
            return;
        };
        if self.has_unsaved_edits(&path) {
            self.report(
                "Save or undo the edits before reopening with another encoding".to_owned(),
                cx,
            );
            return;
        }
        let next = TextEncoding::ALL
            .iter()
            .position(|&encoding| encoding == self.target.format().encoding)
            .map_or(TextEncoding::Utf8, |index| {
                TextEncoding::ALL[(index + 1) % TextEncoding::ALL.len()]
            });
        match read_file_as(&path, Some(next)) {
            Ok(document) => self.show_document(document, path, window, cx),
            Err(error) => self.report(format!("Cannot open {}: {error}", path.display()), cx),
        }
    }

    /// Answers the offer of a save that the file's encoding could not
    /// represent: saves as UTF-8 without a BOM where that save went. Without
    /// a visible offer it writes nothing, so F8 never converts a file the
    /// user did not just try to save.
    fn save_as_utf8(&mut self, _: &SaveAsUtf8, window: &mut Window, cx: &mut Context<Self>) {
        match self.target.utf8_destination() {
            Some(path) => {
                // An Alt+O refused for its encoding stays an overwrite.
                let overwrite = self.target.utf8_overwrite();
                self.write_to(path, FileFormat::default(), overwrite, window, cx);
            }
            None => self.report(
                "F8 answers a save that was refused: save first".to_owned(),
                cx,
            ),
        }
    }

    /// Cancels the offer in the status line; a read-only warning stays.
    fn dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        self.target.withdraw_offer();
        self.withdraw_reload_confirmation();
        let format = self.target.format();
        self.status = self
            .read_only
            .map_or_default(|reason| read_only_warning(reason, format))
            .into();
        cx.notify();
    }

    /// Says why the document cannot change, if it is read-only.
    fn refuse_read_only(&mut self, cx: &mut Context<Self>) -> bool {
        if self.comparison {
            self.report(
                "Read-only: this window shows the file as it is on disk".to_owned(),
                cx,
            );
            return true;
        }
        let Some(reason) = self.read_only else {
            return false;
        };
        self.report(read_only_warning(reason, self.target.format()), cx);
        true
    }

    /// Shows `document`, read from `path`, in place of the current one.
    pub fn show_document(
        &mut self,
        document: Document,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_recovery_document(cx);
        self.saved_revision = document.buffer.revision();
        self.target.opened(path, document.format, document.known);
        self.show_buffer(document.buffer, document.read_only, window, cx);
        self.in_step(window, cx);
        self.status = match self.read_only {
            Some(reason) => read_only_warning(reason, self.target.format()),
            None => format!("Opened {}", self.path_display()),
        }
        .into();
    }

    /// Shows `buffer` in place of the current text, from the top.
    fn show_buffer(
        &mut self,
        buffer: Buffer,
        read_only: Option<ReadOnlyReason>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.buffer = buffer;
        // The new buffer starts at revision 0 again, so a plugin must not take
        // it for the old one.
        if let Some(host) = &mut self.plugins {
            host.close_document();
        }
        self.sync_panel(window, cx);
        self.read_only = read_only;
        self.scroll_lines = 0.;
        self.scroll_x = px(0.);
        self.layout = None;
        window.set_window_title(&self.title());
        self.text_changed(window, cx);
    }

    /// Identifies what the view shows: the document and its revision. Each
    /// edit and each opened document gives a new key.
    pub fn content_key(&self) -> (u64, u64) {
        (self.target.document(), self.buffer.revision())
    }

    /// The first frame that showed the content with `key`, as GPUI numbers
    /// frames, if the last painted frame shows it.
    pub fn frame_showing(&self, key: (u64, u64)) -> Option<u64> {
        let (painted, frame) = self.painted_content;
        (painted == key).then_some(frame)
    }

    /// Scrolls by `lines`, down when positive; past the last line, back to
    /// the top. The benchmark's programmatic scrolling.
    pub fn scroll_round(&mut self, lines: f32, cx: &mut Context<Self>) {
        let last = line_to_f32(self.buffer.line_count().saturating_sub(1));
        let next = self.scroll_lines + lines;
        self.scroll_lines = if next > last { 0. } else { next.max(0.) };
        cx.notify();
    }

    /// Writes the text to `path` in `format`, and on success makes them the
    /// document's path and format. When the format cannot represent the
    /// text, nothing is written and the status line offers Save as UTF-8.
    /// Over the document's file that changed on disk it writes only when
    /// `overwrite`, an explicit choice (R-011), and never over a file that
    /// another window has open (R-047).
    fn write_to(
        &mut self,
        path: PathBuf,
        format: FileFormat,
        overwrite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.refuse_open_elsewhere(&path, window, cx) {
            return;
        }
        let shown = path.display().to_string();
        match self
            .target
            .save(path.clone(), format, &self.buffer.text(), overwrite)
        {
            Ok(()) => {
                let message = format!("Saved {shown} as {}", format_name(format));
                self.saved(message, window, cx);
            }
            Err(SaveError::Conflict) => self.save_conflicted(cx),
            Err(SaveError::Unrepresentable(error)) => {
                self.report(format!("{error}. F8: save as UTF-8, Esc: cancel"), cx);
                // After the report, which withdraws any earlier offer.
                self.target.refused(path, overwrite);
            }
            Err(SaveError::Write(error)) => {
                // The text stays unsaved, so nothing is lost: R-011.
                self.report(
                    format!("Cannot save {shown}: {error}. Ctrl+Shift+S: save as"),
                    cx,
                );
            }
        }
    }

    /// The text is in its file now: nothing waits to be saved or recovered,
    /// and the status line says so with `message`.
    fn saved(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.saved_revision = self.buffer.revision();
        self.forget_checkpoints(self.saved_revision, cx);
        self.cancel_autosave();
        self.in_step(window, cx);
        self.status = message.into();
        window.set_window_title(&self.title());
        cx.notify();
    }

    /// Whether the text starts with `prefix`, for the smoke driver.
    pub fn text_starts_with(&self, prefix: &str) -> bool {
        self.buffer.text().starts_with(prefix)
    }

    /// The status line as drawn, for the smoke driver.
    pub fn status(&self, cx: &App) -> SharedString {
        self.status_line(cx)
    }

    fn path_display(&self) -> String {
        self.target
            .path()
            .map_or_else(String::new, |path| path.display().to_string())
    }

    /// Shows a failure in the status line and on standard error.
    /// It replaces a Save as UTF-8 offer, so the offer is withdrawn: F8
    /// acts only on an offer the user can see.
    fn report(&mut self, message: String, cx: &mut Context<Self>) {
        self.target.withdraw_offer();
        // Likewise a reload confirmation: Alt+R discards edits only right
        // after the message that says so.
        self.withdraw_reload_confirmation();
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

    /// Runs the sample plugin on the selection. Without a selection, or when
    /// the plugin fails, the text stays as it is and the status line says
    /// why.
    fn run_plugin(&mut self, _: &RunPlugin, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.buffer.selection().is_empty() {
            self.report("Select text to run the plugin".to_owned(), cx);
            return;
        }
        let Some(mut host) = self.plugin_host("The plugin did not run", cx) else {
            return;
        };
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        let result = host.run_command(SAMPLE_COMMAND, &mut self.buffer);
        self.plugins = Some(host);
        let said = result.as_ref().err().map(ToString::to_string);
        let said = said.unwrap_or_default();
        let failure = self.after_plugins(known, revision, &said, window, cx);
        if result.is_ok() {
            self.text_changed(window, cx);
            self.status = "Ran the sample plugin".into();
        } else {
            self.report(format!("The sample plugin failed: {said}{failure}"), cx);
        }
    }

    /// Takes the host with the sample plugin, which the first use reads. The
    /// caller puts it back. Without one, the status line says why, after
    /// `failure`.
    fn plugin_host(&mut self, failure: &str, cx: &mut Context<Self>) -> Option<PluginHost> {
        if Plugins::now(cx) != Plugins::On {
            self.report(format!("{failure}: plugins are off"), cx);
            return None;
        }
        if let Some(host) = self.plugins.take() {
            return Some(host);
        }
        let host = quarantine::shared(cx).and_then(|q| read_sample_plugin(&q));
        host.map_err(|message| self.report(message, cx)).ok()
    }

    /// Follows a call of the host, which had `known` diagnostics before it,
    /// when the text had `revision`: the text and the panel are up to date,
    /// and a newly disabled plugin is kept so. Returns what a message about
    /// a failure adds to what it has `said`.
    fn after_plugins(
        &mut self,
        known: usize,
        revision: u64,
        said: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let new = self
            .plugins
            .as_ref()
            .map_or(&[][..], |host| &host.diagnostics()[known..]);
        let state = plugin_state(new, said);
        // Also after a call that failed: an event may have edited the text.
        if self.buffer.revision() != revision {
            self.text_changed(window, cx);
        }
        self.sync_panel(window, cx);
        let unsaved = quarantine::save(cx)
            .err()
            .map_or_else(String::new, |error| {
                format!(". Pleat cannot keep it disabled after a restart: {error}")
            });
        format!("{state}{unsaved}")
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
        }
    }

    /// Clears the status line, and with it a pending Save as UTF-8 offer:
    /// the offer was for the text as it was.
    fn text_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        self.status = SharedString::default();
        self.target.withdraw_offer();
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

    /// The range that an input method addresses in UTF-16 code units, as
    /// byte offsets.
    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.buffer.utf16_to_offset(range.start);
        let end = self.buffer.utf16_to_offset(range.end);
        start.min(end)..end.max(start)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let convert = |offset| self.buffer.offset_to_utf16(offset).unwrap_or(0);
        convert(range.start)..convert(range.end)
    }

    /// Replaces `range` and keeps the caret's line in view.
    fn replace(&mut self, range: Range<usize>, text: &str) {
        if let Err(error) = self.buffer.replace(range, text) {
            eprintln!("pleat: rejected edit: {error}");
        }
        self.status = SharedString::default();
        self.target.withdraw_offer();
        self.scroll_to_caret();
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        self.buffer.slice(range).ok()
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.buffer.selection();
        Some(UTF16Selection {
            range: self.range_to_utf16(&selection.range()),
            reversed: selection.head() < selection.anchor(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_from_utf16(&range_utf16);
        self.set_selection(Selection::new(range.start, range.end));
        self.selection_changed(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.buffer.len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.buffer.selection().range());
        self.replace(range, text);
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        // Typed text comes this way, not through text_changed.
        self.schedule_checkpoint(cx);
        self.text_edited(window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.buffer.selection().range());
        self.replace(range.clone(), text);
        self.marked_range = (!text.is_empty()).then(|| range.start..range.start + text.len());
        if let Some(selected) = new_selected_range_utf16 {
            // The selection is relative to the inserted text.
            let start_utf16 = self.buffer.offset_to_utf16(range.start).unwrap_or(0);
            let text_utf16 = text.encode_utf16().count();
            let selected = start_utf16 + selected.start.min(text_utf16)
                ..start_utf16 + selected.end.min(text_utf16);
            let selected = self.range_from_utf16(&selected);
            self.set_selection(Selection::new(selected.start, selected.end));
        }
        window.notify_text_input_changed(&self.focus_handle);
        self.schedule_checkpoint(cx);
        self.text_edited(window, cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let line = layout
            .lines
            .iter()
            .find(|line| line.range.start <= range.start && range.start <= line.range.end)?;
        let start = range.start - line.range.start;
        let end = range.end.min(line.range.end) - line.range.start;
        let pieces = line.geometry.selection_pieces(start..end);
        let (left, right) = if let (Some(first), Some(last)) = (pieces.first(), pieces.last()) {
            (first.start, last.end)
        } else {
            let x = line.geometry.caret_x(start);
            (x, x)
        };
        Some(Bounds::from_corners(
            point(line.origin.x + left, line.origin.y),
            point(line.origin.x + right, line.origin.y + layout.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_for_position(point)?;
        self.buffer.offset_to_utf16(offset).ok()
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x00ff_ffff))
            .text_color(rgb(0x0020_2020))
            .text_size(px(15.))
            .line_height(px(21.))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(self.text_area(cx))
                    .children(self.panel_element()),
            )
            .child(
                div()
                    .px(px(8.))
                    .bg(rgb(0x00ee_eeee))
                    .text_size(px(13.))
                    .child(self.status_line(cx)),
            )
    }
}

impl Editor {
    /// The text with its keys and its mouse.
    fn text_area(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(8.))
            .key_context("Editor")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .map(|element| Self::with_movements(element, cx))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::newline))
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
            .on_action(cx.listener(|_, _: &Open, window, cx| Self::open(window, cx)))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::run_plugin))
            .on_action(cx.listener(Self::show_panel))
            .on_action(|_: &KeepPluginsOff, _, cx| safe_mode::choose(Plugins::Off, cx))
            .on_action(|_: &TurnPluginsOn, _, cx| safe_mode::choose(Plugins::On, cx))
            .on_action(|_: &Close, window, _| window.remove_window())
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(TextElement {
                editor: cx.entity(),
            })
    }

    fn status_line(&self, cx: &App) -> SharedString {
        let selection = self.buffer.selection();
        let line = self.buffer.line_of(selection.head()).unwrap_or(0) + 1;
        let read_only = if self.read_only.is_some() || self.comparison {
            "  ·  read-only"
        } else {
            ""
        };
        let position = format!(
            "Line {line}, {} lines  ·  {}{read_only}",
            self.buffer.line_count(),
            format_name(self.target.format())
        );
        let notices: Vec<String> = [
            self.external_notice(),
            self.recovery_notice(),
            Plugins::now(cx).notice(),
        ]
        .into_iter()
        .flatten()
        .collect();
        let notice = (!notices.is_empty()).then(|| notices.join("  ·  "));
        status_text(position, notice.as_deref(), &self.status).into()
    }
}

/// Paints the visible lines, the selection and the caret, and receives
/// platform text input.
struct TextElement {
    editor: Entity<Editor>,
}

struct Prepainted {
    layout: Layout,
    selection: Vec<PaintQuad>,
    /// The underline of the composed input method text.
    marked: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
    /// The sideways scroll this frame used.
    scroll_x: Pixels,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let editor = self.editor.read(cx);
        let buffer = &editor.buffer;
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let rows = floor_to_line(f32::from(bounds.size.height) / f32::from(line_height)) + 2;
        let top = editor.top_line();
        let offset_y = line_height * (editor.scroll_lines - line_to_f32(top));
        let selection = buffer.selection();
        let caret_line = buffer.line_of(selection.head()).ok();

        // Shape the visible lines first: the sideways scroll depends on the
        // caret's position and the line widths.
        let mut shaped_lines = Vec::new();
        for (row, line) in (top..buffer.line_count()).take(rows).enumerate() {
            let Some(range) = buffer.line_range(line) else {
                break;
            };
            let text = buffer.slice(range.clone()).unwrap_or_default();
            let (shaped, geometry) = shape_line(&text, &style, font_size, window);
            shaped_lines.push((row, line, range, shaped, geometry));
        }
        let caret_width = px(2.);
        let view_width = bounds.size.width - caret_width;
        let caret_x = shaped_lines
            .iter()
            .find(|(_, line, ..)| caret_line == Some(*line))
            .map(|(_, _, range, _, geometry)| {
                alignment(view_width, geometry) + geometry.caret_x(selection.head() - range.start)
            });
        let widest = shaped_lines
            .iter()
            .map(|(_, _, _, shaped, _)| shaped.width)
            .fold(px(0.), Pixels::max);
        let scroll_x = horizontal_scroll(
            editor.scroll_x,
            editor.follow_caret_x.then_some(caret_x).flatten(),
            widest + caret_width,
            view_width,
        );

        let mut lines = Vec::new();
        let mut selection_quads = Vec::new();
        let mut marked_quads = Vec::new();
        let mut caret = None;
        for (row, line, range, shaped, geometry) in shaped_lines {
            let origin = point(
                bounds.left() - scroll_x + alignment(view_width, &geometry),
                bounds.top() + line_height * line_to_f32(row) - offset_y,
            );
            selection_quads.extend(selection_quads_for_line(
                &geometry,
                shaped.width,
                &range,
                selection,
                origin,
                line_height,
                font_size,
            ));
            if let Some(marked) = &editor.marked_range {
                marked_quads.extend(marked_quads_for_line(
                    &geometry,
                    &range,
                    marked,
                    origin,
                    line_height,
                ));
            }
            if caret_line == Some(line) {
                let x = geometry.caret_x(selection.head() - range.start);
                caret = Some(fill(
                    Bounds::new(
                        point(origin.x + x, origin.y),
                        size(caret_width, line_height),
                    ),
                    rgb(0x0020_40c0),
                ));
            }
            lines.push(LaidOutLine {
                line,
                painted: false,
                range,
                shaped,
                geometry,
                origin,
            });
        }
        Prepainted {
            layout: Layout {
                bounds,
                line_height,
                lines,
                // Set in paint, only when they are painted.
                caret: None,
                selection_pieces: 0,
                marked_pieces: 0,
            },
            selection: selection_quads,
            marked: marked_quads,
            caret,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        prepainted: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        let mut layout = std::mem::replace(
            &mut prepainted.layout,
            Layout {
                bounds,
                line_height: px(0.),
                lines: Vec::new(),
                caret: None,
                selection_pieces: 0,
                marked_pieces: 0,
            },
        );
        layout.caret = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in prepainted.selection.drain(..) {
                window.paint_quad(quad);
                layout.selection_pieces += 1;
            }
            for line in &mut layout.lines {
                line.painted = true;
                if let Err(error) = line.shaped.paint(
                    line.origin,
                    layout.line_height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                ) {
                    line.painted = false;
                    eprintln!("pleat: cannot paint a line: {error:#}");
                }
            }
            for quad in prepainted.marked.drain(..) {
                window.paint_quad(quad);
                layout.marked_pieces += 1;
            }
            let caret = prepainted
                .caret
                .take()
                .filter(|_| focus_handle.is_focused(window))?;
            let painted = caret.bounds;
            window.paint_quad(caret);
            Some(painted)
        });
        let scroll_x = prepainted.scroll_x;
        let viewport = window.viewport_size();
        // This paint ends up in the window's next frame.
        let frame = window.frames_drawn() + 1;
        self.editor.update(cx, |editor, _| {
            let key = editor.content_key();
            if editor.painted_content.0 != key {
                editor.painted_content = (key, frame);
            }
            editor.painted_viewport = viewport;
            editor.layout = Some(layout);
            editor.scroll_x = scroll_x;
            editor.follow_caret_x = false;
            editor.paint_count += 1;
        });
    }
}

/// Shapes one line's `text`, a right-to-left line inside an embedding
/// ([`shaping_text`]), and maps its glyphs back to `text`.
fn shape_line(
    text: &str,
    style: &gpui::TextStyle,
    font_size: Pixels,
    window: &Window,
) -> (ShapedLine, LineGeometry) {
    let (shaping, prefix) = shaping_text(text);
    let runs = [text_run(shaping.len(), style)];
    let shaped = window
        .text_system()
        .shape_line(shaping.into(), font_size, &runs, None);
    let glyphs = shaped.runs.iter().flat_map(|run| {
        run.glyphs.iter().map(|glyph| {
            let index = glyph
                .index
                .checked_sub(prefix)
                .filter(|&index| index < text.len());
            (index, glyph.position.x)
        })
    });
    let geometry = LineGeometry::new(text, glyphs, shaped.width);
    (shaped, geometry)
}

/// The quads that show the part of `selection` on one line, whose text
/// spans `range` and starts at `origin`.
fn selection_quads_for_line(
    geometry: &LineGeometry,
    width: Pixels,
    range: &Range<usize>,
    selection: Selection,
    origin: Point<Pixels>,
    line_height: Pixels,
    font_size: Pixels,
) -> Vec<PaintQuad> {
    let start = selection.start().max(range.start);
    let end = selection.end().min(range.end);
    if selection.is_empty() || start > end || selection.start() > range.end {
        return Vec::new();
    }
    let mut pieces = geometry.selection_pieces(start - range.start..end - range.start);
    if selection.end() > range.end {
        // The selection covers the line break: show a space after the line's
        // trailing end, on the left of a right-to-left paragraph.
        if geometry.right_to_left() {
            let start = geometry.extent().start;
            pieces.push(start - font_size / 2.0..start);
        } else {
            pieces.push(width..width + font_size / 2.);
        }
    }
    pieces
        .into_iter()
        .map(|piece| {
            fill(
                Bounds::from_corners(
                    point(origin.x + piece.start, origin.y),
                    point(origin.x + piece.end, origin.y + line_height),
                ),
                rgba(0x3366_ff40),
            )
        })
        .collect()
}

/// The underline of the composed text `marked` on one line, whose text spans
/// `range` and starts at `origin`: one quad for each visual piece.
fn marked_quads_for_line(
    geometry: &LineGeometry,
    range: &Range<usize>,
    marked: &Range<usize>,
    origin: Point<Pixels>,
    line_height: Pixels,
) -> Vec<PaintQuad> {
    let start = marked.start.max(range.start);
    let end = marked.end.min(range.end);
    if start >= end {
        return Vec::new();
    }
    let thickness = px(1.);
    geometry
        .selection_pieces(start - range.start..end - range.start)
        .into_iter()
        .map(|piece| {
            fill(
                Bounds::from_corners(
                    point(
                        origin.x + piece.start,
                        origin.y + line_height - thickness * 3.,
                    ),
                    point(
                        origin.x + piece.end,
                        origin.y + line_height - thickness * 2.,
                    ),
                ),
                rgb(0x0020_2020),
            )
        })
        .collect()
}

/// How far right a line starts: a right-to-left line with its text at the
/// right edge of the view, or at the left when it is wider than the view.
/// The text's own extent counts, not the shaped width, which includes the
/// directional controls around it ([`shaping_text`]).
fn alignment(view_width: Pixels, geometry: &LineGeometry) -> Pixels {
    if geometry.right_to_left() {
        let extent = geometry.extent();
        (view_width - extent.end).max(-extent.start)
    } else {
        px(0.)
    }
}

/// One run in the view's font for `len` bytes of shaped text. The
/// composed input method text gets its underline from the caret model, not
/// from a run: GPUI draws run decorations in byte order, which bidi
/// reordering breaks.
fn text_run(len: usize, style: &gpui::TextStyle) -> TextRun {
    TextRun {
        len,
        font: style.font(),
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// The sideways scroll of a frame: `current`, moved the least distance that
/// shows the caret at `caret_x` when it follows the caret, and kept between 0
/// and the end of the widest line.
fn horizontal_scroll(
    current: Pixels,
    caret_x: Option<Pixels>,
    content_width: Pixels,
    view_width: Pixels,
) -> Pixels {
    let mut scroll = current;
    if let Some(x) = caret_x {
        if x < scroll {
            scroll = x;
        } else if x > scroll + view_width {
            scroll = x - view_width;
        }
    }
    scroll.min(content_width - view_width).max(px(0.))
}

/// The whole lines in `lines`, for a non-negative, finite line position.
fn floor_to_line(lines: f32) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0 and below the line count, which fits in f32 for any text that fits in memory"
    )]
    let line = lines.max(0.).floor() as usize;
    line
}

fn line_to_f32(line: usize) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "line numbers up to 2^24 are exact; beyond that a scroll position off by a line is harmless"
    )]
    let line = line as f32;
    line
}

/// A host with the sample plugin from the folder of the running binary. The
/// plugin is lazy: its command starts it.
fn read_sample_plugin(quarantine: &Quarantine) -> Result<PluginHost, String> {
    let name = std::env::var(PLUGIN_FILE_ENV).unwrap_or_else(|_| SAMPLE_PLUGIN.to_owned());
    if std::path::Path::new(&name).file_name() != Some(name.as_ref()) {
        return Err(format!("{PLUGIN_FILE_ENV} is not a file name: {name}"));
    }
    let path = std::env::current_exe()
        .map_err(|error| format!("Cannot find the sample plugin: {error}"))?
        .with_file_name(&name);
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("Cannot read the sample plugin {}: {error}", path.display()))?;
    let native_trusted = std::env::var(PLUGIN_NATIVE_ENV).is_ok_and(|value| value == "on");
    let digest = match std::env::var(PLUGIN_DIGEST_ENV) {
        Ok(text) => Some(
            text.parse()
                .map_err(|error| format!("{PLUGIN_DIGEST_ENV}: {error}"))?,
        ),
        Err(_) => None,
    };
    let grants = match std::env::var(PLUGIN_GRANTS_ENV) {
        Err(std::env::VarError::NotPresent) => String::new(),
        grants => grants.map_err(|error| format!("{PLUGIN_GRANTS_ENV}: {error}"))?,
    };
    let names = grants.split(',').filter(|name| !name.is_empty());
    let grants = Grants::new(names).map_err(|error| format!("{PLUGIN_GRANTS_ENV}: {error}"))?;
    let file = PluginFile {
        name,
        path: path.clone(),
        bytes,
        signature: None,
    };
    let host = PluginHost::new(vec![file], &Policy::Digest, quarantine, |_| Settings {
        mode: Mode::Lazy,
        digest,
        native_trusted,
        limits: Limits::default(),
        grants: grants.clone(),
    });
    match host.diagnostics().first() {
        None => Ok(host),
        Some(diagnostic) => Err(format!(
            "Cannot load the sample plugin {}: {}",
            path.display(),
            diagnostic.problem
        )),
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    #[test]
    fn text_differs_from_its_file_only_when_edits_would_be_lost() {
        use std::io;
        let missing = || Some(Err(io::Error::from(io::ErrorKind::NotFound)));
        let unreadable = || Some(Err(io::Error::from(io::ErrorKind::PermissionDenied)));
        assert!(!super::differs_from_file("a", Some(Ok("a".to_owned()))));
        assert!(super::differs_from_file("a", Some(Ok("b".to_owned()))));
        // A file not created yet holds nothing, as an untitled document.
        assert!(!super::differs_from_file("", missing()));
        assert!(super::differs_from_file("a", missing()));
        assert!(!super::differs_from_file("", None));
        assert!(super::differs_from_file("a", None));
        assert!(super::differs_from_file("", unreadable()));
    }

    use std::io;

    use pleat_plugins::{Diagnostic, PluginError, Problem};

    use super::{horizontal_scroll, load, plugin_state, read_file, status_text};

    #[test]
    fn a_failure_says_that_the_plugin_does_not_run_any_more() {
        let new = |problem| Diagnostic {
            plugin: "example.upper".to_owned(),
            problem,
        };
        let trap = || PluginError::Trap("reason".to_owned());
        let restart = new(Problem::Restart(trap()));
        assert_eq!(plugin_state(&[], ""), "");
        // The message has this one.
        assert_eq!(plugin_state(&[new(Problem::Start(trap()))], ""), "");
        assert_eq!(
            plugin_state(&[new(Problem::Quarantined), restart.clone()], "a"),
            ". It is now disabled"
        );
        let said = PluginError::Quarantined.to_string();
        assert_eq!(
            plugin_state(&[restart.clone(), new(Problem::Quarantined)], &said),
            ""
        );
        // No reason twice.
        let restart = [restart];
        let reason = trap().to_string();
        assert_eq!(
            plugin_state(&restart, "a"),
            format!(". It did not start again: {reason}")
        );
        assert_eq!(plugin_state(&restart, &reason), ". It did not start again");
        assert_eq!(plugin_state(&restart, &restart[0].problem.to_string()), "");
    }

    #[test]
    fn a_message_never_replaces_the_recovery_notice() {
        let position = || "Line 1, 1 lines  ·  UTF-8".to_owned();
        let notice = || Some("Warning: not protected");
        assert_eq!(
            status_text(position(), notice(), "Saved a.txt"),
            "Line 1, 1 lines  ·  UTF-8  ·  Warning: not protected  ·  Saved a.txt"
        );
        assert_eq!(
            status_text(position(), notice(), ""),
            "Line 1, 1 lines  ·  UTF-8  ·  Warning: not protected"
        );
        assert_eq!(
            status_text(position(), None, "Saved a.txt"),
            "Line 1, 1 lines  ·  UTF-8  ·  Saved a.txt"
        );
        assert_eq!(status_text(position(), None, ""), position());
    }

    #[test]
    fn only_the_startup_file_may_be_missing() {
        let missing = std::env::temp_dir().join("pleat-test-no-such-file.txt");
        assert_eq!(
            load(&missing).map(|document| document.buffer.text()).ok(),
            Some(String::new())
        );
        assert_eq!(
            read_file(&missing)
                .map(|_| ())
                .map_err(|error| error.kind()),
            Err(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn sideways_scroll_follows_the_caret_by_the_least_distance() {
        // A 1000 px line in a 300 px view.
        let (content, view) = (px(1000.), px(300.));
        assert_eq!(
            horizontal_scroll(px(0.), Some(px(950.)), content, view),
            px(650.)
        );
        assert_eq!(
            horizontal_scroll(px(650.), Some(px(700.)), content, view),
            px(650.)
        );
        assert_eq!(
            horizontal_scroll(px(650.), Some(px(100.)), content, view),
            px(100.)
        );
        assert_eq!(
            horizontal_scroll(px(650.), Some(px(0.)), content, view),
            px(0.)
        );
    }

    #[test]
    fn sideways_scroll_stays_between_zero_and_the_widest_line() {
        let (content, view) = (px(1000.), px(300.));
        assert_eq!(horizontal_scroll(px(5000.), None, content, view), px(700.));
        assert_eq!(horizontal_scroll(px(-20.), None, content, view), px(0.));
        // Text narrower than the view never scrolls.
        assert_eq!(horizontal_scroll(px(50.), None, px(200.), view), px(0.));
    }
}
