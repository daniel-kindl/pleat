//! The parts of a Markdown text, line by line: enough to see how it is built,
//! not what `CommonMark` makes of each line.

use std::collections::BTreeMap;

use crate::Style;
use crate::cursor::{Cursor, LINE_BREAK, Set, is_line_break};
use crate::state::{Open, State};

/// How much of a line says what kind of line it is.
const LINE: usize = 1_024;
/// How far code goes, mostly.
const NEAR: usize = 64;

const BREAKS: Set = Set::of(LINE_BREAK);
/// What is around a line in quotes.
const QUOTED: Set = Set::of(b" >");
const BLANKS: Set = Set::of(b" ");
/// How many lists can begin in one line: each looks at the line again.
const LISTS: usize = 4;

pub fn step(state: &mut State, cursor: &mut Cursor) {
    let start = cursor.at();
    if state.open == Open::Fence {
        while cursor.has_room() && state.open == Open::Fence {
            line_of_code(state, cursor);
        }
        if cursor.at() > start {
            return;
        }
        // The code ended before this line, and each step has to go on.
    }
    match state.open {
        Open::Comment => {
            comment(state, cursor);
            cursor.note(start, Style::Comment);
        }
        Open::Title => title(state, cursor),
        _ => {
            while cursor.has_room() && state.open == Open::Nothing {
                line(state, cursor);
            }
        }
    }
}

/// A line that is no code, or what is left of it.
#[inline(never)]
fn line(state: &mut State, cursor: &mut Cursor) {
    if cursor.is_at_line_break() {
        cursor.pass_all(&BREAKS);
        state.in_line = false;
    } else if state.in_line {
        inline(state, cursor);
    } else {
        state.in_line = true;
        block(state, cursor);
    }
}

/// A line in a fence, or what is left of it.
#[inline(never)]
fn line_of_code(state: &mut State, cursor: &mut Cursor) {
    if cursor.is_at_line_break() {
        cursor.pass_all(&BREAKS);
        state.in_line = false;
        return;
    }
    let start = cursor.at();
    if !state.in_line {
        if !pass_quotes(state.depth, cursor) {
            // The quote has ended, and the code with it. The line is another one.
            close(state);
            return;
        }
        state.in_line = true;
        if cursor.peek(0) == state.quote && ends_fence(*state, cursor) {
            close(state);
        }
    }
    rest_of_line(cursor, start, Style::Literal);
}

/// Goes on over the marks of so many quotes, or stays where it is without them.
#[inline(never)]
fn pass_quotes(quotes: u32, cursor: &mut Cursor) -> bool {
    let mut length = cursor.count(&BLANKS);
    for _ in 0..quotes {
        if cursor.peek(length) != b'>' {
            return false;
        }
        length += 1;
        while cursor.peek(length) == b' ' {
            length += 1;
        }
    }
    cursor.pass(length);
    true
}

fn close(state: &mut State) {
    *state = State {
        depth: 0,
        ..state.closed()
    };
}

#[inline(never)]
fn ends_fence(state: State, cursor: &Cursor) -> bool {
    let (content, is_whole) = beginning(cursor);
    // Longer lines are no fence.
    is_whole
        && fence(content).is_some_and(|(mark, count, info)| {
            mark == state.quote && count >= state.count && info.is_empty()
        })
}

/// Goes on to the end of the line, and notes all of it.
#[inline(never)]
fn rest_of_line(cursor: &mut Cursor, start: usize, style: Style) {
    cursor.skip_line();
    cursor.note(start, style);
}

/// A title, from its mark or its middle.
fn title(state: &mut State, cursor: &mut Cursor) {
    rest_of_line(cursor, cursor.at(), Style::Keyword);
    let has_ended = cursor.is_at_line_break();
    state.open = if has_ended {
        Open::Nothing
    } else {
        Open::Title
    };
}

/// What follows in the line, up to [`LINE`] bytes, and whether the line ends
/// there.
#[inline(never)]
fn beginning<'a>(cursor: &Cursor<'a>) -> (&'a str, bool) {
    let rest = cursor.rest();
    let length = cursor.count_line();
    let is_whole = length <= LINE && (length < rest.len() || !cursor.is_cut());
    let content = &rest[..rest.floor_char_boundary(length.min(LINE))];
    (content, is_whole)
}

/// The mark of a fence, how often it is there, and what follows.
#[inline(never)]
fn fence(line: &str) -> Option<(u8, u32, &str)> {
    let mark = *line.as_bytes().first()?;
    let count = line.bytes().take_while(|byte| *byte == mark).count();
    // Three marks and another one in the line are code in a text.
    if !matches!(mark, b'`' | b'~') || count < 3 || mark == b'`' && line[count..].contains('`') {
        return None;
    }
    Some((mark, u32::try_from(count).ok()?, line[count..].trim()))
}

/// The beginning of a line that is no code. An item of a list begins like a line.
#[inline(never)]
fn block(state: &mut State, cursor: &mut Cursor) {
    let mut depth = 0;
    for _ in 0..LISTS {
        let start = cursor.at();
        let quoted = cursor.take(&QUOTED);
        depth += quoted.bytes().filter(|byte| *byte == b'>').count();
        let first = cursor.peek(0);
        if matches!(first, b'`' | b'~') && begins_fence(state, cursor) {
            state.depth = u32::try_from(depth).unwrap_or(u32::MAX);
            rest_of_line(cursor, start, Style::Literal);
            return;
        }
        if !quoted.is_empty() {
            note_quotes(cursor, start, quoted);
        }
        if first == b'#' && is_title(cursor) {
            title(state, cursor);
        }
        let can_begin = first.is_ascii_digit() || matches!(first, b'-' | b'*' | b'+' | b'_');
        if !can_begin || !rule_or_item(cursor) {
            return;
        }
    }
}

#[inline(never)]
fn begins_fence(state: &mut State, cursor: &Cursor) -> bool {
    let Some((mark, count, _)) = fence(beginning(cursor).0) else {
        return false;
    };
    state.open = Open::Fence;
    state.quote = mark;
    state.count = count;
    true
}

/// The marks in `quoted`, which begins at `start`.
#[inline(never)]
fn note_quotes(cursor: &mut Cursor, start: usize, quoted: &str) {
    let mut mark = start;
    for (at, byte) in (start..).zip(quoted.bytes()) {
        if byte == b' ' {
            if mark < at {
                cursor.note_range(mark..at, Style::Comment);
            }
            mark = at + 1;
        }
    }
    cursor.note(mark, Style::Comment);
}

/// Whether a mark is alone: what follows it is a blank or the end.
const fn is_end(next: u8) -> bool {
    matches!(next, 0 | b' ' | b'\t'..=b'\r')
}

#[inline(never)]
fn is_title(cursor: &Cursor) -> bool {
    const MARK: Set = Set::of(b"#");
    let level = cursor.count(&MARK);
    level <= 6 && is_end(cursor.peek(level))
}

/// A line between two parts, or the mark of an item in a list: whether it was one.
#[inline(never)]
fn rule_or_item(cursor: &mut Cursor) -> bool {
    let start = cursor.at();
    let (line, is_whole) = beginning(cursor);
    if is_whole && is_rule(line) {
        rest_of_line(cursor, start, Style::Comment);
    } else if let Some(length) = list_mark(line) {
        cursor.pass(length);
        cursor.note(start, Style::Keyword);
        return true;
    }
    false
}

/// A line between two parts: `---`, `***` or `___`, also with spaces.
#[inline(never)]
fn is_rule(line: &str) -> bool {
    let mut marks = line.bytes().filter(|byte| !is_end(*byte));
    let Some(mark @ (b'-' | b'*' | b'_')) = marks.next() else {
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
#[inline(never)]
fn list_mark(line: &str) -> Option<usize> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let mut rest = line.bytes().skip(digits);
    let mark = rest.next()?;
    let is_mark = match digits {
        0 => matches!(mark, b'-' | b'*' | b'+'),
        1..=9 => matches!(mark, b'.' | b')'),
        _ => false,
    };
    (is_mark && rest.next().is_none_or(is_end)).then_some(digits + 1)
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
    #[inline(never)]
    fn after(cursor: &Cursor) -> Self {
        let (at, rest) = (cursor.at(), cursor.rest());
        let length = cursor.count_line();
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

/// Whether code ends soon.
enum Near {
    /// After so many bytes.
    Ends(usize),
    /// Not in this line.
    Never,
    Unknown,
}

/// Where the code ends that begins at the place of `cursor`, after `count`
/// marks.
#[inline(never)]
fn near_end(cursor: &Cursor, count: usize) -> Near {
    let rest = cursor.rest().as_bytes();
    let mut marks = 0;
    for ahead in 0..NEAR {
        let byte = rest.get(ahead).copied().unwrap_or(b'\n');
        if byte == b'`' {
            marks += 1;
        } else if marks == count {
            return Near::Ends(ahead);
        } else if is_line_break(byte) {
            return Near::Never;
        } else {
            marks = 0;
        }
    }
    Near::Unknown
}

/// The text of a line: code, comments and the addresses of links.
#[inline(never)]
fn inline(state: &mut State, cursor: &mut Cursor) {
    const PLAIN: Set = Set::of(b"\\`<]").and(LINE_BREAK).not();
    let mut marks = None;
    while state.open == Open::Nothing {
        cursor.pass_all(&PLAIN);
        let byte = cursor.peek(0);
        if is_line_break(byte) || !cursor.has_room() {
            return;
        }
        if byte == b'`' {
            code(cursor, &mut marks);
        } else if byte == b'<' {
            angle(state, cursor);
        } else if byte == b']' {
            bracket(cursor);
        } else {
            // A backslash and what it escapes.
            cursor.skip(1 + usize::from(!is_line_break(cursor.peek(1))));
        }
    }
}

#[inline(never)]
fn code(cursor: &mut Cursor, marks: &mut Option<Marks>) {
    const MARK: Set = Set::of(b"`");
    let start = cursor.at();
    let count = cursor.take(&MARK).len();
    let length = match near_end(cursor, count) {
        Near::Ends(length) => length,
        Near::Never => return,
        Near::Unknown => {
            // Those of another line are of no use after a comment.
            marks.take_if(|marks| marks.end < start);
            let marks = marks.get_or_insert_with(|| Marks::after(cursor));
            let Some(end) = marks.end_of_code(cursor.at(), count) else {
                return;
            };
            end - cursor.at()
        }
    };
    cursor.pass(length);
    cursor.note(start, Style::Literal);
}

/// What `<` begins.
#[inline(never)]
fn angle(state: &mut State, cursor: &mut Cursor) {
    const ADDRESS: Set = Set::of(b"<> ").and(LINE_BREAK).not();
    let start = cursor.at();
    if cursor.peek(1) == b'!' && cursor.peek(2) == b'-' && cursor.peek(3) == b'-' {
        cursor.pass(4);
        state.open = Open::Comment;
        comment(state, cursor);
        cursor.note(start, Style::Comment);
        return;
    }
    cursor.pass(1);
    let length = cursor.count(&ADDRESS);
    // What follows another `<` can be code or a link.
    if cursor.peek(length) == b'>' && is_address(&cursor.rest()[..length]) {
        cursor.pass(length + 1);
        cursor.note(start, Style::Type);
    }
}

#[inline(never)]
fn is_address(text: &str) -> bool {
    text.starts_with("mailto:") || text.as_bytes().windows(3).any(|part| part == b"://")
}

/// A comment, from after its first mark. It can go on over several lines.
#[inline(never)]
fn comment(state: &mut State, cursor: &mut Cursor) {
    const INSIDE: Set = Set::of(b"-").not();
    loop {
        cursor.pass_all(&INSIDE);
        if cursor.must_stop(3) {
            return;
        }
        if cursor.peek(1) == b'-' && cursor.peek(2) == b'>' {
            cursor.pass(3);
            *state = state.closed();
            return;
        }
        cursor.pass(1);
    }
}

/// What `]` ends: with an address after it, it is a link.
#[inline(never)]
fn bracket(cursor: &mut Cursor) {
    if cursor.peek(1) != b'(' {
        cursor.pass(1);
        return;
    }
    cursor.pass(2);
    let start = cursor.at();
    skip_address(cursor);
    cursor.note(start, Style::Type);
}

/// Goes on to the bracket that ends the address of a link, or to the end of the
/// line.
fn skip_address(cursor: &mut Cursor) {
    const ADDRESS: Set = Set::of(b"()").and(LINE_BREAK).not();
    let mut depth = 0_usize;
    loop {
        cursor.pass_all(&ADDRESS);
        match cursor.peek(0) {
            b'(' => depth += 1,
            b')' if depth > 0 => depth -= 1,
            _ => return,
        }
        cursor.pass(1);
    }
}
