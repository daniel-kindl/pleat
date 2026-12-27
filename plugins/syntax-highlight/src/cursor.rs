//! Goes through a text in steps and notes its parts.

use std::ops::Range;

use crate::{Spans, Style};

/// How much of the text a step sees from where it begins, so that no step
/// takes long. What the whole of it does not end is taken for something
/// simpler: a string for a value, though a colon follows somewhere.
pub const WINDOW: usize = 4_096;

/// A place in the text. Each move goes over whole characters and stays in what
/// the step sees.
pub struct Cursor<'a> {
    text: &'a str,
    /// The document ends with the text.
    is_last: bool,
    at: usize,
    /// Where the step began, and the end of what it sees.
    step: Range<usize>,
    pub spans: Spans,
}

impl<'a> Cursor<'a> {
    pub const fn new(text: &'a str, is_last: bool) -> Self {
        Self {
            text,
            is_last,
            at: 0,
            step: 0..0,
            spans: Vec::new(),
        }
    }

    /// Begins a step here. What it sees depends on the text after this place
    /// alone.
    pub fn begin_step(&mut self) {
        self.step = self.at..self.text.floor_char_boundary(self.at + WINDOW);
    }

    /// Whether the text goes on after what the step sees.
    pub const fn is_cut(&self) -> bool {
        !self.is_last || self.step.end < self.text.len()
    }

    pub const fn at(&self) -> usize {
        self.at
    }

    pub fn rest(&self) -> &'a str {
        &self.text[self.at..self.step.end]
    }

    /// The byte `ahead` of this place; 0 after the end.
    pub fn peek(&self, ahead: usize) -> u8 {
        let at = self.at + ahead;
        let byte = self.text.as_bytes().get(at);
        byte.filter(|_| at < self.step.end).copied().unwrap_or(0)
    }

    pub const fn is_at_end(&self) -> bool {
        self.at >= self.step.end
    }

    /// Whether the step has to end before a mark of `length` bytes that it may
    /// see a part of. The next step sees all of it.
    pub const fn must_stop(&self, length: usize) -> bool {
        let left = self.step.end - self.at;
        left == 0 || left < length && self.is_cut() && self.at > self.step.start
    }

    /// Goes on by `bytes`, or to the end of the character that is there.
    pub fn skip(&mut self, bytes: usize) {
        self.at = (self.at + bytes).min(self.step.end);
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
}
