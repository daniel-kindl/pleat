//! One line of text that the user types beside the document: the query of the
//! palette and the input lines of a panel (`docs/abi/v1.md`, section 11.13).

use std::ops::Range;

use gpui::{Div, Rgba, SharedString, Styled, UTF16Selection, div, prelude::*, px};
use pleat_kernel::{Buffer, Selection};

use crate::log;

/// How much more of the missing room the text after the caret gives than the one
/// before it, so the caret stays visible.
const AFTER_GIVES: f32 = 1000.;

/// See the module. The view that shows it has the focus and hands on what the
/// input method asks.
pub(super) struct TextLine {
    text: Buffer,
    /// The text that an input method is composing, as a byte range.
    marked: Option<Range<usize>>,
    /// The most bytes that it holds.
    most: usize,
}

impl TextLine {
    /// One with this text and the caret after it.
    pub fn new(text: &str, most: usize) -> Self {
        let mut line = Self {
            text: Buffer::new(),
            marked: None,
            most,
        };
        line.replace(None, text);
        line
    }

    pub fn text(&self) -> String {
        self.text.text()
    }

    /// Moves the caret.
    pub fn move_caret(&mut self, movement: impl FnOnce(&mut Buffer)) {
        movement(&mut self.text);
    }

    /// Deletes something. The input method is done.
    pub fn delete(&mut self, edit: impl FnOnce(&mut Buffer)) {
        self.marked = None;
        edit(&mut self.text);
    }

    /// Replaces a range, as an input method counts, or what is selected.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        self.put(range, text);
        self.marked = None;
    }

    /// The same for a text that the user goes on composing.
    pub fn compose(&mut self, range: Option<Range<usize>>, text: &str) {
        let marked = self.put(range, text);
        self.marked = (!marked.is_empty()).then_some(marked);
    }

    /// The text is one line, and what does not fit is left out.
    fn put(&mut self, range: Option<Range<usize>>, text: &str) -> Range<usize> {
        let range = self.range_of(range);
        let room = self.most.saturating_sub(self.text.len() - range.len());
        let text = fitting(text, room);
        let start = range.start;
        if let Err(error) = self.text.replace(range, &text) {
            eprintln!("pleat: rejected edit: {error}");
            log::error("rejected an edit of a line", &[]);
        }
        start..start + text.len()
    }

    /// The range in bytes, or what is composed, or what is selected.
    fn range_of(&self, range: Option<Range<usize>>) -> Range<usize> {
        let to_bytes = |range: Range<usize>| {
            let start = self.text.utf16_to_offset(range.start);
            let end = self.text.utf16_to_offset(range.end);
            start.min(end)..end.max(start)
        };
        range
            .map(to_bytes)
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.text.selection().range())
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let convert = |offset| self.text.offset_to_utf16(offset).unwrap_or(0);
        convert(range.start)..convert(range.end)
    }

    /// The text of a range, and which range that is.
    pub fn part(&self, range: Range<usize>) -> (Option<String>, Range<usize>) {
        let range = self.range_of(Some(range));
        let place = self.to_utf16(&range);
        (self.text.slice(range).ok(), place)
    }

    pub fn selected(&self) -> UTF16Selection {
        UTF16Selection {
            range: self.to_utf16(&self.text.selection().range()),
            reversed: false,
        }
    }

    /// Puts the caret at the end of a range.
    pub fn select(&mut self, range: Range<usize>) {
        let end = self.range_of(Some(range)).end;
        self.text.set_selection(Selection::new(end, end)).ok();
    }

    pub fn len_utf16(&self) -> usize {
        self.text.len_utf16()
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// The text, with a caret in this color if the line has the keyboard.
    pub fn draw(&self, caret: Option<Rgba>) -> Div {
        let text = self.text.text();
        let (before, after) = text.split_at(self.text.selection().head());
        let part = |text: &str| div().flex_none().child(SharedString::from(text.to_owned()));
        let mut rest = div().min_w_0().overflow_hidden().child(part(after));
        rest.style().flex_shrink = Some(AFTER_GIVES);
        div()
            .flex()
            .flex_row()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(
                // The end of it stays visible.
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .min_w_0()
                    .overflow_hidden()
                    .child(part(before)),
            )
            .children(caret.map(|caret| div().flex_none().w(px(2.)).h(px(18.)).bg(caret)))
            .child(rest)
    }
}

/// What of `text` is on one line and has at most `room` bytes.
fn fitting(text: &str, room: usize) -> String {
    let mut line: String = text.chars().filter(|c| !c.is_control()).collect();
    line.truncate(line.floor_char_boundary(room));
    line
}

#[cfg(test)]
mod tests {
    use super::TextLine;

    #[test]
    fn a_line_has_no_break_and_a_length() {
        let mut line = TextLine::new("a\n\tb", 6);
        assert_eq!(line.text(), "ab");
        line.replace(None, "\u{e9}\u{e9}\u{e9}");
        assert_eq!(line.text(), "ab\u{e9}\u{e9}");
        line.replace(None, "c");
        assert_eq!(line.text(), "ab\u{e9}\u{e9}");
        // What is replaced makes room.
        line.replace(Some(0..3), "defg");
        assert_eq!(line.text(), "defg\u{e9}");
    }

    #[test]
    fn an_input_method_replaces_what_it_composed() {
        let mut line = TextLine::new("a\u{1f600}", 100);
        line.compose(None, "n");
        line.compose(None, "ni");
        assert_eq!(line.marked(), Some(3..5));
        line.replace(None, "\u{4f60}");
        assert_eq!(
            (line.text().as_str(), line.marked()),
            ("a\u{1f600}\u{4f60}", None)
        );
        assert_eq!(line.selected().range, 4..4);
        assert_eq!(line.part(1..3), (Some("\u{1f600}".to_owned()), 1..3));
        line.select(0..1);
        line.delete(|text| {
            text.delete_backward();
        });
        assert_eq!(line.text(), "\u{1f600}\u{4f60}");
        assert_eq!(line.len_utf16(), 3);
        line.compose(None, "");
        assert_eq!(line.marked(), None);
    }
}
