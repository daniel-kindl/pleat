//! Goes through a text in steps and notes its parts.
//!
//! The interpreter of Pleat takes the fuel for all of a function when it
//! begins, also for the branches that do not run; only a loop pays for each
//! turn. So the parts of a text that are rare or long have functions of their
//! own here that are never inlined, and the loops are small.

use std::ops::Range;

use crate::{Spans, Style};

/// How much of the text a step sees from where it begins, so that no step
/// takes long. What the whole of it does not end is taken for something
/// simpler: a string for a value, though a colon follows somewhere.
pub const WINDOW: usize = 4_096;

/// How far a step goes in a text without anything open. Each part of the text
/// sees at least the rest of [`WINDOW`] after it.
const ROOM: usize = WINDOW / 2;

/// Each of these ends a line, and so do both, as in the editor.
pub const LINE_BREAK: &[u8] = b"\r\n";

pub const fn is_line_break(byte: u8) -> bool {
    matches!(byte, b'\r' | b'\n')
}

/// Some of the bytes. A set has to have all bytes that are not ASCII or none.
pub struct Set([bool; 256]);

impl Set {
    pub const LETTERS_AND_DIGITS: Self = {
        let mut set = [false; 256];
        let mut byte = 0;
        while byte < 128 {
            #[expect(clippy::cast_possible_truncation, reason = "it is below 128")]
            let letter = byte as u8;
            set[byte] = letter.is_ascii_alphanumeric();
            byte += 1;
        }
        Self(set)
    };

    /// Letters, digits and what is not ASCII.
    pub const WORDS: Self = {
        let Self(mut set) = Self::LETTERS_AND_DIGITS;
        let mut byte = 128;
        while byte < 256 {
            set[byte] = true;
            byte += 1;
        }
        Self(set)
    };

    pub const fn of(bytes: &[u8]) -> Self {
        Self([false; 256]).and(bytes)
    }

    /// With these ASCII characters.
    pub const fn and(&self, bytes: &[u8]) -> Self {
        let mut set = self.0;
        let mut index = 0;
        while index < bytes.len() {
            assert!(bytes[index].is_ascii());
            set[bytes[index] as usize] = true;
            index += 1;
        }
        Self(set)
    }

    pub const fn not(&self) -> Self {
        let mut set = self.0;
        let mut byte = 0;
        while byte < 256 {
            set[byte] = !set[byte];
            byte += 1;
        }
        Self(set)
    }

    pub const fn has(&self, byte: u8) -> bool {
        self.0[byte as usize]
    }
}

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
    pub const fn peek(&self, ahead: usize) -> u8 {
        let at = self.at + ahead;
        if at < self.step.end {
            self.text.as_bytes()[at]
        } else {
            0
        }
    }

    /// Whether the step can go on with another part.
    pub const fn has_room(&self) -> bool {
        self.at < self.step.start + ROOM && self.at < self.step.end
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

    /// How many bytes from here on are in `set`.
    #[inline(never)]
    pub fn count(&self, set: &Set) -> usize {
        let rest = &self.text.as_bytes()[self.at..self.step.end];
        let length = rest.iter().position(|byte| !set.has(*byte));
        length.unwrap_or(rest.len())
    }

    /// Goes on by ASCII characters that the step has seen.
    pub const fn pass(&mut self, characters: usize) {
        self.at += characters;
    }

    /// Goes on while the bytes are in `set`.
    pub fn pass_all(&mut self, set: &Set) {
        // Most are not there at all, and a call takes more fuel.
        if set.has(self.peek(0)) {
            self.at += self.count(set);
        }
    }

    /// Goes on while the bytes are in `set`, and returns what is there.
    pub fn take(&mut self, set: &Set) -> &'a str {
        let start = self.at;
        self.at += self.count(set);
        &self.text[start..self.at]
    }

    /// The first byte after the ones in `set`; 0 after the end.
    pub fn after(&self, set: &Set) -> u8 {
        let next = self.peek(0);
        if set.has(next) {
            self.peek(self.count(set))
        } else {
            next
        }
    }

    /// The text from `start` to this place.
    pub fn since(&self, start: usize) -> &'a str {
        &self.text[start..self.at]
    }

    /// Whether the line ends at this place.
    pub const fn is_at_line_break(&self) -> bool {
        is_line_break(self.peek(0))
    }

    /// How many bytes the line goes on.
    pub fn count_line(&self) -> usize {
        const LINE: Set = Set::of(LINE_BREAK).not();
        self.count(&LINE)
    }

    /// Goes on to the end of the line, before its line break.
    pub fn skip_line(&mut self) {
        self.at += self.count_line();
    }

    /// Goes on in a string that `quote` ends, also from its middle. A backslash
    /// takes the next character with it if `has_escapes`, and a line break ends
    /// the string if it `is_one_line`. Returns whether the string has ended.
    #[inline(never)]
    pub fn skip_string(&mut self, quote: u8, has_escapes: bool, is_one_line: bool) -> bool {
        const INSIDE: Set = Set::of(b"\"'\\").and(LINE_BREAK).not();
        loop {
            self.pass_all(&INSIDE);
            let byte = self.peek(0);
            if byte == quote {
                self.pass(1);
                return true;
            }
            // A backslash and the longest character.
            if self.must_stop(5) {
                return false;
            }
            if is_line_break(byte) && is_one_line {
                return true;
            }
            self.pass(1);
            if byte == b'\\' && has_escapes && !(is_one_line && self.is_at_line_break()) {
                self.skip(1);
            }
        }
    }

    /// Notes what is between `start` and this place.
    pub fn note(&mut self, start: usize, style: Style) {
        self.note_range(start..self.at, style);
    }

    #[inline(never)]
    pub fn note_range(&mut self, range: Range<usize>, style: Style) {
        if !range.is_empty() {
            self.spans.push((range, style));
        }
    }
}
