//! The parts of a Markdown text, line by line: enough to see how it is built,
//! not what `CommonMark` makes of each line.

use std::collections::BTreeMap;

use crate::Style;
use crate::cursor::{Cursor, WINDOW};
use crate::state::{Open, State};

/// How much of a line says what kind of line it is.
const LINE: usize = 1_024;
/// How far a step goes in a line. Each part of the line sees at least the rest
/// of [`WINDOW`] after it.
const INLINE: usize = WINDOW / 2;

pub fn step(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    if state.open == Open::Comment {
        comment(state, cursor);
        cursor.note(start, Style::Comment);
        return;
    }
    if cursor.peek(0) == b'\n' {
        cursor.skip(1);
        state.in_line = false;
        if state.open == Open::Title {
            *state = State::default();
        }
        return;
    }
    let is_new = !std::mem::replace(&mut state.in_line, true);
    match state.open {
        Open::Fence => {
            let line = Line::at(cursor);
            let ends = |(mark, count, info): (u8, u32, &str)| {
                mark == state.quote && count >= state.count && info.is_empty()
            };
            // Longer lines are no fence.
            if is_new && line.is_whole && fence(line.content).is_some_and(ends) {
                *state = state.closed();
            }
            rest_of_line(cursor, start, Style::Literal);
        }
        Open::Title => rest_of_line(cursor, start, Style::Keyword),
        _ if is_new => block(state, cursor),
        _ => inline(state, cursor),
    }
}

/// Goes on to the end of the line, and notes all of it.
fn rest_of_line(cursor: &mut Cursor, start: usize, style: Style) {
    let line = cursor.take_while(|byte| byte != b'\n');
    let end = cursor.at() - (line.len() - line.trim_end_matches('\r').len());
    cursor.note_range(start..end, style);
}

/// The beginning of a line.
struct Line<'a> {
    /// How long the marks of the quotes around it are, with the blanks.
    quoted: usize,
    /// What follows, up to [`LINE`] bytes.
    content: &'a str,
    /// The line ends there.
    is_whole: bool,
}

impl<'a> Line<'a> {
    fn at(cursor: &Cursor<'a>) -> Self {
        let rest = cursor.rest();
        let content = rest.trim_start_matches([' ', '>']);
        let quoted = rest.len() - content.len();
        let near = &content[..content.floor_char_boundary(LINE)];
        let end = near.find('\n');
        let is_whole = end.is_some() || near.len() == content.len() && !cursor.is_cut();
        let content = end.map_or(near, |end| &near[..end]);
        Self {
            quoted,
            content: content.trim_end_matches('\r'),
            is_whole,
        }
    }
}

/// The mark of a fence, how often it is there, and what follows.
fn fence(line: &str) -> Option<(u8, u32, &str)> {
    let line = line.trim();
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let count = u32::try_from(line.len() - info.len()).ok()?;
    let mark = u8::try_from(mark).ok()?;
    // Three marks and another one in the line are code in a text.
    (count >= 3 && !(mark == b'`' && info.contains('`'))).then_some((mark, count, info.trim()))
}

/// The beginning of a line that is no code.
fn block(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    let line = Line::at(cursor);
    if let Some((mark, count, _)) = fence(line.content) {
        state.open = Open::Fence;
        state.quote = mark;
        state.count = count;
        rest_of_line(cursor, start, Style::Literal);
        return;
    }
    let content = start + line.quoted;
    while cursor.at() < content {
        cursor.take_while(|byte| byte == b' ');
        let mark = cursor.at();
        cursor.take_while(|byte| byte == b'>');
        cursor.note(mark, Style::Comment);
    }
    let level = line.content.len() - line.content.trim_start_matches('#').len();
    let after = line.content[level..].chars().next();
    if (1..=6).contains(&level) && after.is_none_or(char::is_whitespace) {
        state.open = Open::Title;
        rest_of_line(cursor, content, Style::Keyword);
    } else if line.is_whole && is_rule(line.content) {
        rest_of_line(cursor, content, Style::Comment);
    } else if let Some(length) = list_mark(line.content) {
        cursor.skip(length);
        cursor.note(content, Style::Keyword);
    } else if line.quoted == 0 {
        inline(state, cursor);
    }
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

/// The marks of code in a line, found once: a step can see many.
struct Marks {
    /// Where the line ends, or what the step sees of it.
    end: usize,
    /// Where the marks of each length begin.
    starts: BTreeMap<usize, Vec<usize>>,
}

impl Marks {
    /// Those of the line from the place of `cursor` on.
    fn after(cursor: &Cursor) -> Self {
        let (at, rest) = (cursor.at(), cursor.rest());
        let length = rest.find('\n').unwrap_or(rest.len());
        let mut starts = BTreeMap::<_, Vec<_>>::new();
        let mut marks = 0;
        for (index, byte) in rest.bytes().take(length).chain(*b"\n").enumerate() {
            if byte == b'`' {
                marks += 1;
            } else if marks > 0 {
                starts.entry(marks).or_default().push(at + index - marks);
                marks = 0;
            }
        }
        Self {
            end: at + length,
            starts,
        }
    }

    /// Where the code ends that begins before `at`, after `count` marks.
    fn end_of_code(&self, at: usize, count: usize) -> Option<usize> {
        let starts = self.starts.get(&count)?;
        let next = starts.partition_point(|start| *start < at);
        starts.get(next).map(|start| start + count)
    }
}

/// The text of a line: code, comments and the addresses of links.
fn inline(state: &mut State, cursor: &mut Cursor) {
    let stop = cursor.at() + INLINE;
    let mut marks = None;
    while cursor.at() < stop && !cursor.is_at_end() && cursor.peek(0) != b'\n' {
        let start = cursor.at();
        match cursor.peek(0) {
            b'\\' if cursor.peek(1) != b'\n' => cursor.skip(2),
            b'`' => {
                // Those of another line are of no use after a comment.
                marks.take_if(|marks: &mut Marks| marks.end < start);
                let marks = marks.get_or_insert_with(|| Marks::after(cursor));
                let count = cursor.take_while(|byte| byte == b'`').len();
                if let Some(end) = marks.end_of_code(cursor.at(), count) {
                    cursor.skip(end - cursor.at());
                    cursor.note(start, Style::Literal);
                }
            }
            b'<' if cursor.rest().starts_with("<!--") => {
                cursor.skip(4);
                state.open = Open::Comment;
                comment(state, cursor);
                cursor.note(start, Style::Comment);
                if state.open == Open::Comment {
                    return;
                }
            }
            b'<' => {
                cursor.skip(1);
                let rest = cursor.rest();
                let is_out = |byte| matches!(byte, b'<' | b'>' | b' ' | b'\n');
                let length = rest.bytes().position(is_out).unwrap_or(rest.len());
                let address = &rest[..length];
                let is_address = address.contains("://") || address.starts_with("mailto:");
                // What follows another `<` can be code or a link.
                if is_address && cursor.peek(length) == b'>' {
                    cursor.skip(length + 1);
                    cursor.note(start, Style::Type);
                }
            }
            b']' if cursor.peek(1) == b'(' => {
                cursor.skip(2);
                skip_address(cursor);
                cursor.note(start + 2, Style::Type);
            }
            _ => cursor.skip(1),
        }
    }
}

/// A comment, from after its first mark. It can go on over several lines.
fn comment(state: &mut State, cursor: &mut Cursor) {
    while !cursor.must_stop(3) {
        if cursor.peek(0) == b'-' && cursor.peek(1) == b'-' && cursor.peek(2) == b'>' {
            cursor.skip(3);
            *state = state.closed();
            return;
        }
        cursor.skip(1);
    }
}

/// Goes on to the bracket that ends the address of a link, or to the end of the
/// line.
fn skip_address(cursor: &mut Cursor) {
    let mut depth = 0_usize;
    while !cursor.is_at_end() {
        match cursor.peek(0) {
            b'\n' => return,
            b'(' => depth += 1,
            b')' if depth == 0 => return,
            b')' => depth -= 1,
            _ => {}
        }
        cursor.skip(1);
    }
}
