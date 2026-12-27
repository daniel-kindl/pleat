//! The parts of a TOML text.

use crate::Style;
use crate::cursor::{Cursor, LINE_BREAK, Set};
use crate::state::{Open, State};

const BARE: Set = Set::LETTERS_AND_DIGITS.and(b"_-");
const BLANK: Set = Set::of(b" \t");
/// What has no color, begins nothing and is no line break.
const PLAIN: Set = BARE.and(b" #[]{}\"'+\t").and(LINE_BREAK).not();
const NUMBER: Set = BARE.and(b"+:");

pub fn step(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    match state.open {
        Open::LineComment => {
            line_comment(state, cursor);
            cursor.note(start, Style::Comment);
        }
        Open::Text => {
            text(state, cursor);
            cursor.note(start, Style::Literal);
        }
        Open::LongText => {
            long_text(state, cursor);
            cursor.note(start, Style::Literal);
        }
        _ => {
            while cursor.has_room() && state.open == Open::Nothing {
                outside(state, cursor);
            }
        }
    }
}

/// What is in no comment and no string.
#[inline(never)]
fn outside(state: &mut State, cursor: &mut Cursor) {
    let byte = cursor.peek(0);
    if BARE.has(byte) || byte == b'+' {
        state.in_line = true;
        word(cursor);
    } else if byte == b'"' || byte == b'\'' {
        state.in_line = true;
        string(state, cursor, byte);
    } else if BLANK.has(byte) {
        cursor.pass_all(&BLANK);
    } else if PLAIN.has(byte) {
        state.in_line = true;
        cursor.pass_all(&PLAIN);
    } else {
        mark(state, cursor, byte);
    }
}

/// A character that has a meaning alone.
#[inline(never)]
fn mark(state: &mut State, cursor: &mut Cursor, byte: u8) {
    let start = cursor.at();
    match byte {
        b'\r' | b'\n' => {
            cursor.pass(1);
            state.in_line = false;
            return;
        }
        b'#' => {
            state.open = Open::LineComment;
            line_comment(state, cursor);
            cursor.note(start, Style::Comment);
        }
        b'[' if !state.in_line && state.depth == 0 => header(cursor),
        b'[' | b'{' => {
            cursor.pass(1);
            state.depth = state.depth.saturating_add(1);
        }
        b']' | b'}' => {
            cursor.pass(1);
            state.depth = state.depth.saturating_sub(1);
        }
        // The end.
        _ => return,
    }
    state.in_line = true;
}

#[inline(never)]
fn string(state: &mut State, cursor: &mut Cursor, quote: u8) {
    let start = cursor.at();
    if cursor.peek(1) == quote && cursor.peek(2) == quote {
        cursor.pass(3);
        state.quote = quote;
        state.open = Open::LongText;
        long_text(state, cursor);
    } else {
        cursor.pass(1);
        if !cursor.skip_string(quote, quote == b'"', true) {
            state.quote = quote;
            state.open = Open::Text;
        }
    }
    let is_key = state.open == Open::Nothing && ends_key(cursor);
    cursor.note(start, if is_key { Style::Type } else { Style::Literal });
}

#[inline(never)]
fn line_comment(state: &mut State, cursor: &mut Cursor) {
    cursor.skip_line();
    if cursor.is_at_line_break() {
        *state = state.closed();
    }
}

#[inline(never)]
fn header(cursor: &mut Cursor) {
    const PLAIN: Set = Set::of(b"\"']#").and(LINE_BREAK).not();
    let start = cursor.at();
    loop {
        cursor.pass_all(&PLAIN);
        match cursor.peek(0) {
            quote @ (b'"' | b'\'') => {
                cursor.pass(1);
                cursor.skip_string(quote, quote == b'"', true);
            }
            b']' => {
                cursor.pass(1);
                if cursor.peek(0) != b']' {
                    break;
                }
            }
            _ => break,
        }
    }
    cursor.note(start, Style::Keyword);
}

/// A string in one line, from after its first quote.
fn text(state: &mut State, cursor: &mut Cursor) {
    if cursor.skip_string(state.quote, state.quote == b'"', true) {
        *state = state.closed();
    }
}

/// A string that three quotes end, from after the first three.
#[inline(never)]
fn long_text(state: &mut State, cursor: &mut Cursor) {
    const INSIDE: Set = Set::of(b"\"'\\").not();
    let quote = state.quote;
    // The string can end with one or two quotes of its own.
    loop {
        cursor.pass_all(&INSIDE);
        if cursor.must_stop(5) {
            return;
        }
        let ends = (0..3).all(|ahead| cursor.peek(ahead) == quote);
        if ends {
            cursor.pass(3);
            for _ in 0..2 {
                if cursor.peek(0) == quote {
                    cursor.pass(1);
                }
            }
            *state = state.closed();
            return;
        }
        let is_escape = cursor.peek(0) == b'\\' && quote == b'"';
        cursor.pass(1);
        if is_escape {
            cursor.skip(1);
        }
    }
}

/// Whether a key ends at this place: only another key or its value follows.
fn ends_key(cursor: &Cursor) -> bool {
    matches!(cursor.after(&BLANK), b'=' | b'.')
}

/// A bare key, a number, a date or a word such as `true`.
#[inline(never)]
fn word(cursor: &mut Cursor) {
    let start = cursor.at();
    if !cursor.peek(0).is_ascii_alphabetic() {
        number(cursor);
        return;
    }
    cursor.pass_all(&BARE);
    if ends_key(cursor) {
        cursor.note(start, Style::Type);
    } else if matches!(cursor.at() - start, 3..=5) && is_value(cursor.since(start)) {
        cursor.note(start, Style::Keyword);
    }
}

#[inline(never)]
fn is_value(word: &str) -> bool {
    matches!(word, "true" | "false" | "inf" | "nan")
}

/// A number or a date, or the key `1.2`: only what follows tells them apart.
#[inline(never)]
fn number(cursor: &mut Cursor) {
    const ALL: Set = NUMBER.and(b".");
    let start = cursor.at();
    cursor.pass_all(&ALL);
    let next = cursor.after(&BLANK);
    if next == b'=' || key_goes_on(cursor, start, next) {
        note_keys(cursor, start);
    } else {
        cursor.note(start, Style::Literal);
    }
}

/// Whether what begins at `start` is a part of a key with blanks around a dot:
/// `1 . a` or `1. a`. `next` comes after the blanks.
#[inline(never)]
fn key_goes_on(cursor: &Cursor, start: usize, next: u8) -> bool {
    const NAME: Set = BARE.and(b"\"'");
    next == b'.' || NAME.has(next) && cursor.since(start).ends_with('.')
}

/// The parts of a key such as `1.2`, from `start` to this place.
#[inline(never)]
fn note_keys(cursor: &mut Cursor, start: usize) {
    let mut key = start;
    for (at, byte) in (start..).zip(cursor.since(start).bytes()) {
        if byte == b'.' {
            cursor.note_range(key..at, Style::Type);
            key = at + 1;
        }
    }
    cursor.note(key, Style::Type);
}
