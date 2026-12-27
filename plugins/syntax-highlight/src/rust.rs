//! The parts of a Rust source file.

use crate::Style;
use crate::cursor::{Cursor, Set, is_line_break};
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

/// Also what is not ASCII.
const WORD: Set = Set::WORDS.and(b"_");
/// What has no color and begins nothing.
const PLAIN: Set = WORD.and(b"/\"'").not();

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
        _ => {
            while cursor.has_room() && state.open == Open::Nothing {
                cursor.pass_all(&PLAIN);
                if cursor.has_room() {
                    token(state, cursor);
                }
            }
            return;
        }
    }
    cursor.note(start, style);
}

#[inline(never)]
fn token(state: &mut State, cursor: &mut Cursor) {
    let byte = cursor.peek(0);
    if byte.is_ascii_digit() {
        number(cursor);
    } else if WORD.has(byte) {
        word(state, cursor);
    } else if byte == b'"' {
        string(state, cursor, 0);
    } else if byte == b'\'' {
        quote(cursor);
    } else if byte == b'/' {
        slash(state, cursor);
    }
}

#[inline(never)]
fn slash(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    match cursor.peek(1) {
        b'/' => {
            state.open = Open::LineComment;
            line_comment(state, cursor);
        }
        b'*' => {
            state.open = Open::Comment;
            comment(state, cursor);
        }
        _ => return cursor.pass(1),
    }
    cursor.note(start, Style::Comment);
}

#[inline(never)]
fn line_comment(state: &mut State, cursor: &mut Cursor) {
    cursor.skip_line();
    if cursor.is_at_line_break() {
        *state = State::default();
    }
}

/// A comment, which can have others in it.
#[inline(never)]
fn comment(state: &mut State, cursor: &mut Cursor) {
    const INSIDE: Set = Set::of(b"/*").not();
    loop {
        cursor.pass_all(&INSIDE);
        if cursor.must_stop(2) {
            return;
        }
        match (cursor.peek(0), cursor.peek(1)) {
            (b'/', b'*') => {
                cursor.pass(2);
                state.count = state.count.saturating_add(1);
            }
            (b'*', b'/') => {
                cursor.pass(2);
                state.count = state.count.saturating_sub(1);
                if state.count == 0 {
                    *state = State::default();
                    return;
                }
            }
            _ => cursor.pass(1),
        }
    }
}

/// A string, after `before` bytes that belong to it.
#[inline(never)]
fn string(state: &mut State, cursor: &mut Cursor, before: usize) {
    let start = cursor.at() - before;
    cursor.pass(1);
    text(state, cursor);
    cursor.note(start, Style::Literal);
}

/// A string, from after its first quote.
fn text(state: &mut State, cursor: &mut Cursor) {
    let has_ended = cursor.skip_string(b'"', true, false);
    state.open = if has_ended { Open::Nothing } else { Open::Text };
}

/// A raw string, from after its first quote.
#[inline(never)]
fn raw_text(state: &mut State, cursor: &mut Cursor) {
    const INSIDE: Set = Set::of(b"\"").not();
    let hashes = usize::try_from(state.count).unwrap_or(MAX_HASHES);
    loop {
        cursor.pass_all(&INSIDE);
        if cursor.must_stop(1 + hashes) {
            return;
        }
        cursor.pass(1);
        if (0..hashes).all(|ahead| cursor.peek(ahead) == b'#') {
            cursor.pass(hashes);
            *state = State::default();
            return;
        }
    }
}

/// A character, or a lifetime, which has no color.
#[inline(never)]
fn quote(cursor: &mut Cursor) {
    let start = cursor.at();
    cursor.pass(1);
    let next = cursor.peek(0);
    if next == b'\\' {
        cursor.skip_string(b'\'', true, true);
        cursor.note(start, Style::Literal);
        return;
    }
    // The bytes that the first one says.
    let character = match next {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    };
    if next != b'\'' && !is_line_break(next) && cursor.peek(character) == b'\'' {
        cursor.pass(character + 1);
        cursor.note(start, Style::Literal);
    } else {
        cursor.pass_all(&WORD);
    }
}

#[inline(never)]
fn number(cursor: &mut Cursor) {
    let start = cursor.at();
    digits(cursor);
    // Not `0..5` and not `1.max(2)`.
    if cursor.peek(0) == b'.' && cursor.peek(1).is_ascii_digit() {
        cursor.pass(1);
        digits(cursor);
    }
    cursor.note(start, Style::Literal);
}

#[inline(never)]
fn digits(cursor: &mut Cursor) {
    let part = cursor.take(&WORD).as_bytes();
    // `1e-3`, but not `0xe-3`.
    if matches!(cursor.peek(0), b'-' | b'+')
        && matches!(part.last(), Some(b'e' | b'E'))
        && !part.starts_with(b"0x")
    {
        cursor.pass(1);
        cursor.pass_all(&WORD);
    }
}

#[inline(never)]
fn word(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    let word = cursor.take(&WORD);
    let next = cursor.peek(0);
    if matches!(next, b'"' | b'\'' | b'#') && word.len() <= 2 {
        prefixed(state, cursor, word);
    } else if let Some(style) = style_of(word) {
        cursor.note(start, style);
    }
}

/// What comes after `word`, which can begin a string.
#[inline(never)]
fn prefixed(state: &mut State, cursor: &mut Cursor, word: &str) {
    let start = cursor.at() - word.len();
    match (word, cursor.peek(0)) {
        ("b" | "c", b'"') => string(state, cursor, 1),
        ("b", b'\'') => {
            cursor.pass(1);
            cursor.skip_string(b'\'', true, true);
            cursor.note(start, Style::Literal);
        }
        ("r" | "br" | "cr", b'"' | b'#') => {
            let hashes = cursor.rest().bytes().take_while(|byte| *byte == b'#');
            let hashes = hashes.count();
            if cursor.peek(hashes) == b'"' && hashes <= MAX_HASHES {
                cursor.pass(hashes + 1);
                state.open = Open::LongText;
                state.count = u32::try_from(hashes).unwrap_or(0);
                raw_text(state, cursor);
                cursor.note(start, Style::Literal);
            } else {
                // `r#type` is a name.
                cursor.pass(hashes);
                cursor.pass_all(&WORD);
            }
        }
        _ => {
            if let Some(style) = style_of(word) {
                cursor.note(start, style);
            }
        }
    }
}

#[inline(never)]
fn style_of(word: &str) -> Option<Style> {
    let first = *word.as_bytes().first()?;
    if first.is_ascii_lowercase() {
        // Most names are neither.
        if !(2..=8).contains(&word.len()) {
            None
        } else if KEYWORDS.binary_search(&word).is_ok() {
            Some(Style::Keyword)
        } else {
            let is_primitive = word.len() <= 5 && PRIMITIVES.binary_search(&word).is_ok();
            is_primitive.then_some(Style::Type)
        }
    } else if word == "Self" {
        Some(Style::Keyword)
    } else {
        is_type(word).then_some(Style::Type)
    }
}

/// Whether `word` is written as a type is: `Vec` and `T`, but not `MAX`.
#[inline(never)]
fn is_type(word: &str) -> bool {
    let mut letters = word.trim_start_matches('_').chars();
    let begins_large = letters.next().is_some_and(char::is_uppercase);
    let rest = letters.as_str();
    begins_large && (rest.is_empty() || rest.contains(char::is_lowercase))
}
