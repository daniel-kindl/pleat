//! The parts of a TOML text.

use crate::cursor::Cursor;
use crate::{Spans, Style};

/// The header of a table begins outside of every string.
pub fn is_outside(line: &str) -> bool {
    let name = line.trim_start_matches('[');
    name.len() < line.len()
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.trim_end().ends_with(']')
}

const fn is_bare(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

/// Whether a key ends at this place: only another key or its value follows.
fn ends_key(cursor: &Cursor) -> bool {
    let rest = cursor.rest().trim_start_matches([' ', '\t']);
    rest.starts_with(['=', '.'])
}

pub fn spans(text: &str) -> Spans {
    let mut cursor = Cursor::new(text);
    // How many arrays and inline tables are open.
    let mut depth = 0_usize;
    let mut is_line_start = true;
    while !cursor.is_at_end() {
        let start = cursor.at();
        let was_line_start = std::mem::replace(&mut is_line_start, false);
        match cursor.peek(0) {
            b'\n' => {
                cursor.skip(1);
                is_line_start = true;
            }
            b' ' | b'\t' => {
                cursor.skip(1);
                is_line_start = was_line_start;
            }
            b'#' => {
                cursor.skip_line();
                cursor.note(start, Style::Comment);
            }
            b'[' if was_line_start && depth == 0 => header(&mut cursor),
            b'[' | b'{' => {
                cursor.skip(1);
                depth += 1;
            }
            b']' | b'}' => {
                cursor.skip(1);
                depth = depth.saturating_sub(1);
            }
            quote @ (b'"' | b'\'') => {
                string(&mut cursor, quote);
                let style = if ends_key(&cursor) {
                    Style::Type
                } else {
                    Style::Literal
                };
                cursor.note(start, style);
            }
            byte if is_bare(byte) || byte == b'+' => word(&mut cursor),
            _ => cursor.skip(1),
        }
    }
    cursor.spans()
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

fn string(cursor: &mut Cursor, quote: u8) {
    let has_escapes = quote == b'"';
    if cursor.peek(1) != quote || cursor.peek(2) != quote {
        cursor.skip(1);
        cursor.skip_string(quote, has_escapes, true);
        return;
    }
    cursor.skip(3);
    while !cursor.is_at_end() {
        cursor.skip_string(quote, has_escapes, false);
        if cursor.peek(0) == quote && cursor.peek(1) == quote {
            // The string can end with one or two quotes of its own.
            cursor.skip(2);
            for _ in 0..2 {
                if cursor.peek(0) == quote {
                    cursor.skip(1);
                }
            }
            return;
        }
    }
}

/// A bare key, a number, a date or a word such as `true`.
fn word(cursor: &mut Cursor) {
    let start = cursor.at();
    cursor.take_while(|byte| is_bare(byte) || byte == b'+');
    let is_number = cursor.peek(0) == b'.' && cursor.peek(1).is_ascii_digit();
    if ends_key(cursor) && !(is_number && is_value(cursor, start)) {
        cursor.note(start, Style::Type);
        return;
    }
    cursor.take_while(|byte| is_bare(byte) || matches!(byte, b'+' | b'.' | b':'));
    let word = &cursor.text()[start..cursor.at()];
    let is_name = word.starts_with(|c: char| c.is_ascii_alphabetic());
    let style = if is_name {
        Style::Keyword
    } else {
        Style::Literal
    };
    if !is_name || matches!(word, "true" | "false" | "inf" | "nan") {
        cursor.note(start, style);
    }
}

/// Whether what begins at `start` is after a `=`, `[` or `,` and not a key.
fn is_value(cursor: &Cursor, start: usize) -> bool {
    let rest = cursor.rest();
    let line = rest.split('\n').next().unwrap_or(rest);
    let number = line.trim_start_matches(|c: char| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '_' | '-' | '+')
    });
    let before = cursor.text()[..start].trim_end_matches([' ', '\t']);
    before.ends_with(['=', '[', ',']) && !number.trim_start_matches([' ', '\t']).starts_with('=')
}
