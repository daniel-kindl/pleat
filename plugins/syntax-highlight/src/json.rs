//! The parts of a JSON text.

use crate::Style;
use crate::cursor::Cursor;
use crate::state::{Open, State};

pub fn step(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    if state.open == Open::Text {
        if cursor.skip_string(b'"', true, true) {
            *state = State::default();
        }
        cursor.note(start, Style::Literal);
        return;
    }
    match cursor.peek(0) {
        b'"' => {
            cursor.skip(1);
            let has_ended = cursor.skip_string(b'"', true, true);
            if !has_ended {
                state.open = Open::Text;
            }
            let is_key = has_ended && cursor.rest().trim_start().starts_with(':');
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
