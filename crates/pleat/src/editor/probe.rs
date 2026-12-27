//! What the smoke driver and the benchmark hooks read from the view, and the
//! scrolling of the benchmark.

use gpui::{Bounds, Context, Pixels, Size, Window};

use super::Editor;
use super::text::line_to_f32;

impl Editor {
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

    /// Where the text was laid out in the last frame, or the preview in place
    /// of it.
    pub fn text_bounds(&self) -> Option<Bounds<Pixels>> {
        if self.has_preview() {
            return self.preview_bounds();
        }
        self.layout.as_ref().map(|layout| layout.bounds)
    }

    /// Notes that a frame shows the document as it is now.
    pub(super) fn note_frame(&mut self, window: &Window) {
        let key = self.content_key();
        if self.painted_content.0 != key {
            // This paint ends up in the window's next frame.
            self.painted_content = (key, window.frames_drawn() + 1);
        }
        self.painted_viewport = window.viewport_size();
        self.paint_count += 1;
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

    /// The whole text.
    pub fn text(&self) -> String {
        self.buffer.text()
    }

    /// Whether the text starts with `prefix`, for the smoke driver.
    pub fn text_starts_with(&self, prefix: &str) -> bool {
        self.buffer.text().starts_with(prefix)
    }

    /// Whether the text contains `text`.
    pub fn has_text(&self, text: &str) -> bool {
        self.buffer.text().contains(text)
    }

    /// Whether a line of the text is `expected`, but for the spaces around it.
    /// There, `#` is a number.
    pub fn has_line(&self, expected: &str) -> bool {
        let is_expected = |line: &str| {
            let mut parts = expected.split('#');
            let mut rest = parts.next().and_then(|part| line.strip_prefix(part));
            for part in parts {
                rest = rest.and_then(|rest| {
                    let after = rest.trim_start_matches(|letter: char| letter.is_ascii_digit());
                    (after != rest).then_some(after)?.strip_prefix(part)
                });
            }
            rest == Some("")
        };
        self.buffer.text().lines().map(str::trim).any(is_expected)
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
}
