//! The parts of a Markdown text, line by line: enough to see how it is built,
//! not what `CommonMark` makes of each line.

use crate::cursor::Cursor;
use crate::{Spans, Style};

/// A fence with a language opens a block of code; a bare one can also close it.
pub fn is_outside(line: &str) -> bool {
    fence(line).is_some_and(|(_, _, info)| !info.is_empty())
}

/// The mark of a fence, how often it is there, and what follows.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim();
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let count = line.len() - info.len();
    // Three marks and another one in the line are code in a text.
    (count >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, count, info.trim()))
}

pub fn spans(text: &str) -> Spans {
    let mut cursor = Cursor::new(text);
    let mut open: Option<(char, usize)> = None;
    while !cursor.is_at_end() {
        let start = cursor.at();
        let rest = cursor.rest();
        let line = rest.split('\n').next().unwrap_or(rest);
        let line = line.trim_end_matches('\r');
        if let Some((mark, count)) = open {
            cursor.note_range(start..start + line.len(), Style::Literal);
            let closes = |found: (char, usize, &str)| {
                found.0 == mark && found.1 >= count && found.2.is_empty()
            };
            if fence(unquoted(line)).is_some_and(closes) {
                open = None;
            }
            cursor.skip_line();
        } else if let Some((mark, count, _)) = fence(unquoted(line)) {
            open = Some((mark, count));
            cursor.note_range(start..start + line.len(), Style::Literal);
            cursor.skip_line();
        } else {
            block(&mut cursor, line);
        }
        // The line break, unless a comment went on after it.
        if cursor.peek(0) == b'\n' {
            cursor.skip(1);
        }
    }
    cursor.spans()
}

/// The line without the marks of the quotes around it.
fn unquoted(line: &str) -> &str {
    line.trim_start_matches([' ', '>'])
}

/// A line that is no code.
fn block(cursor: &mut Cursor, line: &str) {
    cursor.take_while(|byte| byte == b' ');
    while cursor.peek(0) == b'>' {
        let start = cursor.at();
        cursor.skip(1);
        cursor.note(start, Style::Comment);
        cursor.take_while(|byte| byte == b' ');
    }
    let start = cursor.at();
    let content = unquoted(line);
    let level = content.len() - content.trim_start_matches('#').len();
    let after = content[level..].chars().next();
    if (1..=6).contains(&level) && after.is_none_or(char::is_whitespace) {
        cursor.note_range(start..start + content.trim_end().len(), Style::Keyword);
        cursor.skip_line();
        return;
    }
    if is_rule(content) {
        cursor.note_range(start..start + content.trim_end().len(), Style::Comment);
        cursor.skip_line();
        return;
    }
    if let Some(length) = list_mark(content) {
        cursor.skip(length);
        cursor.note(start, Style::Keyword);
    }
    inline(cursor);
}

/// A line between two parts: `---`, `***` or `___`, also with spaces.
fn is_rule(line: &str) -> bool {
    let mut marks = line.chars().filter(|c| !c.is_whitespace());
    let Some(mark @ ('-' | '*' | '_')) = marks.next() else {
        return false;
    };
    let mut count = 1;
    for other in marks {
        if other != mark {
            return false;
        }
        count += 1;
    }
    count >= 3
}

/// The length of `-`, `*`, `+`, `1.` or `1)` before an item of a list.
fn list_mark(line: &str) -> Option<usize> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &line[digits..];
    let is_mark = match digits {
        0 => rest.starts_with(['-', '*', '+']),
        1..=9 => rest.starts_with(['.', ')']),
        _ => false,
    };
    let after = rest.chars().nth(1);
    (is_mark && after.is_none_or(char::is_whitespace)).then_some(digits + 1)
}

/// The text of a line: code, comments and the addresses of links.
fn inline(cursor: &mut Cursor) {
    while !cursor.is_at_end() && cursor.peek(0) != b'\n' {
        let start = cursor.at();
        let rest = cursor.rest();
        let line = rest.split('\n').next().unwrap_or(rest);
        match cursor.peek(0) {
            b'\\' => cursor.skip(if cursor.peek(1) == b'\n' { 1 } else { 2 }),
            b'`' => {
                let marks = cursor.take_while(|byte| byte == b'`');
                if let Some(length) = code_length(&line[marks.len()..], marks.len()) {
                    cursor.skip(length);
                    cursor.note(start, Style::Literal);
                }
            }
            b'<' if rest.starts_with("<!--") => {
                cursor.skip(4);
                cursor.skip_past("-->");
                cursor.note(start, Style::Comment);
            }
            b'<' => {
                let address = line[1..].split('>').next().unwrap_or("");
                let is_address = address.contains("://") || address.starts_with("mailto:");
                if is_address && address.len() + 1 < line.len() && !address.contains(' ') {
                    cursor.skip(address.len() + 2);
                    cursor.note(start, Style::Type);
                } else {
                    cursor.skip(1);
                }
            }
            b']' if cursor.peek(1) == b'(' => {
                cursor.skip(2);
                let inside = cursor.at();
                let mut depth = 1_usize;
                while !cursor.is_at_end() && cursor.peek(0) != b'\n' {
                    match cursor.peek(0) {
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    cursor.skip(1);
                }
                cursor.note(inside, Style::Type);
            }
            _ => cursor.skip(1),
        }
    }
}

/// The length of the code in `line`, which comes after `count` marks, with the
/// marks that end it.
fn code_length(line: &str, count: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(next) = line[at..].find('`') {
        let marks = line[at + next..].bytes().take_while(|byte| *byte == b'`');
        let marks = marks.count();
        at += next + marks;
        if marks == count {
            return Some(at);
        }
    }
    None
}
