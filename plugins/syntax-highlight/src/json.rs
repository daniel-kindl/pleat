//! The parts of a JSON text.

use crate::cursor::Cursor;
use crate::{Spans, Style};

pub fn spans(text: &str) -> Spans {
    let mut cursor = Cursor::new(text);
    while !cursor.is_at_end() {
        let start = cursor.at();
        match cursor.peek(0) {
            b'"' => {
                cursor.skip(1);
                cursor.skip_string(b'"', true, true);
                let is_key = cursor.rest().trim_start().starts_with(':');
                let style = if is_key { Style::Type } else { Style::Literal };
                cursor.note(start, style);
            }
            b'-' | b'0'..=b'9' => {
                cursor.take_while(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'+' | b'.')
                });
                cursor.note(start, Style::Literal);
            }
            byte if byte.is_ascii_alphabetic() => {
                let word = cursor.take_while(|byte| byte.is_ascii_alphanumeric());
                if matches!(word, "true" | "false" | "null") {
                    cursor.note(start, Style::Keyword);
                }
            }
            _ => cursor.skip(1),
        }
    }
    cursor.spans()
}
