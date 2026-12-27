//! The parts of a Rust source file.

use crate::Style;
use crate::cursor::Cursor;
use crate::state::{Open, State};

const KEYWORDS: &[&str] = &[
    "Self", "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
    "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
    "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const PRIMITIVES: &[&str] = &[
    "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str", "u128", "u16",
    "u32", "u64", "u8", "usize",
];

const fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

/// The most `#` around a raw string, as the language has it.
const MAX_HASHES: usize = 255;

pub fn step(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    let style = match state.open {
        Open::Comment | Open::LineComment => Style::Comment,
        _ => Style::Literal,
    };
    match state.open {
        Open::Comment => comment(state, cursor),
        Open::LineComment => line_comment(state, cursor),
        Open::Text => text(state, cursor),
        Open::LongText => raw_text(state, cursor),
        _ => return code(state, cursor),
    }
    cursor.note(start, style);
}

fn code(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    match (cursor.peek(0), cursor.peek(1)) {
        (b'/', b'/') => {
            state.open = Open::LineComment;
            line_comment(state, cursor);
            cursor.note(start, Style::Comment);
        }
        (b'/', b'*') => {
            state.open = Open::Comment;
            comment(state, cursor);
            cursor.note(start, Style::Comment);
        }
        (b'"', _) => {
            cursor.skip(1);
            text(state, cursor);
            cursor.note(start, Style::Literal);
        }
        (b'\'', next) => quote(cursor, next),
        (b'0'..=b'9', _) => {
            number(cursor);
            cursor.note(start, Style::Literal);
        }
        (byte, _) if is_word(byte) => word(state, cursor),
        _ => cursor.skip(1),
    }
}

fn line_comment(state: &mut State, cursor: &mut Cursor) {
    cursor.skip_line();
    if cursor.peek(0) == b'\n' {
        *state = State::default();
    }
}

/// A comment, which can have others in it.
fn comment(state: &mut State, cursor: &mut Cursor) {
    while !cursor.must_stop(2) {
        match (cursor.peek(0), cursor.peek(1)) {
            (b'/', b'*') => {
                cursor.skip(2);
                state.count = state.count.saturating_add(1);
            }
            (b'*', b'/') => {
                cursor.skip(2);
                state.count = state.count.saturating_sub(1);
                if state.count == 0 {
                    *state = State::default();
                    return;
                }
            }
            _ => cursor.skip(1),
        }
    }
}

/// A string, from after its first quote.
fn text(state: &mut State, cursor: &mut Cursor) {
    let has_ended = cursor.skip_string(b'"', true, false);
    state.open = if has_ended { Open::Nothing } else { Open::Text };
}

/// A raw string, from after its first quote.
fn raw_text(state: &mut State, cursor: &mut Cursor) {
    let hashes = usize::try_from(state.count).unwrap_or(MAX_HASHES);
    while !cursor.must_stop(1 + hashes) {
        let byte = cursor.peek(0);
        cursor.skip(1);
        let is_end = || (0..hashes).all(|ahead| cursor.peek(ahead) == b'#');
        if byte == b'"' && is_end() {
            cursor.skip(hashes);
            *state = State::default();
            return;
        }
    }
}

/// A character, or a lifetime, which has no color.
fn quote(cursor: &mut Cursor, next: u8) {
    let start = cursor.at();
    cursor.skip(1);
    if next == b'\\' {
        cursor.skip_string(b'\'', true, true);
        cursor.note(start, Style::Literal);
        return;
    }
    let character = cursor.rest().chars().next().map_or(0, char::len_utf8);
    if next != b'\'' && next != b'\n' && cursor.peek(character) == b'\'' {
        cursor.skip(character + 1);
        cursor.note(start, Style::Literal);
    } else {
        cursor.take_while(is_word);
    }
}

fn number(cursor: &mut Cursor) {
    let digits = |cursor: &mut Cursor| {
        let part = cursor.take_while(is_word);
        // `1e-3`, but not `0xe-3`.
        let has_exponent = part.ends_with(['e', 'E']) && !part.starts_with("0x");
        if has_exponent && matches!(cursor.peek(0), b'-' | b'+') {
            cursor.skip(1);
            cursor.take_while(is_word);
        }
    };
    digits(cursor);
    // Not `0..5` and not `1.max(2)`.
    if cursor.peek(0) == b'.' && cursor.peek(1).is_ascii_digit() {
        cursor.skip(1);
        digits(cursor);
    }
}

fn word(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    let word = cursor.take_while(is_word);
    match (word, cursor.peek(0)) {
        ("b" | "c", b'"') => {
            cursor.skip(1);
            text(state, cursor);
            cursor.note(start, Style::Literal);
        }
        ("b", b'\'') => {
            cursor.skip(1);
            cursor.skip_string(b'\'', true, true);
            cursor.note(start, Style::Literal);
        }
        ("r" | "br" | "cr", b'"' | b'#') => {
            let hashes = cursor.rest().bytes().take_while(|byte| *byte == b'#');
            let hashes = hashes.count();
            if cursor.peek(hashes) == b'"' && hashes <= MAX_HASHES {
                cursor.skip(hashes + 1);
                state.open = Open::LongText;
                state.count = u32::try_from(hashes).unwrap_or(0);
                raw_text(state, cursor);
                cursor.note(start, Style::Literal);
            } else {
                // `r#type` is a name.
                cursor.skip(hashes);
                cursor.take_while(is_word);
            }
        }
        _ if KEYWORDS.binary_search(&word).is_ok() => cursor.note(start, Style::Keyword),
        _ if is_type(word) => cursor.note(start, Style::Type),
        _ => {}
    }
}

/// Whether `word` is written as a type is: `Vec` and `T`, but not `MAX`.
fn is_type(word: &str) -> bool {
    let mut letters = word.trim_start_matches('_').chars();
    let begins_large = letters.next().is_some_and(char::is_uppercase);
    let rest = letters.as_str();
    PRIMITIVES.binary_search(&word).is_ok()
        || begins_large && (rest.is_empty() || rest.contains(char::is_lowercase))
}
