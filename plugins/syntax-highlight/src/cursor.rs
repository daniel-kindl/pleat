//! Goes through a text and notes its parts.

use std::ops::Range;

use crate::{Spans, Style};

/// A place in a text. Each step goes over whole characters.
pub struct Cursor<'a> {
    text: &'a str,
    at: usize,
    spans: Spans,
}

impl<'a> Cursor<'a> {
    pub const fn new(text: &'a str) -> Self {
        Self {
            text,
            at: 0,
            spans: Vec::new(),
        }
    }

    pub const fn text(&self) -> &'a str {
        self.text
    }

    pub const fn at(&self) -> usize {
        self.at
    }

    pub fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    /// The byte `ahead` of this place; 0 after the end.
    pub fn peek(&self, ahead: usize) -> u8 {
        let byte = self.text.as_bytes().get(self.at + ahead);
        byte.copied().unwrap_or(0)
    }

    pub fn is_at_end(&self) -> bool {
        self.at >= self.text.len()
    }

    /// Goes on by `bytes`, or to the end of the character that is there.
    pub fn skip(&mut self, bytes: usize) {
        self.at = (self.at + bytes).min(self.text.len());
        while !self.text.is_char_boundary(self.at) {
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

    /// Goes on after the next `end`, or to the end of the text.
    pub fn skip_past(&mut self, end: &str) {
        let rest = self.rest();
        self.at += rest.find(end).map_or(rest.len(), |at| at + end.len());
    }

    /// Goes over a string that `quote` ends, from after its first quote. A
    /// backslash takes the next character with it if `has_escapes`, and a line
    /// break ends the string if it `is_one_line`.
    pub fn skip_string(&mut self, quote: u8, has_escapes: bool, is_one_line: bool) {
        while !self.is_at_end() {
            match self.peek(0) {
                b'\n' if is_one_line => return,
                b'\\' if has_escapes && !(is_one_line && self.peek(1) == b'\n') => self.skip(2),
                byte => {
                    self.skip(1);
                    if byte == quote {
                        return;
                    }
                }
            }
        }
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
