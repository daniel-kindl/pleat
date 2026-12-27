//! Goes through a short piece of a text and notes its parts.

use std::ops::Range;

use crate::{Spans, Style};

/// A place in the piece that one step sees. Each move goes over whole
/// characters.
pub struct Cursor<'a> {
    piece: &'a str,
    /// The text goes on after the piece.
    is_cut: bool,
    at: usize,
    spans: Spans,
}

impl<'a> Cursor<'a> {
    pub const fn new(piece: &'a str, is_cut: bool) -> Self {
        Self {
            piece,
            is_cut,
            at: 0,
            spans: Vec::new(),
        }
    }

    pub const fn at(&self) -> usize {
        self.at
    }

    pub fn rest(&self) -> &'a str {
        &self.piece[self.at..]
    }

    /// The byte `ahead` of this place; 0 after the end.
    pub fn peek(&self, ahead: usize) -> u8 {
        let byte = self.piece.as_bytes().get(self.at + ahead);
        byte.copied().unwrap_or(0)
    }

    pub const fn is_at_end(&self) -> bool {
        self.at >= self.piece.len()
    }

    /// Whether the step has to end before a mark of `length` bytes that the
    /// piece may have cut. The next step sees all of it.
    pub const fn must_stop(&self, length: usize) -> bool {
        let left = self.piece.len() - self.at;
        left == 0 || self.is_cut && left < length && self.at > 0
    }

    /// Goes on by `bytes`, or to the end of the character that is there.
    pub fn skip(&mut self, bytes: usize) {
        self.at = (self.at + bytes).min(self.piece.len());
        while !self.piece.is_char_boundary(self.at) {
            self.at += 1;
        }
    }

    /// Goes on while `is_in` holds, and returns what is there. `is_in` must
    /// give the same answer for all bytes that are not ASCII.
    pub fn take_while(&mut self, is_in: impl Fn(u8) -> bool) -> &'a str {
        let rest = self.rest();
        let length = rest.bytes().position(|byte| !is_in(byte));
        let length = length.unwrap_or(rest.len());
        self.at += length;
        &rest[..length]
    }

    /// Goes on to the end of the line, before its line break.
    pub fn skip_line(&mut self) {
        self.take_while(|byte| byte != b'\n');
    }

    /// Goes on in a string that `quote` ends, also from its middle. A backslash
    /// takes the next character with it if `has_escapes`, and a line break ends
    /// the string if it `is_one_line`. Returns whether the string has ended.
    pub fn skip_string(&mut self, quote: u8, has_escapes: bool, is_one_line: bool) -> bool {
        // A backslash and the longest character.
        while !self.must_stop(5) {
            match self.peek(0) {
                b'\n' if is_one_line => return true,
                b'\\' if has_escapes && !(is_one_line && self.peek(1) == b'\n') => {
                    self.skip(1);
                    self.skip(1);
                }
                byte => {
                    self.skip(1);
                    if byte == quote {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Notes what is between `start` and this place.
    pub fn note(&mut self, start: usize, style: Style) {
        self.note_range(start..self.at, style);
    }

    pub fn note_range(&mut self, range: Range<usize>, style: Style) {
        if !range.is_empty() {
            self.spans.push((range, style));
        }
    }

    pub fn spans(self) -> Spans {
        self.spans
    }
}
