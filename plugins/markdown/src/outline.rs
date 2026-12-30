//! Finds where a document can be cut into parts (`docs/abi/v1.md`, section 11.15).
//!
//! Where the lines alone do not show it, the parser says where the blocks are. A cut
//! lies at the beginning of a line where a block, an item or a row of a table begins, or
//! inside a block of code or HTML. The parts then show the same as the whole. Only a
//! paragraph of more than [`Limits::words`] bytes gets cuts that can be seen.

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

/// How much of the text after a cut is there at least if the two lines that say that it is
/// right do not end in the largest piece.
const LOOK_AHEAD: usize = 8 * 1024;

/// From which length on a text without a better place is cut.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// A paragraph with more bytes is cut, and so is a table whose first line has more. An
    /// item stays whole up to this length.
    pub words: usize,
    /// A part of code or HTML without any place to cut it ends here.
    pub part: usize,
}

pub const LIMITS: Limits = Limits {
    words: 4_096,
    part: 32 * 1024,
};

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
    read: impl FnMut(usize, usize) -> Result<Chunk, E>,
    start: usize,
    state: State,
    wish: &Wish,
) -> Result<Vec<Part>, E> {
    find_within(LIMITS, read, start, state, wish)
}

/// The same with other limits, which the tests have.
pub fn find_within<E>(
    limits: Limits,
    mut read: impl FnMut(usize, usize) -> Result<Chunk, E>,
    start: usize,
    state: State,
    wish: &Wish,
) -> Result<Vec<Part>, E> {
    let ends = wish.ends.iter();
    let mut answer = Answer {
        parts: Vec::new(),
        ends: ends
            .clone()
            .map(|end| (end.offset, end.state.as_deref()))
            .collect(),
        at: start,
        closed: ends
            .filter(|end| end.state == between().text())
            .map(|end| end.offset)
            .collect(),
        state,
        names: 0,
        read: 0,
        is_done: false,
        limits,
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
    /// Those between two blocks of the document itself, which rise.
    closed: Vec<u64>,
    /// Where the next part begins, and what goes on there.
    at: usize,
    state: State,
    /// About how many bytes the names take.
    names: usize,
    /// How many bytes the parser read.
    read: usize,
    is_done: bool,
    limits: Limits,
}

impl Answer<'_> {
    fn is_known(&self, offset: usize, state: &State) -> bool {
        let known = self.ends.get(&(offset as u64));
        known.is_some_and(|known| *known == state.text().as_deref())
    }

    /// Whether Pleat has a place between two blocks inside of `part`.
    fn has_place_in(&self, part: Range<usize>) -> bool {
        let next = self.closed.partition_point(|at| *at <= part.start as u64);
        self.closed
            .get(next)
            .is_some_and(|at| *at < part.end as u64)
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
        places.retain(|place| seen(text, &lines, place.line, is_end, true).is_some());
        let (start, mut from, mut line) = (self.at, 0, 0);
        while !self.is_done {
            let near = |place: &Place, times: usize| {
                let bytes = (times * wish.bytes).min(self.limits.words);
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
            let Some(seen) = seen(text, &lines, place.line, is_end, true) else {
                return;
            };
            if self.has_place_in(start + from..start + place.offset) {
                // The lines do not say whether it is right, but the parser does.
                return;
            }
            let part = &text[from..place.offset];
            self.push(part, seen - from, Some(between()));
            (from, line) = (place.offset, place.line);
        }
    }

    /// Takes the parts that the parser shows. With `is_most`, no larger piece can be
    /// read.
    fn parse(&mut self, chunk: &Chunk, wish: &Wish, is_most: bool) {
        let is_end = self.at + chunk.text.len() >= chunk.length;
        let scan = Scan::of(&chunk.text, &self.state, (is_end, is_most), self.limits);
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

/// How far the text says that a cut at the beginning of a line is right: two lines, as the
/// second one makes a table of the first. Nothing if they go on after the text and more of
/// it can be read; with `is_most`, that is less than what follows here.
fn seen(text: &str, lines: &[usize], line: usize, is_end: bool, is_most: bool) -> Option<usize> {
    match lines.get(line + 2) {
        Some(end) => Some(*end),
        None if is_end => Some(text.len() + 1),
        None => (is_most && lines[line] + LOOK_AHEAD <= text.len()).then_some(text.len()),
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
    /// Where a cut is that takes more text to say whether it is right, and all after it.
    unsure: Option<usize>,
    /// The first one that can.
    visible: Option<Cut>,
    literals: Vec<Literal>,
    /// A block of the document is before the piece.
    is_after: bool,
    /// Where the first one in it begins.
    first: Option<usize>,
    limits: Limits,
}

/// A block of code or HTML.
struct Literal {
    range: Range<usize>,
    levels: Vec<Level>,
    leaf: Leaf,
    /// What is behind an opening fence on its line.
    opening: Option<Range<usize>>,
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
    /// begins in. `most` is at most `long`, the limit of a
    /// part, after `from`.
    fn cut(&self, text: &str, from: usize, most: usize, long: usize) -> Option<(usize, Within)> {
        let last = self.lines.partition_point(|line| line.start < most);
        let find = |is_code: bool| {
            self.lines[..last].iter().rev().find_map(|line| {
                // The code begins with this line, so a part before it would have no line.
                let is_first = self.opening.is_some() && line.start == self.lines[0].start;
                let is_blank = !is_first && text[line.own.clone()].trim_ascii().is_empty();
                if is_blank && line.own.len() <= long && line.start > from {
                    // Code goes on with a line that has some, and nothing with the last one.
                    let is_last = line.start == self.lines[self.lines.len() - 1].start;
                    if is_code || is_last && self.leaf == Leaf::Html(HTML.len() - 1) {
                        return None;
                    }
                    if !is_last {
                        return Some((line.start, Within::Nothing));
                    }
                }
                // From the beginning of the line, or from the last cut in it: so the place does
                // not depend on where other parts begin.
                let begin = line.own.start.max(from);
                let last = line.own.end.saturating_sub(1);
                let places = [begin + long, most, last].into_iter();
                let is_inside = |place: &usize| begin < *place && *place < line.own.end;
                let most = places
                    .map(|place| text.floor_char_boundary(place))
                    .find(is_inside)?;
                let place = self.place(text, begin, most)?;
                let is_tag = matches!(self.leaf, Leaf::Html(_)) && begin == self.range.start;
                if is_tag && line.own.len() <= long && !is_html(&text[begin..place]) {
                    // The block does not begin with a part of its tag.
                    return None;
                }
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
                    let spaces = bytes.iter().take_while(|byte| b" \t".contains(byte));
                    let spaces = spaces.count();
                    let marks = bytes[spaces..].trim_ascii_end();
                    let is_end = marks.len() >= count && marks.iter().all(|b| *b == mark);
                    if from <= line.own.start && is_end {
                        return Some((begin + spaces + count - 1, Within::Line));
                    }
                }
                let is_code = is_code && self.leaf == Leaf::Code;
                let start = if is_code { begin } else { line.own.start };
                let has_text = !text[start..place].trim_ascii().is_empty();
                // Without a text, a part of indented code loses its spaces, some spaces are the
                // end of a fenced block, and an empty line is the end of some HTML.
                let is_whole = match self.leaf {
                    Leaf::Fence { .. } => place - start > 3,
                    Leaf::Html(kind) if kind + 1 < HTML.len() => true,
                    _ => !is_code && (line.own.len() > long || line.start <= from),
                };
                let is_whole = has_text || is_whole;
                is_whole.then_some((place, Within::Line))
            })
        };
        let place = find(self.leaf == Leaf::Code).or_else(|| find(false));
        place.or_else(|| {
            let own = self.opening.as_ref()?;
            let begin = own.start.max(from);
            let mut places = [begin + long, most, own.end].into_iter();
            let is_inside = |place: &usize| from < *place && begin <= *place && *place <= own.end;
            let place = text.floor_char_boundary(places.find(is_inside)?);
            (from < place && place < text.len()).then_some((place, Within::Opening))
        })
    }

    /// The place after the last space between `begin` and `most`, or `most`.
    fn place(&self, text: &str, begin: usize, most: usize) -> Option<usize> {
        let bytes = text.as_bytes();
        let inside = &bytes[begin + 1..most];
        let space = inside.iter().rposition(|byte| matches!(byte, b' ' | b'\t'));
        // Not between the spaces at its beginning: a part with these alone shows no code.
        let has_text = |space: &usize| !bytes[begin..begin + space + 2].trim_ascii().is_empty();
        if let Some(space) = space.filter(has_text) {
            return Some(begin + space + 2);
        }
        if !matches!(self.leaf, Leaf::Html(_)) {
            return Some(most);
        }
        let is_cut = |end: &str, before: usize| {
            let start = most.saturating_sub(before);
            let own = bytes.get(start..start + end.len());
            own.is_some_and(|own| own.eq_ignore_ascii_case(end.as_bytes()))
        };
        let mut ends = HTML_ENDS.iter();
        let before = ends.find_map(|end| (1..end.len()).find(|before| is_cut(end, *before)));
        // What ends a block stays whole.
        let place = most.saturating_sub(before.unwrap_or_default());
        (place > begin).then_some(place)
    }
}

impl Scan {
    /// With `is_most`, no larger piece can be read.
    fn of(piece: &str, state: &State, (is_end, is_most): (bool, bool), limits: Limits) -> Self {
        let opening = state.opening();
        let begin = opening.len();
        let text = opening + piece;
        let mut scan = Self {
            begin,
            is_end,
            lines: lines(&text),
            cuts: Vec::new(),
            unsure: None,
            visible: None,
            literals: Vec::new(),
            is_after: false,
            first: None,
            text: String::new(),
            limits,
        };
        let mut reader = Reader::new(&text, &scan, state, is_most);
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
        let (mut cuts, visible, unsure) = (reader.cuts, reader.visible, reader.unsure);
        cuts.sort_by_key(|cut| cut.offset);
        cuts.dedup_by_key(|cut| cut.offset);
        let first = reader.blocks.first().map(|block| block.0);
        (scan.literals, scan.is_after) = (reader.literals, is_after);
        scan.first = first;
        (scan.cuts, scan.visible, scan.unsure) = (cuts, visible, unsure);
        scan.text = text;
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
        let window = self.limits.words.max(2 * wish.bytes);
        let known = self.unsure.unwrap_or(self.text.len());
        if !self.is_end && from + window > known && !(is_most && from == self.begin) {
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
        let whole = cuts.partition_point(|cut| cut.offset - from <= self.limits.words);
        if let Some(whole) = cuts[..whole].iter().find(|cut| cut.depth == 0) {
            return Next::Cut(whole.clone());
        }
        if ends_here && length - from <= self.limits.words {
            return Next::End;
        }
        let possible = cuts.partition_point(|cut| cut.offset - from <= self.limits.part);
        let last = cuts[..possible].iter().rev().min_by_key(|cut| cut.depth);
        match best.or_else(|| cuts.first()).or(self.visible.as_ref()) {
            Some(cut) if cut.offset - from > self.limits.part && last.is_some() => {
                last.map_or(Next::More, |last| Next::Cut(last.clone()))
            }
            Some(cut) if cut.offset - from <= self.limits.part => Next::Cut(cut.clone()),
            None if ends_here && length - from <= self.limits.part => Next::End,
            None if !(self.is_end || is_most && from == self.begin) => Next::More,
            _ => Next::Cut(self.forced(from)),
        }
    }

    /// A cut that can be seen, about as far after `from` as a part can be long.
    fn forced(&self, from: usize) -> Cut {
        let seen = self.text.len() + usize::from(self.is_end);
        let long = self.limits.part;
        let most = self.text.floor_char_boundary(from + long);
        let literals = self.literals.iter().rev();
        let place = literals
            .filter(|own| own.range.start < most && from < own.range.end)
            .find_map(|own| {
                let most = self.text.floor_char_boundary(most.min(own.range.end));
                Some((own, own.cut(&self.text, from, most, long)?))
            });
        let Some((literal, (offset, within))) = place else {
            let mut cut = inside(&self.text, from, long, Vec::new(), seen);
            let line = self.lines[self.line(cut.offset - 1)];
            // After an empty line, or inside it, no paragraph goes on.
            if self.text[line..cut.offset].trim_ascii().is_empty() {
                let is_after = self.is_after || self.first.is_some_and(|first| first < cut.offset);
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
    let bytes = &text.as_bytes()[from..end];
    // Not between the marks and spaces of what it lies in.
    let marks = bytes.iter().take_while(|byte| b" \t>".contains(byte));
    let marks = Some(marks.count()).filter(|marks| *marks < bytes.len());
    let least = marks.unwrap_or_default() + 1;
    let space = bytes[least..]
        .iter()
        .rposition(|byte| matches!(byte, b' ' | b'\t' | b'\n'));
    let mut offset = space.map_or(end, |space| from + least + space + 1);
    let line = text[from..offset].rfind('\n').map(|end| from + end + 1);
    if let Some(line) = line.filter(|line| is_mark(&text[*line..offset])) {
        offset = line;
    }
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

/// Whether the beginning of a line of a paragraph can be a block of its own without the
/// rest of the line, such as a rule, the line below a heading, or a fence.
fn is_mark(beginning: &str) -> bool {
    let own = beginning.trim_start_matches([' ', '\t', '>']);
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || !byte.is_ascii();
    own.starts_with("```") || !own.bytes().any(is_word)
}

/// Follows the events of the parser and notes the cuts.
struct Reader<'a> {
    text: &'a str,
    begin: usize,
    is_end: bool,
    /// No larger piece can be read.
    is_most: bool,
    lines: &'a [usize],
    /// The levels that the lines before the piece open.
    opening: VecDeque<Level>,
    /// How many these are.
    depth: usize,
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
    /// As in [`Scan`].
    unsure: Option<usize>,
    visible: Option<Cut>,
    literals: Vec<Literal>,
    /// What the piece begins in.
    within: Within,
    limits: Limits,
}

/// The column after the space or tab at `at`, if there is one.
fn after_blank(bytes: &[u8], at: usize, column: usize) -> Option<usize> {
    match bytes.get(at) {
        Some(b' ') => Some(column + 1),
        Some(b'\t') => Some(column / 4 * 4 + 4),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// How many open blocks the looks at a line went through.
    pub static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

impl<'a> Reader<'a> {
    fn new(text: &'a str, scan: &'a Scan, state: &State, is_most: bool) -> Self {
        let is_after = state.leaf != Leaf::Closed { is_after: false } || !state.levels.is_empty();
        Self {
            text,
            begin: scan.begin,
            is_end: scan.is_end,
            is_most,
            lines: &scan.lines,
            opening: state.levels.iter().cloned().collect(),
            depth: state.levels.len(),
            leaf: state.leaf,
            open: Vec::new(),
            is_after,
            end: 0,
            words: None,
            paragraph: 0,
            columns: 0,
            blocks: Vec::new(),
            cuts: Vec::new(),
            unsure: None,
            visible: None,
            literals: Vec::new(),
            within: state.within,
            limits: scan.limits,
        }
    }

    fn line(&self, offset: usize) -> usize {
        self.lines.partition_point(|line| *line <= offset) - 1
    }

    fn line_text(&self, line: usize) -> &'a str {
        let end = self.lines.get(line + 1).copied();
        &self.text[self.lines[line]..end.unwrap_or(self.text.len())]
    }

    /// Whether so much is open that nothing is cut here. To look at all of it for each block
    /// takes a time that grows with the square of it. An item has a list around it.
    const fn is_deep(&self) -> bool {
        self.open.len() > 2 * MOST_LEVELS + 1
    }

    /// What goes on inside of all that is open, unless that cannot be written.
    fn levels(&self) -> Option<Vec<Level>> {
        if self.is_deep() {
            return None;
        }
        let mut levels = Vec::new();
        for open in &self.open {
            #[cfg(test)]
            VISITS.set(VISITS.get() + 1);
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
        let is_right = levels.len() <= MOST_LEVELS && levels.iter().all(Level::is_valid);
        is_right.then_some(levels)
    }

    /// Where the text of a line begins behind the marks and spaces of all that is open, with
    /// its column and the one that this text should have. A line can have fewer of these
    /// spaces.
    fn content(&self, start: usize, end: usize) -> (usize, usize, usize) {
        let bytes = &self.text.as_bytes()[..end];
        let blank = |at: usize, column: usize| after_blank(bytes, at, column);
        let (mut at, mut column, mut inside) = (start, 0, 0);
        for open in &self.open {
            #[cfg(test)]
            VISITS.set(VISITS.get() + 1);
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

    /// Whether a line has the marks and spaces of all that is open. The text of a paragraph
    /// can go on without them.
    fn has_marks(&self, start: usize, end: usize) -> bool {
        let (at, column, inside) = self.content(start, end);
        let marks = self.text[start..at].matches('>').count();
        let quotes = self
            .open
            .iter()
            .filter(|open| matches!(open, Open::Quote { .. }));
        column >= inside && marks == quotes.count()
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
        if offset <= self.begin || offset >= self.text.len() || !leaf.is_valid() {
            return;
        }
        let seen = seen(self.text, self.lines, line, self.is_end, self.is_most);
        if seen.is_none() {
            let first = self.unsure.unwrap_or(offset);
            self.unsure = Some(first.min(offset));
        }
        if let Some(seen) = seen {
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
        if self.is_deep() {
            return;
        }
        let line = self.line(start);
        let begin = self.lines[line];
        let is_before = |open: &Open| {
            #[cfg(test)]
            VISITS.set(VISITS.get() + 1);
            match open {
                Open::Quote { start, .. } | Open::Item { start, .. } => *start < begin,
                Open::List { .. } => true,
            }
        };
        if self.open.iter().all(is_before)
            && start <= self.indent(begin, begin + self.line_text(line).len()).0
            && let Some(levels) = self.levels()
        {
            self.cut(line, levels, leaf);
        }
    }

    /// A block begins at `range`. One that `is_text` begins as a paragraph does.
    fn block(&mut self, range: &Range<usize>, is_text: bool) {
        self.words = None;
        let is_after = match self.open.last() {
            None => self.is_after,
            Some(Open::Quote { is_after, .. }) => *is_after,
            Some(_) => false,
        };
        if self.open.is_empty() {
            self.blocks.push((range.start, range.end, is_after));
        }
        if self.is_deep() {
            return;
        }
        let line = self.line(range.start);
        // A definition has no event. A later text can make this one its title.
        let gap = self
            .text
            .get(self.end..self.lines[line])
            .unwrap_or_default();
        let is_empty = |text: &str| text.bytes().all(|byte| is_blank(byte) || byte == b'>');
        // Below one, only such a text goes on alone as it does there.
        let is_sure = !is_text
            || self.has_marks(self.lines[line], range.start)
                && self.text[range.start..]
                    .starts_with(|own: char| own.is_alphabetic() || own == '#')
                && self.indent(self.lines[line], range.start).1 < 4;
        if is_sure || is_empty(gap) || line > 0 && is_empty(self.line_text(line - 1)) {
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

    /// How far the text says that a paragraph goes on at `offset`: to the end of the line if
    /// all of the line says that it begins no block, as with a fence that has a mark in it.
    fn words_seen(&self, offset: usize) -> usize {
        let mut line = self.line(offset);
        // Nothing more on this line, so the next one says it.
        let end = self.lines[line] + self.line_text(line).len();
        let offset = self.text.ceil_char_boundary(offset);
        let is_end = self.text[offset..end].trim_ascii().is_empty();
        if is_end && line + 1 < self.lines.len() {
            line += 1;
        }
        let text = self.line_text(line);
        let own = text.trim_start_matches([' ', '\t', '>']);
        if own.starts_with(char::is_alphabetic) {
            let own = self.lines[line] + text.len() - own.len();
            return offset.max(own) + 1;
        }
        let next = self.lines.get(line + 1).copied();
        next.unwrap_or(self.text.len() + usize::from(self.is_end))
    }

    /// A paragraph goes from `start` to `end`.
    fn paragraph(&mut self, start: usize, end: usize) {
        self.paragraph = self.paragraph.max(end);
        // The spaces at the end of its last line are cut as it is.
        let end = start + self.text[start..end].trim_end_matches(['\r', '\n']).len();
        let blanks = self.text.as_bytes()[end..].iter();
        let end = end
            + blanks
                .take_while(|byte| matches!(byte, b' ' | b'\t'))
                .count();
        let start = start.max(self.begin);
        if self.visible.is_none() && end > start + self.limits.words {
            let levels = self.levels().unwrap_or_default();
            let seen = self.words_seen(start + self.limits.words);
            self.visible = Some(inside(self.text, start, self.limits.words, levels, seen));
        }
    }

    /// The character of the mark of the item at `start`, and its width. The lists that it
    /// lies in are open.
    fn mark(&mut self, start: usize) -> (u8, Option<usize>) {
        if self.is_deep() {
            let bytes = self.text.as_bytes()[start..].iter();
            let before = bytes.take_while(|byte| is_blank(**byte) || byte.is_ascii_digit());
            self.end = self.end.max(start + before.count() + 1);
            return (b'-', None);
        }
        let line = self.line(start);
        let text = self.line_text(line).trim_ascii_end();
        let (start, end) = (self.lines[line], self.lines[line] + text.len());
        let bytes = &self.text.as_bytes()[..end];
        let (mut at, mut column, inside) = self.content(start, end);
        while let Some(next) = after_blank(bytes, at, column) {
            (at, column) = (at + 1, next);
        }
        let digits = bytes[at.min(end)..]
            .iter()
            .take_while(|b| b.is_ascii_digit());
        let digits = digits.count();
        let mark = bytes.get(at + digits).copied();
        let Some(mark) = mark.filter(|mark| matches!(mark, b'-' | b'+' | b'*' | b'.' | b')'))
        else {
            return (b'-', None);
        };
        (at, column) = (at + digits + 1, column + digits + 1);
        self.end = self.end.max(at);
        let least = column + 1;
        while let Some(next) = after_blank(bytes, at, column) {
            (at, column) = (at + 1, next);
        }
        // Without a text, or before indented code, one space belongs to the mark.
        let is_short = at == end || column > least + 3;
        let width = if is_short { least } else { column };
        (mark, Some(width - inside.min(width)))
    }

    fn event(&mut self, event: &Event, range: &Range<usize>) {
        // Behind a tab, a list and its item have the end of the line before in their range.
        let ends = self.text.as_bytes()[range.clone()].iter();
        let ends = ends
            .take_while(|byte| matches!(byte, b'\r' | b'\n'))
            .count();
        let start = if matches!(event, Event::Start(_)) {
            range.start + ends
        } else {
            range.start
        };
        let range = &(start..range.end);
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.ended(*tag, range),
            Event::Rule => {
                self.block(range, false);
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
            let start = self.words.unwrap_or(range.start);
            if self.words.is_none() {
                self.block(range, true);
            }
            self.words = Some(start);
            let known = self.paragraph;
            self.paragraph(start, range.end);
            self.paragraph = known;
        }
        self.end = self.end.max(range.end);
    }

    fn start(&mut self, tag: &Tag, range: &Range<usize>) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } => {
                self.block(range, true);
                self.paragraph(range.start, range.end);
            }
            Tag::BlockQuote(_) => {
                self.block(range, false);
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
                self.block(range, false);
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
                self.block(range, false);
                self.shown();
                self.code(matches!(kind, CodeBlockKind::Fenced(_)), range);
            }
            Tag::HtmlBlock => {
                self.block(range, false);
                self.shown();
                let kind = html(&self.text[range.start..]);
                self.literal(range, Leaf::Html(kind));
            }
            Tag::Table(columns) => {
                self.block(range, true);
                self.shown();
                self.columns = columns.len();
                let line = self.line(range.start);
                if self.line_text(line).len() > self.limits.words {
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
        let (mark, width) = self.mark(range.start);
        let Some(Open::List { next, is_new }) = self.open.last_mut() else {
            return;
        };
        if let Some(Level::Item { next: own, .. }) = opened {
            *next = own;
            *is_new = false;
            let next = *next;
            self.open.push(Open::Item {
                start: range.start,
                mark,
                width,
                next,
            });
            return;
        }
        let (number, was_new) = (*next, std::mem::replace(is_new, false));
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
                if tag == TagEnd::Item
                    && self.open.len() == 2
                    && let Some(list) = self.blocks.last_mut()
                {
                    // The range of a list has a definition behind it too.
                    list.1 = range.end;
                }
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
            let line = self.line(range.start);
            let rest = self.text.get(self.begin..self.lines[line]);
            let is_empty = |rest: &str| rest.bytes().all(|byte| is_blank(byte) || byte == b'>');
            // The quotes and items that were open at the beginning, and no others.
            let open = self.open.iter().filter(|open| match open {
                Open::Quote { start, .. } | Open::Item { start, .. } => *start < self.begin,
                Open::List { .. } => false,
            });
            let is_inside = open.count() == self.depth
                && self
                    .levels()
                    .is_some_and(|levels| levels.len() == self.depth);
            if self.leaf == Leaf::Code && is_inside && rest.is_some_and(is_empty) {
                // Only empty lines are before it, so the code goes on.
                if let Some(cut) = self.cuts.last_mut().filter(|cut| cut.line == line) {
                    cut.state.leaf = Leaf::Code;
                }
            }
            return self.literal(range, Leaf::Code);
        }
        let bytes = self.text.as_bytes();
        self.paragraph = self.paragraph.max(range.end);
        let Some(mark) = bytes.get(range.start).copied() else {
            return;
        };
        let count = bytes[range.start..].iter().take_while(|b| **b == mark);
        let line = self.lines[self.line(range.start)];
        let (_, mut indent) = self.indent(line, range.start);
        let before = self.text[line..range.start].rsplit_once('>');
        let before = before.filter(|(_, after)| !after.is_empty());
        let spaces = before.and_then(|(before, _)| before.strip_suffix('\t'));
        let is_tab = spaces.is_some_and(|own| own.len() < 4 && own.bytes().all(|b| b == b' '));
        if is_tab && matches!(self.open.as_slice(), [Open::Quote { .. }]) {
            // The parser takes three spaces of the tab for the quote, and gives the last one to
            // what is in it, if a space after the mark is there for the quote.
            indent += 1;
        }
        let leaf = Leaf::Fence {
            mark,
            count: count.count(),
            indent: indent.min(3),
        };
        self.literal(range, leaf);
    }

    /// Notes a block of code or HTML and the cuts in it. A part of it begins with a line
    /// that is not empty, so that it shows each of its lines.
    fn literal(&mut self, range: &Range<usize>, leaf: Leaf) {
        // Its lines are no words of an item.
        self.paragraph = self.paragraph.max(range.end);
        let Some(levels) = self.levels().filter(|_| leaf.is_valid()) else {
            return;
        };
        let first = self.line(range.start);
        // The first line of HTML shows something, but the one of a fence does not.
        let mut line = first + usize::from(matches!(leaf, Leaf::Fence { .. }));
        let is_open = range.start < self.begin;
        let is_opening = is_open && self.within == Within::Opening;
        let mut has_text = is_open && !is_opening || matches!(leaf, Leaf::Html(_));
        let mut was_empty = false;
        let mut lines = Vec::new();
        while let Some(start) = self.lines.get(line).copied().filter(|l| *l < range.end) {
            let text = self.line_text(line);
            let line_text = text.strip_suffix('\n').unwrap_or(text);
            let end = start + line_text.strip_suffix('\r').unwrap_or(line_text).len();
            let begin = if line == first {
                range.start
            } else {
                self.content(start, end).0
            };
            let own_text = begin.min(end)..end;
            lines.push(LiteralLine {
                start,
                end: self.literal_end(leaf, start, &own_text),
                own: own_text,
            });
            let content = self.text[begin.min(end)..end].trim_ascii();
            let is_empty = text.bytes().all(|byte| is_blank(byte) || byte == b'>');
            let is_place = !content.is_empty() && has_text && line > first;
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
        let opening = matches!(leaf, Leaf::Fence { .. }).then(|| {
            let mark = self.text.as_bytes()[range.start];
            let text = self.line_text(first).trim_end_matches(['\r', '\n']);
            let end = self.lines[first] + text.len();
            let own = self.text[range.start..end].bytes();
            range.start + own.take_while(|byte| *byte == mark).count()..end
        });
        self.literals.push(Literal {
            range: range.clone(),
            levels,
            leaf,
            opening,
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
                let is_line = own.end < self.text.len();
                if marks == 0 && rest && indent < 4 && !is_line && self.is_end {
                    // The parser takes so few spaces at the end of a document for one too.
                    return Some(own.end);
                }
                (indent < 4 && marks >= count && rest && is_whole).then_some(at + count)
            }
            _ => None,
        }
    }

    /// The cuts before a definition of the document itself, and after it if the next line
    /// begins with a bracket: then it is no title of it.
    fn definition(&mut self, range: &Range<usize>) {
        if self.is_in_block(range.start) {
            return;
        }
        let bytes = self.text.as_bytes();
        let rest = bytes.get(range.end..).unwrap_or_default();
        let spaces = rest
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r'));
        let after = range.end + spaces.count();
        let after = after + usize::from(bytes.get(after) == Some(&b'\n'));
        for start in [range.start, after] {
            let line = self.line(start);
            let spaces = self
                .line_text(line)
                .bytes()
                .take_while(|byte| *byte == b' ');
            let own = self.lines[line] + spaces.count().min(3);
            let is_first = start == own || start == self.lines[line];
            if !is_first
                || bytes.get(own) != Some(&b'[')
                || self.is_in_block(own) && !self.begins(own)
            {
                continue;
            }
            let next = self.blocks.partition_point(|block| block.0 < own);
            let is_after = self.blocks.get(next).map_or(self.is_after, |block| block.2);
            self.cut(line, Vec::new(), Leaf::Closed { is_after });
        }
    }

    /// Whether a block of the document itself is here.
    fn is_in_block(&self, offset: usize) -> bool {
        let next = self.blocks.partition_point(|block| block.0 <= offset);
        next > 0 && self.blocks[next - 1].1 > offset
    }

    /// Whether a block of the document itself begins here.
    fn begins(&self, offset: usize) -> bool {
        let blocks = &self.blocks;
        blocks
            .binary_search_by_key(&offset, |block| block.0)
            .is_ok()
    }
}

/// Whether a block of HTML begins `text`.
fn is_html(text: &str) -> bool {
    let first = Parser::new_ext(text, extensions()).next();
    first == Some(Event::Start(Tag::HtmlBlock))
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
