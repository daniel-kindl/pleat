//! The text view of the prototype (plan increment 4a): one file over the
//! kernel, with typing, a caret and a selection, scrolling and save.
//!
//! The kernel owns the text and the selection. This view lays out only the
//! visible lines and keeps the scroll position.

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{
    App, Bounds, ContentMask, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, PaintQuad, Pixels, Point, ScrollDelta, ScrollEvent, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill,
    point, prelude::*, px, relative, rgb, rgba, size,
};
use pleat_kernel::{Buffer, Selection};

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
        SelectAll,
        Newline,
        Undo,
        Redo,
        Save,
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
        KeyBinding::new("ctrl-a", SelectAll, None),
        KeyBinding::new("enter", Newline, None),
        KeyBinding::new("ctrl-z", Undo, None),
        KeyBinding::new("ctrl-shift-z", Redo, None),
        KeyBinding::new("ctrl-y", Redo, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-w", Close, None),
    ]);
}

/// Reads the file at `path` into a buffer. A missing file gives an empty
/// buffer; save creates it.
///
/// # Errors
///
/// Fails if the file cannot be read or is not UTF-8 (other encodings come
/// with R-008).
pub fn load(path: &Path) -> io::Result<Buffer> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Buffer::new()),
        Err(error) => return Err(error),
    };
    let text = String::from_utf8(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the file is not UTF-8; other encodings are not supported yet",
        )
    })?;
    Ok(Buffer::from_text(&text))
}

/// The lines laid out in the last frame.
struct Layout {
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    lines: Vec<LaidOutLine>,
    /// Where the caret was drawn, if its line was laid out.
    caret: Option<Bounds<Pixels>>,
}

struct LaidOutLine {
    /// The line number, counted from 0.
    line: usize,
    /// Whether paint drew the line; false until then and after an error.
    painted: bool,
    /// The byte range of the line without its line break.
    range: Range<usize>,
    shaped: ShapedLine,
    origin: Point<Pixels>,
}

/// The text view.
pub struct Editor {
    buffer: Buffer,
    path: Option<PathBuf>,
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
}

impl Editor {
    /// A view over `buffer`, saved to `path`.
    pub fn new(buffer: Buffer, path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        Self {
            buffer,
            path,
            focus_handle: cx.focus_handle(),
            marked_range: None,
            scroll_lines: 0.,
            scroll_x: px(0.),
            follow_caret_x: false,
            layout: None,
            status: SharedString::default(),
            selecting: false,
        }
    }

    /// The window title: the file name, or "untitled".
    pub fn title(&self) -> String {
        let name = self
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| "untitled".into(), |name| name.to_string_lossy());
        format!("{name} - pleat")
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

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.delete_backward();
        self.text_changed(window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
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

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_in_line(false, false, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_in_line(true, false, window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.move_in_line(false, true, window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.move_in_line(true, true, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.set_selection(Selection::new(0, self.buffer.len()));
        self.selection_changed(window, cx);
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.insert("\n");
        self.text_changed(window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.buffer.undo() {
            self.text_changed(window, cx);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.buffer.redo() {
            self.text_changed(window, cx);
        }
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        self.status = match &self.path {
            // A plain write; atomic save comes with R-011.
            Some(path) => match std::fs::write(path, self.buffer.text()) {
                Ok(()) => format!("Saved {}", path.display()).into(),
                Err(error) => {
                    eprintln!("pleat: cannot save {}: {error}", path.display());
                    format!("Cannot save: {error}").into()
                }
            },
            None => "No file name: start pleat with a file path".into(),
        };
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    /// Moves the caret to the start or the end of its line.
    fn move_in_line(
        &mut self,
        to_end: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = self.buffer.selection();
        let line = self.buffer.line_of(selection.head()).unwrap_or(0);
        let Some(range) = self.buffer.line_range(line) else {
            return;
        };
        let head = if to_end { range.end } else { range.start };
        let anchor = if extend { selection.anchor() } else { head };
        self.set_selection(Selection::new(anchor, head));
        self.selection_changed(window, cx);
    }

    /// Sets a selection that the view computed from the kernel's own
    /// offsets, so the kernel accepts it.
    fn set_selection(&mut self, selection: Selection) {
        if let Err(error) = self.buffer.set_selection(selection) {
            eprintln!("pleat: rejected selection {selection:?}: {error}");
        }
    }

    fn text_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        self.status = SharedString::default();
        self.scroll_to_caret();
        window.notify_text_input_changed(&self.focus_handle);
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
        let index = line.shaped.closest_index_for_x(position.x - line.origin.x);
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
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.buffer.selection().range());
        self.replace(range, text);
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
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
        let start = line.shaped.x_for_index(range.start - line.range.start);
        let end = line
            .shaped
            .x_for_index(range.end.min(line.range.end) - line.range.start);
        Some(Bounds::from_corners(
            point(line.origin.x + start, line.origin.y),
            point(line.origin.x + end, line.origin.y + layout.line_height),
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
                    .px(px(8.))
                    .key_context("Editor")
                    .track_focus(&self.focus_handle)
                    .cursor(CursorStyle::IBeam)
                    .on_action(cx.listener(Self::backspace))
                    .on_action(cx.listener(Self::delete))
                    .on_action(cx.listener(Self::left))
                    .on_action(cx.listener(Self::right))
                    .on_action(cx.listener(Self::select_left))
                    .on_action(cx.listener(Self::select_right))
                    .on_action(cx.listener(Self::home))
                    .on_action(cx.listener(Self::end))
                    .on_action(cx.listener(Self::select_home))
                    .on_action(cx.listener(Self::select_end))
                    .on_action(cx.listener(Self::select_all))
                    .on_action(cx.listener(Self::newline))
                    .on_action(cx.listener(Self::undo))
                    .on_action(cx.listener(Self::redo))
                    .on_action(cx.listener(Self::save))
                    .on_action(|_: &Close, window, _| window.remove_window())
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                    .on_mouse_move(cx.listener(Self::on_mouse_move))
                    .on_scroll(cx.listener(Self::on_scroll))
                    .child(TextElement {
                        editor: cx.entity(),
                    }),
            )
            .child(
                div()
                    .px(px(8.))
                    .bg(rgb(0x00ee_eeee))
                    .text_size(px(13.))
                    .child(self.status_line()),
            )
    }
}

impl Editor {
    fn status_line(&self) -> SharedString {
        let selection = self.buffer.selection();
        let line = self.buffer.line_of(selection.head()).unwrap_or(0) + 1;
        let position = format!("Line {line}, {} lines", self.buffer.line_count());
        if self.status.is_empty() {
            position.into()
        } else {
            format!("{position}  ·  {}", self.status).into()
        }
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
            let text: SharedString = buffer.slice(range.clone()).unwrap_or_default().into();
            let runs = text_runs(&text, &range, editor.marked_range.as_ref(), &style);
            let shaped = window
                .text_system()
                .shape_line(text, font_size, &runs, None);
            shaped_lines.push((row, line, range, shaped));
        }
        let caret_width = px(2.);
        let caret_x = shaped_lines
            .iter()
            .find(|(_, line, _, _)| caret_line == Some(*line))
            .map(|(_, _, range, shaped)| shaped.x_for_index(selection.head() - range.start));
        let widest = shaped_lines
            .iter()
            .map(|(_, _, _, shaped)| shaped.width)
            .fold(px(0.), Pixels::max);
        let scroll_x = horizontal_scroll(
            editor.scroll_x,
            editor.follow_caret_x.then_some(caret_x).flatten(),
            widest + caret_width,
            bounds.size.width - caret_width,
        );

        let mut lines = Vec::new();
        let mut selection_quads = Vec::new();
        let mut caret = None;
        for (row, line, range, shaped) in shaped_lines {
            let origin = point(
                bounds.left() - scroll_x,
                bounds.top() + line_height * line_to_f32(row) - offset_y,
            );
            let start = selection.start().max(range.start);
            let end = selection.end().min(range.end);
            if !selection.is_empty() && start <= end && selection.start() <= range.end {
                let left = shaped.x_for_index(start - range.start);
                let mut right = shaped.x_for_index(end - range.start);
                if selection.end() > range.end {
                    // The selection covers the line break: show a space.
                    right += font_size / 2.;
                }
                selection_quads.push(fill(
                    Bounds::from_corners(
                        point(origin.x + left, origin.y),
                        point(origin.x + right, origin.y + line_height),
                    ),
                    rgba(0x3366_ff40),
                ));
            }
            if caret_line == Some(line) {
                let x = shaped.x_for_index(selection.head() - range.start);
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
                origin,
            });
        }
        Prepainted {
            layout: Layout {
                bounds,
                line_height,
                lines,
                // Set in paint, only when the caret is painted.
                caret: None,
            },
            selection: selection_quads,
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
            },
        );
        layout.caret = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in prepainted.selection.drain(..) {
                window.paint_quad(quad);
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
            let caret = prepainted
                .caret
                .take()
                .filter(|_| focus_handle.is_focused(window))?;
            let painted = caret.bounds;
            window.paint_quad(caret);
            Some(painted)
        });
        let scroll_x = prepainted.scroll_x;
        self.editor.update(cx, |editor, _| {
            editor.layout = Some(layout);
            editor.scroll_x = scroll_x;
            editor.follow_caret_x = false;
        });
    }
}

/// One run for the line, with the composed input method text underlined.
fn text_runs(
    text: &str,
    range: &Range<usize>,
    marked: Option<&Range<usize>>,
    style: &gpui::TextStyle,
) -> Vec<TextRun> {
    let run = |len: usize, underline: Option<UnderlineStyle>| TextRun {
        len,
        font: style.font(),
        color: style.color,
        background_color: None,
        underline,
        strikethrough: None,
    };
    let Some(marked) = marked else {
        return vec![run(text.len(), None)];
    };
    let start = marked.start.clamp(range.start, range.end) - range.start;
    let end = marked.end.clamp(range.start, range.end) - range.start;
    let underline = UnderlineStyle {
        color: Some(style.color),
        thickness: px(1.),
        wavy: false,
    };
    [
        run(start, None),
        run(end - start, Some(underline)),
        run(text.len() - end, None),
    ]
    .into_iter()
    .filter(|run| run.len > 0)
    .collect()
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

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::horizontal_scroll;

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
