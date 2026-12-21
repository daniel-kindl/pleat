//! Caret movement by character, word, line and page (spec R-005).
//!
//! Grapheme movement is in the crate root. Word and line movement read one
//! line of text at a time, so their cost depends on the line, not the file.

use unicode_segmentation::UnicodeSegmentation;

use crate::{Selection, TextBuffer, TextStorage};

impl<S: TextStorage> TextBuffer<S> {
    /// Moves the caret one character (Unicode scalar value) left. Unlike
    /// [`move_left`](Self::move_left) it stops inside a grapheme cluster,
    /// for example between `e` and a combining accent. With `extend`, the
    /// anchor stays; without it, the selection becomes a caret.
    pub fn move_char_left(&mut self, extend: bool) {
        let head = self.selection.head();
        let mut target = head.saturating_sub(1);
        while target > 0 && !self.storage.is_char_boundary(target) {
            target -= 1;
        }
        self.move_head(target, extend);
    }

    /// Moves the caret one character (Unicode scalar value) right. See
    /// [`move_char_left`](Self::move_char_left).
    pub fn move_char_right(&mut self, extend: bool) {
        let head = self.selection.head();
        let len = self.len();
        let mut target = (head + 1).min(len);
        while target < len && !self.storage.is_char_boundary(target) {
            target += 1;
        }
        self.move_head(target, extend);
    }

    /// Moves the caret to the start of the word before it (UAX #29 word
    /// boundaries; a word holds a letter or a digit). With no word before it
    /// on its line, the caret goes to the line start, and from the line
    /// start to the end of the previous line.
    pub fn move_word_left(&mut self, extend: bool) {
        let head = self.selection.head();
        let (line_start, line) = self.line_text_at(head);
        // A caret between the CR and the LF of a CRLF counts as the line end.
        let local = (head - line_start).min(line.len());
        let target = if local == 0 {
            self.previous_line_end(head)
        } else {
            line_start
                + words(&line)
                    .filter(|word| word.start < local)
                    .last()
                    .map_or(0, |word| word.start)
        };
        self.move_head(target, extend);
    }

    /// Moves the caret to the end of the word after it. With no word after
    /// it on its line, the caret goes to the line end, and from the line end
    /// to the start of the next line. See
    /// [`move_word_left`](Self::move_word_left).
    pub fn move_word_right(&mut self, extend: bool) {
        let head = self.selection.head();
        let (line_start, line) = self.line_text_at(head);
        // A caret between the CR and the LF of a CRLF counts as the line end.
        let local = (head - line_start).min(line.len());
        let target = if local == line.len() {
            self.next_line_start(head)
        } else {
            line_start
                + words(&line)
                    .find(|word| word.end > local)
                    .map_or(line.len(), |word| word.end)
        };
        self.move_head(target, extend);
    }

    /// Moves the caret to the start of its line.
    pub fn move_line_start(&mut self, extend: bool) {
        let (line_start, _) = self.line_text_at(self.selection.head());
        self.move_head(line_start, extend);
    }

    /// Moves the caret to the end of its line, before the line break.
    pub fn move_line_end(&mut self, extend: bool) {
        let (line_start, line) = self.line_text_at(self.selection.head());
        self.move_head(line_start + line.len(), extend);
    }

    /// Moves the caret `lines` lines down, or up when negative: a page is
    /// the number of rows the view shows. The caret keeps its column in
    /// grapheme clusters across a run of vertical moves, also through
    /// shorter lines. Past the first line the caret goes to the start of the
    /// text, past the last line to the end.
    pub fn move_vertical(&mut self, lines: isize, extend: bool) {
        let head = self.selection.head();
        let line = self.storage.byte_to_line(head);
        let (line_start, text) = self.line_text_at(head);
        let goal = self.goal.unwrap_or_else(|| {
            text[..(head - line_start).min(text.len())]
                .graphemes(true)
                .count()
        });
        let last = self.storage.len_lines() - 1;
        let target = line
            .checked_add_signed(lines)
            .filter(|&target| target <= last);
        let offset = match target {
            Some(target) => {
                let start = self.storage.line_to_byte(target);
                let (_, text) = self.line_text_at(start);
                start
                    + text
                        .grapheme_indices(true)
                        .nth(goal)
                        .map_or(text.len(), |(offset, _)| offset)
            }
            None if lines < 0 => 0,
            None => self.len(),
        };
        self.move_head(offset, extend);
        self.goal = Some(goal);
    }

    /// Puts the head at `head`, keeping the anchor with `extend`, and ends a
    /// run of vertical moves.
    fn move_head(&mut self, head: usize, extend: bool) {
        let anchor = if extend {
            self.selection.anchor()
        } else {
            head
        };
        self.selection = Selection::new(anchor, head);
        self.goal = None;
    }

    /// The start and the text, without its break, of the line that holds
    /// `offset`.
    fn line_text_at(&self, offset: usize) -> (usize, String) {
        let line = self.storage.byte_to_line(offset);
        let range = self
            .line_range(line)
            .unwrap_or_else(|| unreachable!("byte_to_line gives an existing line"));
        let start = range.start;
        (start, self.storage.slice(range))
    }

    fn previous_line_end(&self, offset: usize) -> usize {
        let line = self.storage.byte_to_line(offset);
        line.checked_sub(1)
            .and_then(|previous| self.line_range(previous))
            .map_or(0, |range| range.end)
    }

    fn next_line_start(&self, offset: usize) -> usize {
        let line = self.storage.byte_to_line(offset);
        if line + 1 < self.storage.len_lines() {
            self.storage.line_to_byte(line + 1)
        } else {
            self.len()
        }
    }
}

/// The byte ranges of the words in `line`.
fn words(line: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    line.split_word_bound_indices()
        .filter(|(_, segment)| segment.chars().any(char::is_alphanumeric))
        .map(|(start, segment)| start..start + segment.len())
}
