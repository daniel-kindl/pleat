//! The parts of a TOML text.

use crate::Style;
use crate::cursor::Cursor;
use crate::state::{Open, State};

const fn is_bare(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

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
        _ => outside(state, cursor),
    }
}

/// What is in no comment and no string.
fn outside(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    let was_in_line = state.in_line;
    state.in_line = true;
    match cursor.peek(0) {
        b'\n' => {
            cursor.skip(1);
            state.in_line = false;
        }
        byte if is_blank(byte) => {
            cursor.take_while(is_blank);
            state.in_line = was_in_line;
        }
        b'#' => {
            state.open = Open::LineComment;
            line_comment(state, cursor);
            cursor.note(start, Style::Comment);
        }
        b'[' if !was_in_line && state.depth == 0 => header(cursor),
        b'[' | b'{' => {
            cursor.skip(1);
            state.depth = state.depth.saturating_add(1);
        }
        b']' | b'}' => {
            cursor.skip(1);
            state.depth = state.depth.saturating_sub(1);
        }
        quote @ (b'"' | b'\'') => {
            state.quote = quote;
            if cursor.peek(1) == quote && cursor.peek(2) == quote {
                cursor.skip(3);
                state.open = Open::LongText;
                long_text(state, cursor);
            } else {
                cursor.skip(1);
                state.open = Open::Text;
                text(state, cursor);
            }
            let is_key = state.open == Open::Nothing && ends_key(cursor);
            cursor.note(start, if is_key { Style::Type } else { Style::Literal });
        }
        byte if is_bare(byte) || byte == b'+' => word(cursor),
        _ => cursor.skip(1),
    }
}

fn line_comment(state: &mut State, cursor: &mut Cursor) {
    cursor.skip_line();
    if cursor.peek(0) == b'\n' {
        *state = state.closed();
    }
}

fn header(cursor: &mut Cursor) {
    let start = cursor.at();
    while !matches!(cursor.peek(0), b'\n' | b'#') && !cursor.is_at_end() {
        match cursor.peek(0) {
            quote @ (b'"' | b'\'') => {
                cursor.skip(1);
                cursor.skip_string(quote, quote == b'"', true);
            }
            b']' if cursor.peek(1) != b']' => {
                cursor.skip(1);
                break;
            }
            _ => cursor.skip(1),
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
fn long_text(state: &mut State, cursor: &mut Cursor) {
    let quote = state.quote;
    // The string can end with one or two quotes of its own.
    while !cursor.must_stop(5) {
        let ends = (0..3).all(|ahead| cursor.peek(ahead) == quote);
        if ends {
            cursor.skip(3);
            for _ in 0..2 {
                if cursor.peek(0) == quote {
                    cursor.skip(1);
                }
            }
            *state = state.closed();
            return;
        }
        let is_escape = cursor.peek(0) == b'\\' && quote == b'"';
        cursor.skip(1);
        if is_escape {
            cursor.skip(1);
        }
    }
}

/// Whether a key ends at this place: only another key or its value follows.
fn ends_key(cursor: &Cursor) -> bool {
    let rest = cursor.rest().trim_start_matches([' ', '\t']);
    rest.starts_with(['=', '.'])
}

/// A bare key, a number, a date or a word such as `true`.
fn word(cursor: &mut Cursor) {
    let start = cursor.at();
    if !cursor.peek(0).is_ascii_alphabetic() {
        number(cursor);
        return;
    }
    let word = cursor.take_while(is_bare);
    if ends_key(cursor) {
        cursor.note(start, Style::Type);
    } else if matches!(word, "true" | "false" | "inf" | "nan") {
        cursor.note(start, Style::Keyword);
    }
}

/// A number or a date, or the key `1.2`: only what follows tells them apart.
fn number(cursor: &mut Cursor) {
    let is_part = |byte| is_bare(byte) || matches!(byte, b'+' | b':');
    let start = cursor.at();
    let rest = cursor.rest();
    let number = rest.trim_start_matches(|c: char| c.is_ascii() && is_part(c as u8) || c == '.');
    let end = start + rest.len() - number.len();
    if !number.trim_start_matches([' ', '\t']).starts_with('=') {
        cursor.skip(end - start);
        cursor.note(start, Style::Literal);
        return;
    }
    while cursor.at() < end {
        let key = cursor.at();
        cursor.take_while(is_part);
        cursor.note(key, Style::Type);
        cursor.take_while(|byte| byte == b'.');
    }
}
