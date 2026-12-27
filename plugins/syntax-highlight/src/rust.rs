//! The parts of a Rust source file.

use crate::cursor::Cursor;
use crate::{Spans, Style};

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

/// How an item begins that stands at the edge of the file.
const ITEMS: &[&str] = &[
    "fn ", "pub ", "pub(", "impl ", "impl<", "use ", "mod ", "struct ", "enum ", "trait ",
    "const ", "static ", "type ", "#[", "unsafe ", "async ",
];

/// An item at the edge of the file is hardly ever in a comment or a string.
pub fn is_outside(line: &str) -> bool {
    ITEMS.iter().any(|item| line.starts_with(item))
}

const fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

pub fn spans(text: &str) -> Spans {
    let mut cursor = Cursor::new(text);
    while !cursor.is_at_end() {
        let start = cursor.at();
        match (cursor.peek(0), cursor.peek(1)) {
            (b'/', b'/') => {
                cursor.skip_line();
                cursor.note(start, Style::Comment);
            }
            (b'/', b'*') => {
                skip_comment(&mut cursor);
                cursor.note(start, Style::Comment);
            }
            (b'"', _) => {
                cursor.skip(1);
                cursor.skip_string(b'"', true, false);
                cursor.note(start, Style::Literal);
            }
            (b'\'', next) => quote(&mut cursor, next),
            (b'0'..=b'9', _) => {
                number(&mut cursor);
                cursor.note(start, Style::Literal);
            }
            (byte, _) if is_word(byte) => word(&mut cursor),
            _ => cursor.skip(1),
        }
    }
    cursor.spans()
}

/// A comment, which can have others in it.
fn skip_comment(cursor: &mut Cursor) {
    let mut depth = 0_usize;
    while !cursor.is_at_end() {
        match (cursor.peek(0), cursor.peek(1)) {
            (b'/', b'*') => {
                cursor.skip(2);
                depth += 1;
            }
            (b'*', b'/') => {
                cursor.skip(2);
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
            _ => cursor.skip(1),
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

fn word(cursor: &mut Cursor) {
    let start = cursor.at();
    let word = cursor.take_while(is_word);
    match (word, cursor.peek(0)) {
        ("b" | "c", b'"') => {
            cursor.skip(1);
            cursor.skip_string(b'"', true, false);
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
            if cursor.peek(hashes) == b'"' {
                cursor.skip(hashes + 1);
                cursor.skip_past(&format!("\"{}", "#".repeat(hashes)));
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
