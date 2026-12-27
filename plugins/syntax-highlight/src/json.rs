//! The parts of a JSON text.

use crate::Style;
use crate::cursor::{Cursor, Set};
use crate::state::{Open, State};

const LETTERS: Set = Set::LETTERS_AND_DIGITS;
/// What has no color and begins nothing.
const PLAIN: Set = LETTERS.and(b"\"-").not();
const NUMBER: Set = LETTERS.and(b"-+.");
const BLANK: Set = Set::of(b" \t\r\n");

pub fn step(state: &mut State, cursor: &mut Cursor) {
    if state.open == Open::Text {
        let start = cursor.at();
        if cursor.skip_string(b'"', true, true) {
            *state = State::default();
        }
        cursor.note(start, Style::Literal);
        return;
    }
    while cursor.has_room() && state.open == Open::Nothing {
        cursor.pass_all(&PLAIN);
        if cursor.has_room() {
            token(state, cursor);
        }
    }
}

#[inline(never)]
fn token(state: &mut State, cursor: &mut Cursor) {
    let byte = cursor.peek(0);
    if byte == b'"' {
        text(state, cursor);
    } else if byte.is_ascii_alphabetic() {
        word(cursor);
    } else {
        let start = cursor.at();
        cursor.pass_all(&NUMBER);
        cursor.note(start, Style::Literal);
    }
}

#[inline(never)]
fn text(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    cursor.pass(1);
    let has_ended = cursor.skip_string(b'"', true, true);
    if !has_ended {
        state.open = Open::Text;
    }
    let is_key = has_ended && cursor.after(&BLANK) == b':';
    let style = if is_key { Style::Type } else { Style::Literal };
    cursor.note(start, style);
}

#[inline(never)]
fn word(cursor: &mut Cursor) {
    let start = cursor.at();
    let word = cursor.take(&LETTERS);
    if matches!(word.len(), 4 | 5) && matches!(word, "true" | "false" | "null") {
        cursor.note(start, Style::Keyword);
    }
}
