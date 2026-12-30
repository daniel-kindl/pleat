//! Finds where a document can be cut into parts (`docs/abi/v1.md`, section 11.15).
//!
//! Where the lines alone do not show it, the parser says where the blocks are. A cut
//! lies at the beginning of a line where a block, an item or a row of a table begins, or
//! inside a block of code or HTML. The parts then show the same as the whole. Only a
//! paragraph of more than [`LONG_WORDS`] bytes gets cuts that can be seen.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use pleat_plugin_sdk::{Part, PartPlace};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

use crate::names;
use crate::scan::{self, Place};
use crate::state::{HTML, HTML_ENDS, Leaf, Level, MOST_LEVELS, State, Within};
use crate::tree::extensions;

/// How much of the document is read at first, and at most at once.
const FIRST_READ: usize = 16 * 1024;
const MOST_READ: usize = 64 * 1024;

/// How much of the document the parser reads for one answer, about: a call has only some
/// fuel. To look at the lines alone costs only a part of that.
const MOST_PARSED: usize = 64 * 1024;
const LINES_COST: usize = 32;
/// The most parts of an answer, and about the most bytes that their names take.
const MOST_PARTS: usize = 1_024;
const MOST_NAMES: usize = 400_000;

/// A paragraph with more bytes is cut, and so is a table whose first line has more. An
/// item stays whole up to this length.
const LONG_WORDS: usize = 4_096;

/// How much after a cut says at most that it is right: two lines, as the second one
/// makes a table of the first.
const LOOK_AHEAD: usize = 8 * 1024;

/// A part of code or HTML without any place to cut it ends here.
const LONG_PART: usize = 32 * 1024;

/// A piece of the document.
pub struct Chunk {
    pub text: String,
    /// How long the whole document is.
    pub length: usize,
}

/// How long a part should be at most, and where Pleat has parts already.
pub struct Wish<'a> {
    pub bytes: usize,
    pub lines: usize,
    pub ends: &'a [PartPlace],
}

/// The parts from `start` on, where `state` goes on. `read` gives the text from a place
/// with at most so many bytes, or an error, which this returns.
pub fn find<E>(
    mut read: impl FnMut(usize, usize) -> Result<Chunk, E>,
    start: usize,
    state: State,
    wish: &Wish,
) -> Result<Vec<Part>, E> {
    let ends = wish.ends.iter();
    let mut answer = Answer {
        parts: Vec::new(),
        ends: ends.map(|end| (end.offset, end.state.as_deref())).collect(),
        at: start,
        state,
        names: 0,
        read: 0,
        is_done: false,
    };
    let mut size = FIRST_READ;
    // The lines before this place did not say enough.
    let mut parsed = None;
    while !answer.is_done {
        let at = answer.at;
        // Something of the document is before each part but the first ones, and then a
        // place between two blocks always has the same state.
        let is_closed = answer.state == between();
        if is_closed && parsed != Some(at) {
            let chunk = read(at, MOST_READ)?;
            answer.read += chunk.text.len() / LINES_COST;
            answer.scan(&chunk, wish);
        } else {
            let chunk = read(at, size)?;
            answer.read += chunk.text.len();
            answer.parse(&chunk, wish, size >= MOST_READ);
            if answer.at == at {
                size = MOST_READ;
                parsed = Some(at);
                continue;
            }
        }
        size = FIRST_READ;
        parsed = (answer.at == at).then_some(at);
    }
    Ok(answer.parts)
}

/// Between two blocks of the document itself.
const fn between() -> State {
    State {
        levels: Vec::new(),
        leaf: Leaf::Closed { is_after: true },
        within: Within::Nothing,
    }
}

/// The parts that are found so far.
struct Answer<'a> {
    parts: Vec<Part>,
    /// The places that Pleat has, with their states.
    ends: HashMap<u64, Option<&'a str>>,
    /// Where the next part begins, and what goes on there.
    at: usize,
    state: State,
    /// About how many bytes the names take.
    names: usize,
    /// How many bytes the parser read.
    read: usize,
    is_done: bool,
}

impl Answer<'_> {
    fn is_known(&self, offset: usize, state: &State) -> bool {
        let known = self.ends.get(&(offset as u64));
        known.is_some_and(|known| *known == state.text().as_deref())
    }

    /// Adds the part `text`. `seen` bytes say that it is right. Without a state
    /// `after` it, the document ends there.
    fn push(&mut self, text: &str, seen: usize, after: Option<State>) {
        let (defines, uses) = names::of_part(text, &self.state);
        if !(defines.is_empty() && uses.is_empty()) || text.contains('[') {
            self.read += text.len();
        }
        // A control character takes six bytes in JSON.
        let controls = |text: &str| text.chars().filter(|c| c.is_control()).count();
        let long = |text: &String| 8 + text.len() + 5 * controls(text);
        let pairs = defines.iter().flat_map(|(name, value)| [name, value]);
        self.names += pairs.chain(&uses).map(long).sum::<usize>();
        self.parts.push(Part {
            length: text.len() as u64,
            seen: seen as u64,
            state: after.as_ref().and_then(State::text),
            defines,
            uses,
        });
        self.at += text.len();
        let Some(state) = after else {
            self.is_done = true;
            return;
        };
        self.is_done = self.parts.len() == MOST_PARTS
            || self.names > MOST_NAMES
            || self.read >= MOST_PARSED
            || self.is_known(self.at, &state);
        self.state = state;
    }

    /// Takes the parts between places that the lines alone show.
    fn scan(&mut self, chunk: &Chunk, wish: &Wish) {
        let text = &chunk.text;
        let lines = lines(text);
        let is_end = self.at + text.len() >= chunk.length;
        let mut places = scan::places(text, &lines);
        places.retain(|place| seen(text, &lines, place.line, is_end).is_some());
        let (start, mut from, mut line) = (self.at, 0, 0);
        while !self.is_done {
            let near = |place: &Place, times: usize| {
                let bytes = (times * wish.bytes).min(LONG_WORDS);
                place.offset - from <= bytes && place.line - line <= times * wish.lines
            };
            let next = places.partition_point(|place| place.offset <= from);
            let next = &places[next..];
            let two = &next[..next.partition_point(|place| near(place, 2))];
            let known = |place: &&Place| self.is_known(start + place.offset, &between());
            let last = next[..next.partition_point(|place| near(place, 1))].last();
            let Some(place) = two.iter().find(known).or(last).or(two.first()).copied() else {
                return;
            };
            let Some(seen) = seen(text, &lines, place.line, is_end) else {
                return;
            };
            let part = &text[from..place.offset];
            self.push(part, seen - from, Some(between()));
            (from, line) = (place.offset, place.line);
        }
    }

    /// Takes the parts that the parser shows. With `is_most`, no larger piece can be
    /// read.
    fn parse(&mut self, chunk: &Chunk, wish: &Wish, is_most: bool) {
        let is_end = self.at + chunk.text.len() >= chunk.length;
        let scan = Scan::of(&chunk.text, &self.state, is_end);
        let (start, mut from) = (self.at, scan.begin);
        while !self.is_done {
            let is_right = |cut: &Cut| self.is_known(start + cut.offset - scan.begin, &cut.state);
            match scan.next(from, wish, is_right, is_most) {
                Next::More => return,
                Next::End => {
                    let rest = &scan.text[from..];
                    self.push(rest, rest.len() + 1, None);
                }
                Next::Cut(cut) => {
                    let part = &scan.text[from..cut.offset];
                    self.push(part, cut.seen - from, Some(cut.state));
                    from = cut.offset;
                    if cut.is_visible {
                        // What is after it is read as a text that begins there.
                        return;
                    }
                }
            }
        }
    }
}

/// Where the lines of a text begin. After a last line with an end, its end is one too.
fn lines(text: &str) -> Vec<usize> {
    let ends = text.bytes().enumerate().filter(|(_, byte)| *byte == b'\n');
    let begin = std::iter::once(0);
    begin.chain(ends.map(|(end, _)| end + 1)).collect()
}

/// How far the text says that a cut at the beginning of a line is right.
fn seen(text: &str, lines: &[usize], line: usize, is_end: bool) -> Option<usize> {
    let limit = lines[line] + LOOK_AHEAD;
    match lines.get(line + 2) {
        Some(end) => Some((*end).min(limit)),
        None if limit <= text.len() => Some(limit),
        None => is_end.then_some(text.len() + 1),
    }
}

/// A place where the document can be cut.
#[derive(Clone, Debug)]
struct Cut {
    offset: usize,
    /// The number of its line.
    line: usize,
    /// In how many items it lies.
    depth: usize,
    state: State,
    /// The text up to here says that the place is right.
    seen: usize,
    is_visible: bool,
}

enum Next {
    Cut(Cut),
    /// The rest of the document is one part.
    End,
    /// It takes more text to say it.
    More,
}

/// What is open where the parser is.
enum Open {
    Quote {
        start: usize,
        is_after: bool,
    },
    /// With the number of its next item, or 0 without numbers.
    List {
        next: u64,
        is_new: bool,
    },
    Item {
        start: usize,
        mark: u8,
        /// None if it is not known, as with a tab.
        width: Option<usize>,
        next: u64,
    },
}

/// The places in a piece of the document.
struct Scan {
    /// The piece behind the lines that open what goes on.
    text: String,
    /// Where the piece itself begins.
    begin: usize,
    is_end: bool,
    /// Where each line begins, and maybe the end of the text.
    lines: Vec<usize>,
    /// Those that cannot be seen, in their order.
    cuts: Vec<Cut>,
    /// The first one that can.
    visible: Option<Cut>,
    literals: Vec<Literal>,
    /// A block of the document is before the piece.
    is_after: bool,
}

/// A block of code or HTML.
struct Literal {
    range: Range<usize>,
    levels: Vec<Level>,
    leaf: Leaf,
    /// Its lines that a part can end in.
    lines: Vec<LiteralLine>,
}

struct LiteralLine {
    start: usize,
    /// What it has behind the marks and spaces of what it lies in, without its end.
    own: Range<usize>,
    /// Behind what ends the block, if that is on this line.
    end: Option<usize>,
}

impl Literal {
    /// Where a part ends that begins at `from` and has no other cut, and what the next one
    /// begins in. `most` is at most [`LONG_PART`] after `from`.
    fn cut(&self, text: &str, from: usize, most: usize) -> Option<(usize, Within)> {
        let last = self.lines.partition_point(|line| line.start < most);
        self.lines[..last].iter().rev().find_map(|line| {
            let is_blank = text[line.own.clone()].trim_ascii().is_empty();
            if is_blank && line.own.len() <= LONG_PART && line.start > from {
                return Some((line.start, Within::Nothing));
            }
            // From the beginning of the line, or from the last cut in it: so the place does
            // not depend on where other parts begin.
            let begin = line.own.start.max(from);
            let last = line.own.end.saturating_sub(1);
            let places = [begin + LONG_PART, most, last].into_iter();
            let is_inside = |place: &usize| begin < *place && *place < line.own.end;
            let most = places
                .map(|place| text.floor_char_boundary(place))
                .find(is_inside)?;
            let place = self.place(text, begin, most);
            if line.end.is_some_and(|end| end <= place) {
                return Some((place, Within::End));
            }
            if let Leaf::Fence { mark, count, .. } = self.leaf {
                if line.end.is_some() {
                    // Nothing of the line that ends the block is code.
                    return None;
                }
                // The beginning of a line would end the block if it has only marks.
                let bytes = &text.as_bytes()[begin..place];
                let spaces = bytes.iter().take(3).take_while(|b| **b == b' ').count();
                let marks = bytes[spaces..].trim_ascii_end();
                let is_end = marks.len() >= count && marks.iter().all(|b| *b == mark);
                if from <= line.own.start && is_end {
                    return Some((begin + spaces + count - 1, Within::Line));
                }
            }
            Some((place, Within::Line))
        })
    }

    /// The place after the last space between `begin` and `most`, or `most`.
    fn place(&self, text: &str, begin: usize, most: usize) -> usize {
        let bytes = text.as_bytes();
        let inside = &bytes[begin + 1..most];
        let space = inside.iter().rposition(|byte| matches!(byte, b' ' | b'\t'));
        // Not between the spaces at its beginning: a part with these alone shows no code.
        let has_text = |space: &usize| !bytes[begin..begin + space + 2].trim_ascii().is_empty();
        if let Some(space) = space.filter(has_text) {
            return begin + space + 2;
        }
        if !matches!(self.leaf, Leaf::Html(_)) {
            return most;
        }
        let is_cut = |end: &str, before: usize| {
            let start = most - before;
            let own = bytes
                .get(start..start + end.len())
                .filter(|_| start > begin);
            own.is_some_and(|own| own.eq_ignore_ascii_case(end.as_bytes()))
        };
        let mut ends = HTML_ENDS.iter();
        let before = ends.find_map(|end| (1..end.len()).find(|before| is_cut(end, *before)));
        most - before.unwrap_or(0)
    }
}

impl Scan {
    fn of(piece: &str, state: &State, is_end: bool) -> Self {
        let opening = state.opening();
        let begin = opening.len();
        let text = opening + piece;
        let mut scan = Self {
            begin,
            is_end,
            lines: lines(&text),
            cuts: Vec::new(),
            visible: None,
            literals: Vec::new(),
            is_after: false,
            text: String::new(),
        };
        let mut reader = Reader::new(&text, &scan, state);
        let is_after = reader.is_after;
        let parser = Parser::new_ext(&text, extensions());
        let definitions = parser.reference_definitions().iter();
        let definitions: Vec<_> = definitions.map(|(_, link)| link.span.clone()).collect();
        for (event, range) in parser.into_offset_iter() {
            reader.event(&event, &range);
        }
        for definition in definitions {
            reader.definition(&definition);
        }
        let (mut cuts, visible) = (reader.cuts, reader.visible);
        cuts.sort_by_key(|cut| cut.offset);
        cuts.dedup_by_key(|cut| cut.offset);
        (scan.literals, scan.is_after) = (reader.literals, is_after);
        (scan.cuts, scan.visible, scan.text) = (cuts, visible, text);
        scan
    }

    fn line(&self, offset: usize) -> usize {
        self.lines.partition_point(|line| *line <= offset) - 1
    }

    /// Where the part ends that begins at `from`. `is_right` says whether Pleat has a
    /// part at a cut. With `is_most`, no larger piece can be read.
    fn next(
        &self,
        from: usize,
        wish: &Wish,
        is_right: impl Fn(&Cut) -> bool,
        is_most: bool,
    ) -> Next {
        let line = self.line(from);
        let is_near = |offset: usize, own: usize, times: usize| {
            offset - from <= times * wish.bytes && own - line <= times * wish.lines
        };
        let window = LONG_WORDS.max(2 * wish.bytes);
        if !self.is_end && from + window > self.text.len() && !(is_most && from == self.begin) {
            return Next::More;
        }
        let most = self.visible.as_ref().map_or(usize::MAX, |cut| cut.offset);
        let first = self.cuts.partition_point(|cut| cut.offset <= from);
        let last = self.cuts.partition_point(|cut| cut.offset < most);
        let cuts = &self.cuts[first..last.max(first)];
        let near = cuts.partition_point(|cut| is_near(cut.offset, cut.line, 2));
        if let Some(known) = cuts[..near].iter().find(|cut| is_right(cut)) {
            return Next::Cut(known.clone());
        }
        let length = self.text.len();
        let last_line = self.lines.len() - 1;
        let ends_here = self.is_end && self.visible.is_none();
        if ends_here && is_near(length, last_line, 1) {
            return Next::End;
        }
        let near = &cuts[..cuts.partition_point(|cut| is_near(cut.offset, cut.line, 1))];
        // The last one that lies in the fewest items.
        let best = near.iter().rev().min_by_key(|cut| cut.depth);
        if let Some(best) = best.filter(|cut| cut.depth == 0) {
            return Next::Cut(best.clone());
        }
        // An item that is not long stays whole.
        let whole = cuts.partition_point(|cut| cut.offset - from <= LONG_WORDS);
        if let Some(whole) = cuts[..whole].iter().find(|cut| cut.depth == 0) {
            return Next::Cut(whole.clone());
        }
        if ends_here && length - from <= LONG_WORDS {
            return Next::End;
        }
        match best.or_else(|| cuts.first()).or(self.visible.as_ref()) {
            Some(cut) if cut.offset - from <= LONG_PART => Next::Cut(cut.clone()),
            None if ends_here && length - from <= LONG_PART => Next::End,
            None if !(self.is_end || is_most && from == self.begin) => Next::More,
            _ => Next::Cut(self.forced(from)),
        }
    }

    /// A cut that can be seen, about [`LONG_PART`] bytes after `from`.
    fn forced(&self, from: usize) -> Cut {
        let seen = self.text.len() + usize::from(self.is_end);
        let most = self.text.floor_char_boundary(from + LONG_PART);
        let mut literals = self.literals.iter();
        let literal = literals.find(|own| own.range.start < most && most <= own.range.end);
        let place = literal.and_then(|own| Some((own, own.cut(&self.text, from, most)?)));
        let Some((literal, (offset, within))) = place else {
            let mut cut = inside(&self.text, from, LONG_PART, Vec::new(), seen);
            let mut lines = self.text[from..cut.offset].rsplit('\n');
            // After an empty line no paragraph goes on.
            if lines.next() == Some("") && lines.next().is_some_and(|l| l.trim_ascii().is_empty()) {
                let is_after = self.is_after || !self.text[..cut.offset].trim_ascii().is_empty();
                cut.state.leaf = Leaf::Closed { is_after };
            }
            return cut;
        };
        Cut {
            offset,
            line: 0,
            depth: 0,
            state: State {
                levels: literal.levels.clone(),
                leaf: literal.leaf,
                within,
            },
            seen: seen.max(offset),
            is_visible: true,
        }
    }
}

/// A cut after the last space of the `most` bytes after `from`, or after its last
/// character.
fn inside(text: &str, from: usize, most: usize, levels: Vec<Level>, seen: usize) -> Cut {
    let end = text.floor_char_boundary(from + most);
    // An end of a line with two characters stays whole.
    let is_end_cut = text.as_bytes()[..end].ends_with(b"\r") && text[end..].starts_with('\n');
    let end = end - usize::from(is_end_cut);
    let bytes = &text.as_bytes()[from + 1..end];
    let space = bytes
        .iter()
        .rposition(|byte| matches!(byte, b' ' | b'\t' | b'\n'));
    let offset = space.map_or(end, |space| from + space + 2);
    let is_line = text.as_bytes()[offset - 1] == b'\n';
    Cut {
        offset,
        line: 0,
        depth: 0,
        state: State {
            levels,
            leaf: Leaf::Words { is_line },
            within: Within::Nothing,
        },
        seen: seen.max(offset),
        is_visible: true,
    }
}

/// Follows the events of the parser and notes the cuts.
struct Reader<'a> {
    text: &'a str,
    begin: usize,
    is_end: bool,
    lines: &'a [usize],
    /// The levels that the lines before the piece open.
    opening: VecDeque<Level>,
    leaf: Leaf,
    open: Vec<Open>,
    /// A block of the document itself is before this place.
    is_after: bool,
    /// Where the last block without others in it ended.
    end: usize,
    /// The text of an item without a paragraph: where it begins.
    words: Option<usize>,
    /// The paragraph that goes on ends here.
    paragraph: usize,
    /// The columns of the table that goes on.
    columns: usize,
    /// The blocks of the document itself, each with whether one is before it.
    blocks: Vec<(usize, usize, bool)>,
    cuts: Vec<Cut>,
    visible: Option<Cut>,
    literals: Vec<Literal>,
}

/// The column after the space or tab at `at`, if there is one.
fn after_blank(bytes: &[u8], at: usize, column: usize) -> Option<usize> {
    match bytes.get(at) {
        Some(b' ') => Some(column + 1),
        Some(b'\t') => Some(column / 4 * 4 + 4),
        _ => None,
    }
}

const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

impl<'a> Reader<'a> {
    fn new(text: &'a str, scan: &'a Scan, state: &State) -> Self {
        let is_after = state.leaf != Leaf::Closed { is_after: false } || !state.levels.is_empty();
        Self {
            text,
            begin: scan.begin,
            is_end: scan.is_end,
            lines: &scan.lines,
            opening: state.levels.iter().cloned().collect(),
            leaf: state.leaf,
            open: Vec::new(),
            is_after,
            end: 0,
            words: None,
            paragraph: 0,
            columns: 0,
            blocks: Vec::new(),
            cuts: Vec::new(),
            visible: None,
            literals: Vec::new(),
        }
    }

    fn line(&self, offset: usize) -> usize {
        self.lines.partition_point(|line| *line <= offset) - 1
    }

    fn line_text(&self, line: usize) -> &'a str {
        let end = self.lines.get(line + 1).copied();
        &self.text[self.lines[line]..end.unwrap_or(self.text.len())]
    }

    /// What goes on inside of all that is open, unless that cannot be written.
    fn levels(&self) -> Option<Vec<Level>> {
        let mut levels = Vec::new();
        for open in &self.open {
            match open {
                Open::Quote { .. } => levels.push(Level::Quote),
                Open::List { .. } => {}
                Open::Item {
                    mark, width, next, ..
                } => levels.push(Level::Item {
                    mark: *mark,
                    width: (*width)?,
                    next: *next,
                }),
            }
        }
        (levels.len() <= MOST_LEVELS).then_some(levels)
    }

    /// Where the text of the line at `start` begins that belongs to what is inside all
    /// that is open, if the line has the marks and spaces for it.
    fn inside(&self, start: usize) -> Option<usize> {
        let bytes = self.text.as_bytes();
        let mut at = start;
        for open in &self.open {
            match open {
                Open::Quote { start: own, .. } => {
                    let spaces = bytes[at..].iter().take(3).take_while(|b| **b == b' ');
                    at += spaces.count();
                    if *own >= start || bytes.get(at) != Some(&b'>') {
                        return None;
                    }
                    at += 1;
                    match bytes.get(at) {
                        Some(b' ') => at += 1,
                        // It can be a part of the space only.
                        Some(b'\t') => return None,
                        _ => {}
                    }
                }
                Open::List { .. } => {}
                Open::Item {
                    start: own, width, ..
                } => {
                    let end = at + (*width)?;
                    let spaces = bytes.get(at..end)?;
                    if *own >= start || spaces.iter().any(|byte| *byte != b' ') {
                        return None;
                    }
                    at = end;
                }
            }
        }
        Some(at)
    }

    /// Where the text of a line begins behind the marks and spaces of all that is open, with
    /// its column and the one that this text should have. Unlike [`inside`](Self::inside),
    /// it takes tabs, and lines that have not all of these spaces.
    fn content(&self, start: usize, end: usize) -> (usize, usize, usize) {
        let bytes = &self.text.as_bytes()[..end];
        let blank = |at: usize, column: usize| after_blank(bytes, at, column);
        let (mut at, mut column, mut inside) = (start, 0, 0);
        for open in &self.open {
            match open {
                Open::Quote { .. } => {
                    while let Some(next) = blank(at, column) {
                        (at, column) = (at + 1, next);
                    }
                    if bytes.get(at) == Some(&b'>') {
                        (at, column) = (at + 1, column + 1);
                    }
                    // One space belongs to its mark.
                    inside = column + usize::from(blank(at, column).is_some());
                }
                Open::Item {
                    start: own, width, ..
                } => {
                    inside += width.unwrap_or_default();
                    if *own >= start {
                        // It begins on this line, so its mark is before its text.
                        while at < end && column < inside {
                            (at, column) = (at + 1, blank(at, column).unwrap_or(column + 1));
                        }
                    }
                }
                Open::List { .. } => {}
            }
        }
        while let Some(next) = blank(at, column).filter(|_| column < inside) {
            (at, column) = (at + 1, next);
        }
        (at, column, inside)
    }

    /// Where the first character of a line is that is not blank, behind the marks and spaces
    /// of all that is open, and how far it is from there.
    fn indent(&self, start: usize, end: usize) -> (usize, usize) {
        let (mut at, mut column, inside) = self.content(start, end);
        while let Some(next) = after_blank(&self.text.as_bytes()[..end], at, column) {
            (at, column) = (at + 1, next);
        }
        (at, column.saturating_sub(inside))
    }

    fn cut(&mut self, line: usize, levels: Vec<Level>, leaf: Leaf) {
        let offset = self.lines[line];
        if offset <= self.begin || offset >= self.text.len() {
            return;
        }
        if let Some(seen) = seen(self.text, self.lines, line, self.is_end) {
            let items = levels.iter().filter(|l| matches!(l, Level::Item { .. }));
            self.cuts.push(Cut {
                offset,
                line,
                depth: items.count(),
                state: State {
                    levels,
                    leaf,
                    within: Within::Nothing,
                },
                seen,
                is_visible: false,
            });
        }
    }

    /// The cut before what begins at `start`, if only marks are before it on its line.
    fn cut_before(&mut self, start: usize, leaf: Leaf) {
        let line = self.line(start);
        let is_first = |begin: usize| {
            let text = self.text.get(begin..start);
            text.is_some_and(|text| text.bytes().all(|byte| byte == b' '))
        };
        if self.inside(self.lines[line]).is_some_and(is_first)
            && let Some(levels) = self.levels()
        {
            self.cut(line, levels, leaf);
        }
    }

    /// A block begins at `range`.
    fn block(&mut self, range: &Range<usize>) {
        self.words = None;
        let is_after = match self.open.last() {
            None => self.is_after,
            Some(Open::Quote { is_after, .. }) => *is_after,
            Some(_) => false,
        };
        if self.open.is_empty() {
            self.blocks.push((range.start, range.end, is_after));
        }
        let line = self.line(range.start);
        // A definition has no event. The next line can belong to its title.
        let gap = self
            .text
            .get(self.end..self.lines[line])
            .unwrap_or_default();
        let is_empty = |text: &str| text.bytes().all(|byte| is_blank(byte) || byte == b'>');
        if is_empty(gap) || line > 0 && is_empty(self.line_text(line - 1)) {
            self.cut_before(range.start, Leaf::Closed { is_after });
        }
    }

    /// The view shows something in the block that is open.
    fn shown(&mut self) {
        match self.open.last_mut() {
            None => self.is_after = true,
            Some(Open::Quote { is_after, .. }) => *is_after = true,
            Some(_) => {}
        }
    }

    /// A paragraph goes from `start` to `end`.
    fn paragraph(&mut self, start: usize, end: usize) {
        let start = start.max(self.begin);
        self.paragraph = self.paragraph.max(end);
        if self.visible.is_none() && end > start + LONG_WORDS {
            let levels = self.levels().unwrap_or_default();
            let seen = start + LONG_WORDS + 1;
            self.visible = Some(inside(self.text, start, LONG_WORDS, levels, seen));
        }
    }

    /// The width of the item at `start`, and the character of its mark.
    fn mark(&self, start: usize) -> (u8, Option<usize>) {
        let bytes = &self.text.as_bytes()[start..];
        let count =
            |from: usize, is: fn(&u8) -> bool| bytes[from..].iter().take_while(|b| is(b)).count();
        let before = count(0, |byte| *byte == b' ');
        let digits = count(before, u8::is_ascii_digit);
        let end = before + digits + 1;
        let mark = bytes.get(end - 1).copied().unwrap_or(b'-');
        let is_mark = matches!(mark, b'-' | b'+' | b'*' | b'.' | b')');
        if !is_mark || end > bytes.len() {
            // A tab is before it.
            return (b'-', None);
        }
        let after = count(end, |byte| *byte == b' ');
        let width = match bytes.get(end + after) {
            Some(b'\t') => None,
            None | Some(b'\r' | b'\n') => Some(end + 1),
            Some(_) if after > 4 => Some(end + 1),
            Some(_) => Some(end + after),
        };
        (mark, width)
    }

    fn event(&mut self, event: &Event, range: &Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.ended(*tag, range),
            Event::Rule => {
                self.block(range);
                self.shown();
                self.end = range.end;
            }
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.inline(range);
                if !text.is_empty() {
                    self.shown();
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                self.inline(range);
                self.shown();
            }
            _ => {}
        }
    }

    /// Something of a paragraph, which has no event of its own in some items.
    fn inline(&mut self, range: &Range<usize>) {
        if range.start >= self.paragraph && matches!(self.open.last(), Some(Open::Item { .. })) {
            let start = *self.words.get_or_insert(range.start);
            let known = self.paragraph;
            self.paragraph(start, range.end);
            self.paragraph = known;
        }
    }

    fn start(&mut self, tag: &Tag, range: &Range<usize>) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } => {
                self.block(range);
                self.paragraph(range.start, range.end);
            }
            Tag::BlockQuote(_) => {
                self.block(range);
                self.shown();
                let mut is_after = false;
                if self.opening.pop_front().is_some() {
                    is_after = !self.opening.is_empty() || self.leaf != Leaf::Closed { is_after };
                }
                self.open.push(Open::Quote {
                    start: range.start,
                    is_after,
                });
            }
            Tag::List(first) => {
                self.block(range);
                self.shown();
                let mut next = first.unwrap_or(0);
                if let Leaf::List(own) = self.leaf
                    && self.opening.is_empty()
                {
                    // The number that the source has here may be another one.
                    next = first.map_or(0, |_| own);
                    self.leaf = Leaf::Closed { is_after: true };
                }
                self.open.push(Open::List { next, is_new: true });
            }
            Tag::Item => self.item(range),
            Tag::CodeBlock(kind) => {
                self.block(range);
                self.shown();
                self.code(matches!(kind, CodeBlockKind::Fenced(_)), range);
            }
            Tag::HtmlBlock => {
                self.block(range);
                self.shown();
                let kind = html(&self.text[range.start..]);
                self.literal(range, Leaf::Html(kind));
            }
            Tag::Table(columns) => {
                self.block(range);
                self.shown();
                self.columns = columns.len();
                let line = self.line(range.start);
                if self.line_text(line).len() > LONG_WORDS {
                    // Only a longer look than a cut allows says that it is one.
                    self.paragraph(range.start, range.end);
                }
                self.paragraph = range.end;
            }
            Tag::TableRow => self.cut_before(range.start, Leaf::Table(self.columns)),
            Tag::Image { dest_url, .. } => {
                self.inline(range);
                if !dest_url.is_empty() {
                    self.shown();
                }
            }
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } => {
                self.inline(range);
            }
            _ => {}
        }
    }

    fn item(&mut self, range: &Range<usize>) {
        self.words = None;
        let opened = self.opening.pop_front();
        let Some(Open::List { next, is_new }) = self.open.last_mut() else {
            return;
        };
        if let Some(Level::Item { next: own, .. }) = opened {
            *next = own;
            *is_new = false;
            let next = *next;
            let (mark, width) = self.mark(range.start);
            self.open.push(Open::Item {
                start: range.start,
                mark,
                width,
                next,
            });
            return;
        }
        let (number, was_new) = (*next, std::mem::replace(is_new, false));
        let (mark, width) = self.mark(range.start);
        if !was_new {
            self.cut_before(range.start, Leaf::List(number));
        }
        let is_number = matches!(mark, b'.' | b')');
        let after = if is_number {
            number.saturating_add(1)
        } else {
            0
        };
        if let Some(Open::List { next, .. }) = self.open.last_mut() {
            *next = after;
        }
        self.open.push(Open::Item {
            start: range.start,
            mark,
            width,
            next: after,
        });
    }

    fn ended(&mut self, tag: TagEnd, range: &Range<usize>) {
        match tag {
            // It can end after a definition, which has no event.
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => {
                self.open.pop();
                self.words = None;
                return;
            }
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::Table => {}
            _ => return,
        }
        self.end = self.end.max(range.end);
    }

    fn code(&mut self, is_fenced: bool, range: &Range<usize>) {
        if !is_fenced {
            return self.literal(range, Leaf::Code);
        }
        let bytes = self.text.as_bytes();
        self.paragraph = self.paragraph.max(range.end);
        let Some(mark) = bytes.get(range.start).copied() else {
            return;
        };
        let count = bytes[range.start..].iter().take_while(|b| **b == mark);
        let line = self.lines[self.line(range.start)];
        let indent = match self.inside(line) {
            Some(begin) => range.start.saturating_sub(begin),
            None => self.indent(line, range.start).1.min(3),
        };
        let leaf = Leaf::Fence {
            mark,
            count: count.count(),
            indent,
        };
        self.literal(range, leaf);
    }

    /// Notes a block of code or HTML and the cuts in it. A part of it begins with a line
    /// that is not empty, so that it shows each of its lines.
    fn literal(&mut self, range: &Range<usize>, leaf: Leaf) {
        // Its lines are no words of an item.
        self.paragraph = self.paragraph.max(range.end);
        let Some(levels) = self.levels() else {
            return;
        };
        let first = self.line(range.start);
        // The first line of HTML shows something, but the one of a fence does not.
        let mut line = first + usize::from(matches!(leaf, Leaf::Fence { .. }));
        let is_open = range.start < self.begin;
        let mut has_text = is_open || matches!(leaf, Leaf::Html(_));
        let mut was_empty = false;
        let mut lines = Vec::new();
        while let Some(start) = self.lines.get(line).copied().filter(|l| *l < range.end) {
            let text = self.line_text(line);
            let own = if line == first {
                Some(range.start)
            } else {
                self.inside(start)
            };
            let content = own.map_or("", |own| {
                &self.text[own.min(start + text.len())..start + text.len()]
            });
            let line_text = text.strip_suffix('\n').unwrap_or(text);
            let end = start + line_text.strip_suffix('\r').unwrap_or(line_text).len();
            let begin = own.unwrap_or_else(|| self.content(start, end).0);
            let own_text = begin.min(end)..end;
            lines.push(LiteralLine {
                start,
                end: self.literal_end(leaf, start, &own_text),
                own: own_text,
            });
            let content = content.trim_ascii();
            let is_empty = text.bytes().all(|byte| is_blank(byte) || byte == b'>');
            let is_place = own.is_some() && !content.is_empty() && has_text && line > first;
            let is_cut = is_place
                && match leaf {
                    // Empty lines at the end of indented code do not belong to it.
                    Leaf::Code => !was_empty,
                    Leaf::Fence { mark, count, .. } => {
                        content.len() < count || content.bytes().any(|byte| byte != mark)
                    }
                    _ => true,
                };
            if is_cut {
                self.cut(line, levels.clone(), leaf);
            }
            has_text |= !is_empty;
            was_empty = is_empty;
            line += 1;
        }
        self.literals.push(Literal {
            range: range.clone(),
            levels,
            leaf,
            lines,
        });
    }

    /// Behind what ends the block of code or HTML, if that is in the text `own` of the line
    /// at `start`.
    fn literal_end(&self, leaf: Leaf, start: usize, own: &Range<usize>) -> Option<usize> {
        let text = &self.text[own.clone()];
        match leaf {
            Leaf::Html(kind) => {
                let end = HTML_ENDS.get(kind)?;
                Some(own.start + text.find(end)? + end.len())
            }
            Leaf::Fence { mark, count, .. } => {
                let (at, indent) = self.indent(start, own.end);
                let marks = self.text.as_bytes()[at..own.end]
                    .iter()
                    .take_while(|byte| **byte == mark);
                let marks = marks.count();
                let is_whole = own.end < self.text.len() || self.is_end || start < self.begin;
                let rest = self.text[at + marks..own.end].bytes().all(|b| b == b' ');
                (indent < 4 && marks >= count && rest && is_whole).then_some(at + count)
            }
            _ => None,
        }
    }

    /// The cut after a definition of the document itself, if the next line begins with
    /// a bracket: then it is no title of it.
    fn definition(&mut self, range: &Range<usize>) {
        let bytes = self.text.as_bytes();
        let rest = bytes.get(range.end..).unwrap_or_default();
        let spaces = rest
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r'));
        let after = range.end + spaces.count();
        let start = match bytes.get(after) {
            Some(b'\n') => after + 1,
            _ if after > 0 && bytes.get(after - 1) == Some(&b'\n') => after,
            _ => return,
        };
        if bytes.get(start) != Some(&b'[') {
            return;
        }
        let is_inside = |offset: usize| {
            let next = self.blocks.partition_point(|block| block.0 <= offset);
            next > 0 && self.blocks[next - 1].1 > offset
        };
        if is_inside(range.start) || is_inside(start) && !self.begins(start) {
            return;
        }
        let next = self.blocks.partition_point(|block| block.0 < start);
        let is_after = self.blocks.get(next).map_or(self.is_after, |block| block.2);
        let line = self.line(start);
        self.cut(line, Vec::new(), Leaf::Closed { is_after });
    }

    /// Whether a block of the document itself begins here.
    fn begins(&self, offset: usize) -> bool {
        let blocks = &self.blocks;
        blocks
            .binary_search_by_key(&offset, |block| block.0)
            .is_ok()
    }
}

/// The kind of the block of HTML that begins `text`: what the opening is that ends as
/// this one does.
fn html(text: &str) -> usize {
    let end = text.floor_char_boundary(16);
    let beginning = text[..end].to_ascii_lowercase();
    for (kind, name) in ["<pre", "<script", "<style", "<textarea"]
        .iter()
        .enumerate()
    {
        let rest = beginning.strip_prefix(name);
        if rest.is_some_and(|rest| rest.bytes().next().is_none_or(|b| is_blank(b) || b == b'>')) {
            return kind;
        }
    }
    let other = [4, 5, 7]
        .into_iter()
        .find(|kind| text.starts_with(HTML[*kind]));
    let last = HTML.len() - 1;
    other.unwrap_or(if text.starts_with("<!") { 6 } else { last })
}
