//! The parts of a document show what the whole document does (AC-035).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use pleat_fixtures::Damage;
use pleat_plugin_sdk::{Node, Part, PartPlace, Status, TextStyle};

use super::examples;
use crate::outline::{self, Chunk, LIMITS, Limits, Wish};
use crate::state::{HTML, Leaf, Level, State, Within};
use crate::{names, scan, tree};

const BYTES: usize = 1_024;
const LINES: usize = 16;

/// How long a part should be, and from which length on it is cut without a better place.
#[derive(Clone, Copy, Debug)]
struct Sizes {
    bytes: usize,
    lines: usize,
    limits: Limits,
}

impl From<(usize, usize)> for Sizes {
    fn from((bytes, lines): (usize, usize)) -> Self {
        Self {
            bytes,
            lines,
            limits: LIMITS,
        }
    }
}

/// What the plugin answers for `text` from `start` on.
fn ask(text: &str, start: &PartPlace, sizes: impl Into<Sizes>, ends: &[PartPlace]) -> Vec<Part> {
    let read = |start: usize, most: usize| -> Result<Chunk, ()> {
        let end = text.floor_char_boundary(start + most);
        Ok(Chunk {
            text: text[start..end].to_owned(),
            length: text.len(),
        })
    };
    let Sizes {
        bytes,
        lines,
        limits,
    } = sizes.into();
    let wish = Wish { bytes, lines, ends };
    let state = State::read(start.state.as_deref()).unwrap_or_else(|| panic!("{start:?}"));
    let at = usize::try_from(start.offset).unwrap_or(usize::MAX);
    outline::find_within(limits, read, at, state, &wish).unwrap_or_default()
}

/// A part that is known, with where it begins.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    start: usize,
    state: Option<String>,
    part: Part,
}

impl Known {
    fn range(&self) -> Range<usize> {
        self.start..self.start + size(self.part.length)
    }

    fn place(&self) -> PartPlace {
        PartPlace {
            offset: self.start as u64,
            state: self.state.clone(),
        }
    }
}

fn size(length: u64) -> usize {
    usize::try_from(length).unwrap_or(usize::MAX)
}

/// All parts of `text`. `kept` are right ones, in their order.
fn outline(text: &str, sizes: impl Into<Sizes>, kept: Vec<Known>) -> Vec<Known> {
    let sizes = sizes.into();
    let mut parts: Vec<Known> = Vec::new();
    let mut kept = kept.into_iter().peekable();
    let (mut at, mut state) = (0, None);
    loop {
        while kept.next_if(|part| part.start < at).is_some() {}
        if let Some(part) = kept.next_if(|part| part.start == at && part.state == state) {
            at = part.range().end;
            state.clone_from(&part.part.state);
            parts.push(part);
        } else {
            let start = PartPlace {
                offset: at as u64,
                state,
            };
            let ends: Vec<_> = kept.clone().map(|part| part.place()).collect();
            let answer = ask(text, &start, sizes, &ends);
            check(text, at, &answer, &ends);
            state = start.state;
            for part in answer {
                let after = part.state.clone();
                let start = at;
                at += size(part.length);
                parts.push(Known { start, state, part });
                state = after;
            }
        }
        if at == text.len() {
            return parts;
        }
    }
}

/// What Pleat refuses.
fn check(text: &str, start: usize, answer: &[Part], ends: &[PartPlace]) {
    assert!((1..=1_024).contains(&answer.len()));
    let mut at = start;
    for (index, part) in answer.iter().enumerate() {
        let is_last = index + 1 == answer.len();
        at += size(part.length);
        assert!(text.is_char_boundary(at));
        assert!(!(text[..at].ends_with('\r') && text[at..].starts_with('\n')));
        assert!(part.length > 0 || text.is_empty());
        assert!(part.length <= 65_536 && part.seen >= part.length);
        assert_eq!(at == text.len(), is_last && at == text.len());
        assert!(at < text.len() || size(part.seen) > size(part.length));
        assert!(part.state.as_ref().is_none_or(|state| state.len() <= 256));
        assert!(part.defines.len() <= 256 && part.uses.len() <= 256);
        let end = ends.iter().find(|end| end.offset == at as u64);
        assert!(is_last || end.is_none_or(|end| end.state != part.state));
    }
}

/// The value of each name: the first part that defines it counts.
fn values(parts: &[Known]) -> HashMap<&str, &str> {
    let mut values = HashMap::new();
    for (name, value) in parts.iter().flat_map(|part| &part.part.defines) {
        values.entry(name.as_str()).or_insert(value.as_str());
    }
    values
}

fn draw(text: &str, part: &Known, values: &HashMap<&str, &str>) -> Node {
    let uses = part.part.uses.iter();
    let names = uses.filter_map(|name| {
        let value = values.get(name.as_str())?;
        Some((name.clone(), (*value).to_owned()))
    });
    let state = State::read(part.state.as_deref()).unwrap_or_default();
    let tree = tree::draw(&text[part.range()], &state, &names.collect(), || false);
    tree.unwrap_or_else(|| Node::text("nothing"))
}

fn children(node: &Node) -> Vec<Node> {
    node.children().to_vec()
}

/// Joins the last child of `before` and the first one of `after`.
fn join_ends(before: &Node, after: &Node, join: impl Fn(&Node, &Node) -> Node) -> Vec<Node> {
    let (mut before, after) = (children(before), children(after));
    let mut after = after.into_iter();
    match (before.pop(), after.next()) {
        (Some(last), Some(first)) => before.push(join(&last, &first)),
        (last, first) => before.extend(last.into_iter().chain(first)),
    }
    before.extend(after);
    before
}

fn join_all(before: &Node, after: &Node) -> Vec<Node> {
    let mut all = children(before);
    all.extend(children(after));
    all
}

/// The tree of two parts that stand below each other, the second with this state, whose
/// levels are those that are left. If the second `is_loose`, a paragraph or code that is cut has
/// [`loose`] text.
fn join(before: &Node, after: &Node, levels: &[Level], state: &State, is_loose: bool) -> Node {
    let leaf = state.leaf;
    let inner = |before: &Node, after: &Node| join(before, after, &levels[1..], state, is_loose);
    let literal = |before: &Node, after: &Node, color| {
        let line = if state.within == Within::Nothing {
            "\n"
        } else {
            ""
        };
        let text = if is_loose && leaf == Leaf::Code {
            loose(&[before, after])
        } else {
            format!("{}{line}{}", before.content(), after.content())
        };
        Node::styled(text, TextStyle::MONOSPACED).style(color)
    };
    let blocks = match (levels.first(), leaf) {
        (Some(Level::Quote), _) => join_ends(before, after, |before, after| {
            Node::left_border(3, join_ends(before, after, inner))
        }),
        (Some(Level::Item { .. }), _) => join_ends(before, after, |before, after| {
            // Lists, whose last and first items are the same one.
            Node::column(join_ends(before, after, |before, after| {
                let (own, next) = (before.children(), after.children());
                assert!(next[0].content().chars().all(char::is_whitespace));
                Node::row(vec![own[0].clone(), inner(&own[1], &next[1])])
            }))
        }),
        (None, Leaf::Words { .. }) if is_loose => join_ends(before, after, |before, after| {
            Node::paragraph(vec![Node::text(loose(&[before, after]))])
        }),
        (None, Leaf::Closed { .. } | Leaf::Words { .. }) => join_all(before, after),
        (None, Leaf::Fence { .. }) if state.within == Within::End => join_all(before, after),
        (None, Leaf::List(_)) => join_ends(before, after, |before, after| {
            Node::column(join_all(before, after))
        }),
        (None, Leaf::Fence { .. } | Leaf::Code) => join_ends(before, after, |before, after| {
            let (before, after) = (&before.children()[0], &after.children()[0]);
            Node::left_border(1, vec![literal(before, after, 2)])
        }),
        (None, Leaf::Html(_)) => {
            join_ends(before, after, |before, after| literal(before, after, 3))
        }
        (None, Leaf::Table(columns)) => join_ends(before, after, |before, after| {
            let rows = join_all(before, after);
            let columns = u32::try_from(columns.min(64)).unwrap_or(1);
            let cells = |row: &Node| row.children().iter().flat_map(children).collect();
            Node::table(columns, rows.iter().map(cells).collect())
        }),
    };
    Node::column(blocks)
}

/// Begins a text that has no spaces, since a cut takes some of them.
const LOOSE: char = '\0';

fn loose(nodes: &[&Node]) -> String {
    let mut text = String::from(LOOSE);
    let mut open: Vec<_> = nodes.iter().rev().copied().collect();
    while let Some(node) = open.pop() {
        let letters = node.content().chars();
        text.extend(letters.filter(|own| !own.is_whitespace() && *own != LOOSE));
        open.extend(node.children().iter().rev());
    }
    text
}

/// The tree `shown` with the blocks of `whole` in place of those with a loose text that have
/// the same letters. All else has to be the same.
fn settled(shown: &Node, whole: &Node) -> Node {
    let is_loose = |node: &Node| node.content().starts_with(LOOSE);
    let children = shown.children();
    let is_paragraph = children.len() == 1
        && *shown == Node::paragraph(children.to_vec())
        && is_loose(&children[0])
        && *whole == Node::paragraph(whole.children().to_vec());
    let code = |text: &str| Node::styled(text, TextStyle::MONOSPACED).style(2);
    let is_code =
        is_loose(shown) && *shown == code(shown.content()) && *whole == code(whole.content());
    if (is_paragraph || is_code) && loose(&[shown]) == loose(&[whole]) {
        return whole.clone();
    }
    let own = children.to_vec();
    let kinds: [fn(Vec<Node>) -> Node; 5] = [
        Node::column,
        Node::row,
        Node::paragraph,
        |children| Node::left_border(1, children),
        |children| Node::left_border(3, children),
    ];
    // A table has no such text in it.
    let kind = kinds.iter().find(|kind| kind(own.clone()) == *shown);
    kind.map_or_else(
        || shown.clone(),
        |kind| {
            let mut others = whole.children().iter();
            let settle = |own: &Node| {
                others
                    .next()
                    .map_or(own.clone(), |other| settled(own, other))
            };
            kind(own.iter().map(settle).collect())
        },
    )
}

/// Whether indented code loses spaces at a place: inside a line, or beside an empty one.
fn is_edge(text: &str, place: usize, state: &State) -> bool {
    let is_empty = |line: Option<&str>| {
        line.is_some_and(|line| line.trim_matches([' ', '\t', '\r', '>']).is_empty())
    };
    let before = text[..place].strip_suffix('\n').unwrap_or_default();
    state.within == Within::Line
        || is_empty(text[place..].split('\n').next())
        || is_empty(before.rsplit('\n').next())
}

/// Whether more than spaces of a paragraph is behind a place in it, where `state` goes on.
fn goes_on(text: &str, place: usize, state: &State) -> bool {
    let widths = state.levels.iter().filter_map(|level| match level {
        Level::Quote => None,
        Level::Item { width, .. } => Some(*width),
    });
    let quotes = state.levels.len() - widths.clone().count();
    // With more spaces before it, a mark is a text.
    let most = 3 + widths.sum::<usize>();
    let is_begin = place == 0 || text[..place].ends_with('\n');
    let has_words = |(number, line): (usize, &str)| {
        let mut own = line;
        // A quote has its marks at the beginning of a line.
        for _ in (0..quotes).filter(|_| number > 0 || is_begin) {
            let rest = own.trim_start();
            if own.len() - rest.len() <= most {
                own = rest.strip_prefix('>').unwrap_or(own);
            }
        }
        !own.trim().is_empty()
    };
    let mut paragraphs = paragraphs_alone(text, LIMITS.words).into_iter();
    paragraphs.any(|own| {
        is_on_line(text, &own, place) && text[place..own.end].split('\n').enumerate().any(has_words)
    })
}

fn joined(text: &str, parts: &[Known]) -> Node {
    joined_with(text, parts, false)
}

fn joined_with(text: &str, parts: &[Known], is_loose: bool) -> Node {
    let values = values(parts);
    let mut whole = Node::column(Vec::new());
    for part in parts {
        let tree = draw(text, part, &values);
        let mut state = State::read(part.state.as_deref()).unwrap_or_default();
        if is_loose
            && matches!(state.leaf, Leaf::Words { .. })
            && !goes_on(text, part.start, &state)
        {
            // The next block is the first one in it.
            state.leaf = Leaf::Closed { is_after: true };
        }
        let is_loose = is_loose && (state.leaf != Leaf::Code || is_edge(text, part.start, &state));
        whole = if part.start == 0 {
            tree
        } else {
            join(&whole, &tree, &state.levels, &state, is_loose)
        };
    }
    whole
}

fn is_too_long(whole: &Node) -> bool {
    let last = whole.children().last();
    last.is_some_and(|last| last.content() == pleat_strings::markdown::TOO_LONG)
}

/// Where two trees are not the same, or nothing.
fn difference(shown: &Node, whole: &Node) -> Option<String> {
    let (own, other) = (shown.children(), whole.children());
    let inner = own.iter().zip(other).position(|(own, other)| own != other);
    match inner {
        Some(place) => {
            let inner = difference(&own[place], &other[place])?;
            Some(format!("{place}/{inner}"))
        }
        None if shown == whole => None,
        None => Some(format!(
            "{} children: {:.900}\n is not {}: {:.900}",
            own.len(),
            format!("{shown:?}"),
            other.len(),
            format!("{whole:?}")
        )),
    }
}

/// A long paragraph has cuts that can be seen.
fn is_exact(parts: &[Known]) -> bool {
    let states = parts.iter().map(|part| State::read(part.state.as_deref()));
    let is_visible = |state: Option<State>| {
        matches!(
            state,
            Some(State {
                leaf: Leaf::Words { .. },
                ..
            })
        )
    };
    !states.into_iter().any(is_visible)
}

/// Where the paragraphs of `text` are, which alone may have cuts that can be seen. A
/// table whose first line is too long is taken for one.
fn paragraphs(text: &str, words_limit: usize) -> Vec<Range<usize>> {
    let mut found = paragraphs_alone(text, words_limit);
    // The spaces at the end of their lines belong to them.
    let bytes = text.as_bytes();
    for own in &mut found {
        let rest = bytes[own.end..].iter();
        own.end += rest.take_while(|byte| matches!(byte, b' ' | b'\t')).count() + 1;
        own.end = own.end.min(bytes.len());
    }
    found
}

/// Those of [`paragraphs`] that are longer than the limit: only these are cut.
fn long_paragraphs(text: &str, words_limit: usize) -> Vec<Range<usize>> {
    let is_long = |own: &Range<usize>| {
        let words = text[own.clone()].trim_end_matches(['\r', '\n']).len();
        let rest = text[own.start + words..].bytes();
        let blanks = rest.take_while(|byte| matches!(byte, b' ' | b'\t'));
        words + blanks.count() > words_limit
    };
    let alone = paragraphs_alone(text, words_limit).into_iter();
    let all = alone.zip(paragraphs(text, words_limit));
    all.filter(|(alone, _)| is_long(alone))
        .map(|(_, own)| own)
        .collect()
}

/// The same without the spaces at their ends.
fn paragraphs_alone(text: &str, words_limit: usize) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut found = Vec::new();
    // The words of an item have no event of their own.
    let mut words: Option<Range<usize>> = None;
    let mut is_literal = false;
    for (event, range) in Parser::new_ext(text, tree::extensions()).into_offset_iter() {
        let is_table = |range: &Range<usize>| {
            let line = text[range.clone()].split('\n').next();
            let before = text[..range.start]
                .rfind('\n')
                .map_or(range.start, |end| range.start - end - 1);
            line.is_some_and(|line| before + line.len() + 1 > words_limit)
        };
        let is_block = match &event {
            Event::Start(Tag::Paragraph | Tag::Heading { .. }) => {
                found.push(range.clone());
                true
            }
            Event::Start(Tag::Table(_)) if is_table(&range) => {
                found.push(range.clone());
                true
            }
            Event::Start(tag) => !matches!(
                tag,
                Tag::Emphasis
                    | Tag::Strong
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }
            ),
            Event::End(tag) => !matches!(
                tag,
                TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image
            ),
            Event::Rule | Event::Html(_) => true,
            _ => false,
        };
        if is_block {
            found.extend(words.take());
        }
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => is_literal = true,
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => is_literal = false,
            _ => {}
        }
        let is_item = matches!(event, Event::Start(Tag::Item) | Event::TaskListMarker(_));
        if is_item {
            // Behind a tab, it has the end of the line before in its range.
            let ends = text[range.clone()].bytes();
            let ends = ends.take_while(|byte| matches!(byte, b'\r' | b'\n'));
            let start = range.start + ends.count();
            words = Some(start..start);
        } else if !is_block && !is_literal {
            let words = words.get_or_insert(range.clone());
            words.end = words.end.max(range.end);
        }
    }
    found.extend(words);
    found
}

/// A part that goes on as a paragraph where the document has none.
fn wrong_words(text: &str, parts: &[Known]) -> Option<String> {
    let paragraphs = long_paragraphs(text, LIMITS.words);
    let is_wrong = |part: &&Known| {
        let state = State::read(part.state.as_deref()).unwrap_or_default();
        let is_inside = |own: &Range<usize>| own.start < part.start && part.start < own.end;
        matches!(state.leaf, Leaf::Words { .. }) && !paragraphs.iter().any(is_inside)
    };
    let wrong = parts.iter().find(is_wrong)?;
    Some(format!("no long paragraph goes on at {}", wrong.start))
}

/// What the parts of `text` show in another way than the whole does, with cuts of this
/// distance.
fn mismatch(text: &str, limits: (usize, usize)) -> Option<String> {
    let parts = outline(text, limits, Vec::new());
    let whole = super::whole(text).unwrap_or_else(|| Node::text("nothing"));
    let wrong = wrong_words(text, &parts);
    if wrong.is_some() {
        return wrong;
    }
    // One tree has room for a part of a long document only.
    if !is_exact(&parts) || is_too_long(&whole) {
        return None;
    }
    let difference = difference(&joined(text, &parts), &whole)?;
    let cuts: Vec<_> = parts.iter().map(|part| (part.start, &part.state)).collect();
    Some(format!("{limits:?} {cuts:?}\n{text:?}\n{difference}"))
}

/// The same for a text with as few lines and characters as possible.
fn shortest_mismatch(text: &str, limits: (usize, usize)) -> Option<String> {
    shortest(text, |text| mismatch(text, limits))
}

/// What `find` finds in a text with as few lines and characters as possible.
fn shortest(text: &str, find: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut found = find(text)?;
    let mut text = text.to_owned();
    for is_line in [true, false] {
        let own = std::mem::take(&mut text);
        let mut pieces: Vec<&str> = if is_line {
            own.split_inclusive('\n').collect()
        } else {
            let letters = own.char_indices().map(|(place, _)| place);
            let ends = letters.chain([own.len()]);
            let ends: Vec<_> = ends
                .filter(|end| !(own[..*end].ends_with('\r') && own[*end..].starts_with('\n')))
                .collect();
            ends.windows(2).map(|ends| &own[ends[0]..ends[1]]).collect()
        };
        let mut count = pieces.len();
        while count > 0 {
            let mut at = 0;
            while at < pieces.len() {
                let mut fewer = pieces.clone();
                fewer.drain(at..(at + count).min(pieces.len()));
                if let Some(shorter) = find(&fewer.concat()) {
                    (found, pieces) = (shorter, fewer);
                } else {
                    at += count;
                }
            }
            count /= 2;
        }
        text = pieces.concat();
    }
    Some(found)
}

/// The parts of `text`, which show what the whole does.
fn same(text: &str, limits: (usize, usize)) -> Vec<Known> {
    if let Some(found) = shortest_mismatch(text, limits) {
        panic!("{found}");
    }
    outline(text, limits, Vec::new())
}

#[test]
fn a_state_is_read_as_it_was_written() {
    let item = Level::Item {
        mark: b')',
        width: 12,
        next: 1_000_000_000,
    };
    let bullet = Level::Item {
        mark: b'-',
        width: 2,
        next: 0,
    };
    let leaves = [
        Leaf::Closed { is_after: false },
        Leaf::Closed { is_after: true },
        Leaf::List(7),
        Leaf::Fence {
            mark: b'~',
            count: 4,
            indent: 2,
        },
        Leaf::Code,
        Leaf::Html(8),
        Leaf::Table(3),
        Leaf::Words { is_line: true },
        Leaf::Words { is_line: false },
    ];
    for levels in [
        vec![],
        vec![Level::Quote, item.clone(), bullet],
        vec![item; 8],
    ] {
        for leaf in leaves {
            for within in [Within::Nothing, Within::Line, Within::Opening, Within::End] {
                let state = State {
                    levels: levels.clone(),
                    leaf,
                    within,
                };
                let text = state.text();
                assert!(text.as_ref().is_none_or(|text| text.len() <= 256));
                assert_eq!(State::read(text.as_deref()), Some(state));
            }
        }
    }
    for wrong in ["x", "i", "i-", "i-3", "h9", "t-1", "\u{e9}", "f`3"] {
        assert_eq!(State::read(Some(wrong)), None, "{wrong}");
    }
}

/// The lines before a part open what goes on in it, and show nothing themselves.
#[test]
fn an_item_of_each_width_goes_on() {
    for (mark, most) in [(b'-', 8), (b'.', 17), (b')', 17)] {
        let least = if mark == b'-' { 2 } else { 3 };
        for width in least..=most {
            let state = State {
                levels: vec![Level::Item {
                    mark,
                    width,
                    next: 8,
                }],
                ..State::default()
            };
            let own = |spaces: usize| " ".repeat(spaces) + "# a\n";
            let addresses = HashMap::new();
            let draw = |text: &str| tree::draw(text, &state, &addresses, || false);
            let inside = draw(&own(width)).unwrap_or_else(|| Node::text(""));
            let list = &inside.children()[0];
            assert_eq!(
                list.children()[0].children()[1].children().len(),
                1,
                "{width}"
            );
            let outside = draw(&own((width - 1).min(3))).unwrap_or_else(|| Node::text(""));
            assert_eq!(outside.children().len(), 3, "{width}");
        }
    }
    for opening in HTML {
        assert!(opening.starts_with('<'));
    }
}

/// A text of what `line` writes for each item.
fn lines<T>(items: impl IntoIterator<Item = T>, line: impl Fn(T) -> String) -> String {
    let lines: Vec<_> = items.into_iter().map(line).collect();
    lines.concat()
}

/// Each kind of a long block is cut, and none of the cuts can be seen.
#[test]
fn a_long_block_is_cut_where_nobody_sees_it() {
    let list = |mark: &str| format!("{mark} item\n\n  more\n").repeat(200);
    let numbers = lines(7..307, |number| format!("{number}. a\n"));
    let nested = "- a\n".to_owned() + &"  - b\n    > c\n    > d\n\n".repeat(200) + "- e\n";
    let deep =
        "1.  a\n\n    ```\n".to_owned() + &"    code\n\n".repeat(600) + "    ```\n2.  b\n3.  c\n";
    for (text, state) in [
        ("a\n\n".repeat(500), "b"),
        ("# a\nb\n".repeat(500), "b"),
        (list("-"), "n"),
        (numbers, "n"),
        ("> a\n>\n".repeat(400), "q b"),
        ("> - a\n".repeat(400), "q n"),
        (
            "```rust\n".to_owned() + &"code\n\n".repeat(400) + "```\n\nend",
            "f`3:0",
        ),
        ("  ~~~~\n".to_owned() + &"   code\n".repeat(400), "f~4:2"),
        ("    code\n     more\n\n".repeat(200) + "end", "c"),
        (
            "<!-- a\n".to_owned() + &"b\n\n".repeat(400) + "-->\nc",
            "h4",
        ),
        ("<div>\n".to_owned() + &"b\n".repeat(400) + "\nc", "h8"),
        (
            "|a|b|\n|-|-|\n".to_owned() + &"|c|\n".repeat(400) + "\nd",
            "t2",
        ),
        (
            "> |a|b|\n> |-|-|\n".to_owned() + &"> |c|\n".repeat(400),
            "q t2",
        ),
        (nested, "i-2:0"),
        (deep, "i.4:2 f`3:0"),
        ("[a]: b\n".repeat(400), ""),
        (lines(0..400, |n| format!("[a{n}]: b\n")), ""),
    ] {
        let parts = same(&text, (BYTES, LINES));
        assert!(is_exact(&parts), "{text}");
        assert!(super::whole(&text).is_some_and(|whole| !is_too_long(&whole)));
        let has = |part: &Known| part.state.as_deref().unwrap_or_default().starts_with(state);
        let count = parts.iter().skip(1).filter(|part| has(part)).count();
        // Definitions with the same name are no parts of their own.
        let least = if text.starts_with("[a]") { 0 } else { 3 };
        assert!(count >= least, "{state}: {count} in {text}");
        if least > 0 {
            let longest = parts.iter().map(|part| part.part.length).max();
            assert!(longest <= Some(4_096), "{state}: {longest:?}");
        }
    }
}

/// A line of code or HTML that is too long for one part goes on as what it is.
#[test]
fn a_long_line_of_a_literal_block_goes_on() {
    let long = "a".repeat(40_000);
    let words = "words  ".repeat(6_000);
    let marks = "`".repeat(40_000);
    let spaces = " ".repeat(40_000);
    let ends = "a".repeat(32_766) + "-->";
    for (text, state) in [
        (format!("```\n{long}\n```\n\n# b\n"), "f`3:0 m"),
        (format!("```\n{words}\n```\n\n# b\n"), "f`3:0 m"),
        (format!("~~~\n{marks}\n~~~\n# b\n"), "f~3:0 m"),
        (format!("```\n{marks}a\nb\n```\n# b\n"), "f`3:0 m"),
        (format!("```\n``` {long}\n```\n# b\n"), "f`3:0 m"),
        (
            format!("```\n{}\n```\n# b\n", "a".repeat(32_766)),
            "f`3:0 m",
        ),
        (format!("a\n\n```\nb\n{long}\n  c\n```\n# b\n"), "f`3:0 m"),
        (
            format!("> ```\n> {long}\n> ```\n>\n> # b\n\nc"),
            "q f`3:0 m",
        ),
        (
            format!("a\n\n> b\n> ```\n> {long}\n> ```\n>\n> # b\n"),
            "q f`3:0 m",
        ),
        (format!("- ```\n  {long}\n  ```\n- # b\n"), "i-2:0 f`3:0 m"),
        (format!("    {long}\n    b\n\n# b\n"), "c m"),
        (format!("- b\n\n      {long}\n\n- # b\n"), "i-2:0 c m"),
        (format!("<script>{long}</script>\n\n# b\n"), "h1 m"),
        (format!("<!--\n{long}\n\n-->\n# b\n"), "h4 m"),
        (format!("<!--\n{ends}\n# b\n"), "h4 m"),
        (format!("<div>{long}\n\n# b\n"), "h8 m"),
        (format!("```\n{}```\n\n# b\n", "\n".repeat(40_000)), "f`3:0"),
        // What ends the block is before the cut.
        (format!("```\nx\n```{spaces}\n# b\n"), "f`3:0 e"),
        (format!("```\nx\n{marks}\n# b\n"), "f`3:0 e"),
        (format!("```\nx\n```{spaces}\n\n# b\n"), "f`3:0 e"),
        (
            format!("> ~~~\n> x\n>   ~~~{spaces}\n> # b\n\nc"),
            "q f~3:0 e",
        ),
        (
            format!("- ```\n  x\n  ```{spaces}\n- # b\n"),
            "i-2:0 f`3:0 e",
        ),
        (format!("<!-- a\n-->{spaces}\n# b\n"), "h4 e"),
        (format!("<!-- a -->{long}\n# b\n"), "h4 e"),
        (format!("> <pre>\n> </pre>{words}\n> # b\n"), "q h0 e"),
        (format!("<!A b>{words}\n# b\n"), "h6 e"),
        // And here it only looks so.
        (format!("```\nx\n```{spaces}c\n```\n# b\n"), "f`3:0 m"),
        (format!("```\nx\n    ```{spaces}\n```\n# b\n"), "f`3:0 m"),
        (format!("```\nx\n```{spaces}\t\n```\n# b\n"), "f`3:0 m"),
        (format!("<pre>\n</PRE>{long}\n</pre>\n# b\n"), "h0 m"),
    ] {
        let start: String = text.chars().take(20).collect();
        let parts = outline(&text, (BYTES, LINES), Vec::new());
        assert_eq!(wrong_words(&text, &parts), None, "{start:?}");
        assert!(is_exact(&parts), "{start:?}");
        let whole = super::whole(&text).unwrap_or_else(|| Node::text("nothing"));
        assert!(!is_too_long(&whole), "{start:?}");
        // The text of a difference would be too long to read.
        let states: Vec<_> = parts.iter().map(|part| (part.start, &part.state)).collect();
        assert!(joined(&text, &parts) == whole, "{start:?} {states:?}");
        let has_state = |part: &Known| part.state.as_deref() == Some(state);
        assert!(parts.iter().any(has_state), "{start:?}");
        assert!(parts.iter().all(|part| part.part.length <= 65_536));
    }
}

/// The same for a line of spaces, for tabs, and for ends of lines with two characters.
#[test]
fn a_long_line_with_spaces_goes_on() {
    let spaces = " ".repeat(40_000);
    let long = "a".repeat(40_000);
    let lines = [
        spaces.clone(),
        format!("{spaces}a"),
        format!("a{spaces}"),
        format!("a{spaces}b"),
        format!("   ```{spaces}a"),
        "\t".repeat(40_000),
        format!("\t{long}"),
        format!("  {long}"),
    ];
    let mut texts = Vec::new();
    for line in &lines {
        texts.push(format!("```\n{line}\n```\n\n# b\n"));
        texts.push(format!("```\nc\n{line}\nd\n```\n\n# b\n"));
        texts.push(format!("<!--\n{line}\n-->\n# b\n"));
        texts.push(format!("> ```\n> {line}\n> ```\n>\n> # b\n\nc"));
        texts.push(format!("> c\n>\n> ```\n>\t{line}\n> ```\n>\n> # b\n\nc"));
        texts.push(format!("> c\n>\n>\t```\n>\t{line}\n>\t```\n>\n> # b\n\nc"));
        texts.push(format!("- ```\n  {line}\n  ```\n\n- # b\n"));
        texts.push(format!("- c\n\n  ```\n\t{line}\n  ```\n\n- # b\n"));
        texts.push(format!("- c\n\n\t```\n\t{line}\n\t```\n\n- # b\n"));
        texts.push(format!("- > ```\n  > {line}\n  > ```\n\n- # b\n"));
        texts.push(format!(">\t```\n> {line}\n> ```\n> # b\n"));
        texts.push(format!("- >\t ```\n  > {line}\n  > ```\n\n- # b\n"));
        texts.push(format!("> - ```\n>   {line}\n>   ```\n>\n> - # b\n"));
    }
    // Lines without the spaces of their item, and ones with only a space.
    texts.push(format!("- ```\n  c\n{}  ```\n- # b\n", "\n".repeat(40_000)));
    texts.push(format!("```\nc\n{}```\n# b\n", " \n".repeat(20_000)));
    let ends: Vec<_> = texts
        .iter()
        .map(|text| text.replace('\n', "\r\n"))
        .collect();
    let mut wrong = Vec::new();
    for text in texts.iter().chain(&ends) {
        let name = |text: &str| {
            let mut short = text.to_owned();
            for run in [" ", "a", "\t", "\r\n", "\n", " \n", " \r\n"] {
                short = short
                    .replace(&run.repeat(1_000), "")
                    .replace(&run.repeat(20), "");
            }
            short
        };
        let parts = outline(text, (BYTES, LINES), Vec::new());
        let whole = super::whole(text).unwrap_or_else(|| Node::text("nothing"));
        assert!(!is_too_long(&whole), "{:?}", name(text));
        if let Some(words) = wrong_words(text, &parts) {
            wrong.push(format!("{:?}: {words}", name(text)));
        } else if joined(text, &parts) != whole {
            let states: Vec<_> = parts.iter().map(|part| (part.start, &part.state)).collect();
            wrong.push(format!("{:?}: {states:?}", name(text)));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Spaces at the beginning or the end of indented code do not belong to it, so a part
/// loses some. All else is there, and what follows is not code.
#[test]
fn indented_code_with_a_long_line_of_spaces_goes_on() {
    let spaces = " ".repeat(40_000);
    for (code, count) in [
        (format!("    {spaces}a"), 1),
        (format!("    a{spaces}b"), 2),
        (format!("    a\n    {spaces}\n    b"), 2),
        (format!("    a\n{}    b", "\n".repeat(40_000)), 2),
        (format!("\ta{spaces}\n\tb"), 2),
    ] {
        for end in ["\n", "\r\n"] {
            let text = format!("{code}\n\n# end\n").replace('\n', end);
            let parts = outline(&text, (BYTES, LINES), Vec::new());
            assert_eq!(wrong_words(&text, &parts), None);
            let mut shown = String::new();
            let mut last = None;
            for part in &parts {
                let tree = draw(&text, part, &HashMap::new());
                let mut open = vec![&tree];
                while let Some(node) = open.pop() {
                    shown.push_str(node.content());
                    open.extend(node.children().iter().rev());
                }
                last = tree.children().last().cloned();
            }
            shown.retain(|letter| !letter.is_whitespace());
            assert_eq!(shown, format!("{}end", &"ab"[..count]));
            let heading = super::whole("# end").map(|tree| tree.children()[0].clone());
            assert_eq!(last, heading);
        }
    }
}

/// Random documents of the examples of the suite and of long blocks.
fn document(damage: &mut Damage, examples: &[(String, String)]) -> String {
    let count = 1 + damage.below(12);
    let mut text = String::new();
    for _ in 0..count {
        let example = &examples[damage.below(examples.len())].0;
        let repeated = 1 + damage.below(4) / 3 * damage.below(30);
        let before = ["", "", "", "> ", "- ", "  ", "    ", "1. "][damage.below(8)];
        for _ in 0..repeated {
            for line in example.split_inclusive('\n') {
                text.push_str(before);
                text.push_str(line);
            }
        }
        text.push_str(["", "\n", "\n\n"][damage.below(3)]);
    }
    text
}

fn limits(damage: &mut Damage) -> (usize, usize) {
    let bytes = [1, 20, 100, BYTES][damage.below(4)];
    (bytes, [1, 3, LINES][damage.below(3)])
}

#[test]
fn the_parts_of_each_example_show_the_whole() {
    let examples = examples(include_str!("../../tests/commonmark-0.31.2.txt"));
    let mut cuts = HashSet::new();
    for (source, _) in &examples {
        for limits in [(1, 1), (20, 2), (BYTES, LINES)] {
            for part in same(source, limits) {
                cuts.extend(part.state.and_then(|state| state.chars().next()));
            }
        }
    }
    // Each kind of a cut is there, but an example is too short for one in an item.
    for kind in "bqnfch".chars() {
        assert!(cuts.contains(&kind), "{kind} in {cuts:?}");
    }
}

#[test]
fn the_parts_of_random_documents_show_the_whole() {
    let examples = examples(include_str!("../../tests/commonmark-0.31.2.txt"));
    let (mut visible, mut too_long, mut wrong) = (0, 0, Vec::new());
    for seed in 0..3_000 {
        let mut damage = Damage::new(seed, &["> ", "- ", "\n", "    ", "```\n", "|"]);
        let text = document(&mut damage, &examples);
        let text = if seed % 4 == 0 {
            damage.text(&text)
        } else {
            text
        };
        let limits = limits(&mut damage);
        visible += usize::from(!is_exact(&outline(&text, limits, Vec::new())));
        too_long += usize::from(super::whole(&text).is_some_and(|whole| is_too_long(&whole)));
        wrong.extend(shortest_mismatch(&text, limits));
        assert!(wrong.len() < 5, "{}", wrong.join("\n\n"));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    // The rules leave out few of them.
    assert!(visible + too_long < 300, "{visible} {too_long}");
}

/// What a comparison of the parts with the whole says.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    /// The parts show the same tree.
    Same,
    /// A paragraph was cut, and the parts show its text, and all else as it is.
    SameText,
    /// A limit that `docs/abi/api-0.4.md` names, so it is not compared.
    Limit,
    Wrong(String),
}

/// Where a cut can be seen though no paragraph is there, or where the text of a paragraph
/// is not the one that it shows: the limits of the forced cuts.
fn blocks_with_limits(text: &str, limits: Limits) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    let parser = Parser::new_ext(text, tree::extensions());
    let definitions = parser.reference_definitions().iter();
    let blanks = |own: &Range<usize>| {
        let rest = text[own.end..].bytes();
        rest.take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
            .count()
            + 2
    };
    let paragraphs = paragraphs(text, limits.words);
    // One in a quote or an item has no place before it or after it.
    let all: Vec<_> = definitions.map(|(_, link)| link.span.clone()).collect();
    let mut found: Vec<_> = all
        .iter()
        .map(|span| {
            let end = span.end + blanks(span);
            let marks = |at: usize| at - text[..at].rfind('\n').map_or(0, |end| end + 1);
            // Nor has a text below it, without the marks of the quote or the item, or with
            // marks of its own that can be a block.
            let is_below = |own: &&Range<usize>| {
                let between = text.get(span.end..own.start).unwrap_or("\n\n");
                let is_word = text[own.start..].starts_with(char::is_alphabetic);
                let is_less = marks(own.start) != marks(span.start) || !is_word;
                between.matches('\n').count() == 1 && is_less
            };
            let below = paragraphs.iter().find(is_below);
            span.start..below.map_or(end, |own| own.end)
        })
        .filter(|own| {
            // The next place is behind the empty lines after it.
            let begin = text[..own.start].rfind('\n').map_or(0, |end| end + 1);
            let end = text.ceil_char_boundary(own.end);
            let blanks = text[end..].bytes().take_while(u8::is_ascii_whitespace);
            end + blanks.count() - begin > limits.part
                || levels(text).iter().any(|level| level.contains(&own.start))
        })
        .collect();
    let events: Vec<_> = parser.into_offset_iter().collect();
    for (number, (event, own)) in events.iter().enumerate() {
        let (event, own) = (event.clone(), own.clone());
        let line = text[own.clone()].split('\n').next().unwrap_or_default();
        let is_limit = match event {
            Event::Start(Tag::Table(_)) => {
                let before = text[..own.start]
                    .rfind('\n')
                    .map_or(own.start, |end| own.start - end - 1);
                let two: Vec<_> = text[own.start - before..].split('\n').take(2).collect();
                before + line.len() + 1 > limits.words || two.concat().len() + 2 > limits.part
            }
            Event::Start(Tag::TableRow) => line.len() > limits.part,
            // A tag that ends on its line begins no block of HTML before its end.
            Event::Start(Tag::HtmlBlock) => {
                let after = format!("a\n{line}");
                let is_block = |event| event == Event::Start(Tag::HtmlBlock);
                line.len() > limits.part && !Parser::new(&after).any(is_block)
            }
            // Its marks are the block.
            Event::Rule => own.len() > limits.part,
            Event::Start(Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Fenced(_))) => {
                let mark = text[own.start..].chars().next();
                let marks = line.chars().take_while(|letter| Some(*letter) == mark);
                // Also with what is before it on the line that ends it, and two ends of a line.
                // That line has nothing of the code, whose text comes next.
                let code = events[number + 1..].iter();
                let code = code.take_while(|(event, _)| matches!(event, Event::Text(_)));
                let end = code.last().map_or(own.start, |(_, code)| code.end);
                let last = text[end..own.end].trim_end().rsplit('\n').next();
                let before = last.and_then(|last| last.find(mark?)).unwrap_or(0);
                before + marks.count() + 4 > limits.part
            }
            Event::Start(Tag::Heading { .. }) => own.len() > limits.words,
            // Cut behind a quotation mark, it is the title of a definition before it.
            Event::Start(Tag::Paragraph) if line.starts_with(['"', '\'', '(']) => {
                let is_before = |other: &&Range<usize>| other.end <= own.start;
                let before = all.iter().filter(is_before).max_by_key(|other| other.end);
                before.is_some_and(|other| text[other.end..own.start].trim_ascii().is_empty())
            }
            _ => false,
        };
        if is_limit {
            found.push(own);
        }
    }
    found
}

/// Whether something else goes on at a place than a definition without a place before it:
/// one in a quote or an item, or one of a name that is defined before.
fn is_known_definition(text: &str, start: usize, limits: Limits) -> bool {
    use pulldown_cmark::{Event, Parser, Tag};
    let blanks = text[start..]
        .chars()
        .take_while(|own| own.is_whitespace() || *own == '>');
    let start = start + blanks.map(char::len_utf8).sum::<usize>();
    let is_block = |event: &Event| {
        matches!(
            event,
            Event::Rule | Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Table(_))
        )
    };
    let parser = Parser::new_ext(text, tree::extensions());
    let known = parser.reference_definitions().iter();
    let known: Vec<_> = known.map(|(_, link)| link.span.clone()).collect();
    let is_known = known
        .iter()
        .any(|own| own.contains(&start) && own.len() + 2 <= limits.part)
        && !levels(text).iter().any(|level| level.contains(&start));
    let mut blocks = parser
        .into_offset_iter()
        .filter(|(event, _)| is_block(event));
    is_known
        || blocks.any(|(_, own)| own.contains(&start))
        || paragraphs(text, limits.words)
            .iter()
            .any(|own| own.contains(&start))
}

/// Whether the last line of `text`, which goes on, is a block without the rest of it: a rule,
/// the line below a heading, or a fence. No place is before it if it is the first one of a
/// part.
fn is_block_of_its_own(text: &str) -> bool {
    use pulldown_cmark::{Event, Parser, Tag};
    let line = text.rsplit('\n').next().unwrap_or_default();
    let marks = |own: char| own.is_ascii_digit() || " \t>-+*.)".contains(own);
    let own = line.trim_start_matches([' ', '\t', '>']);
    [own, line.trim_start_matches(marks), &format!("a\n{own}")]
        .iter()
        .any(|own| {
            let is_block = |event: Event| {
                matches!(
                    event,
                    Event::Rule
                        | Event::Start(Tag::CodeBlock(_) | Tag::Heading { .. } | Tag::HtmlBlock)
                )
            };
            Parser::new(own).any(is_block)
        })
}

/// Where the quotes and items of a text are.
fn levels(text: &str) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    let is_level = |event: &Event| matches!(event, Event::Start(Tag::BlockQuote(_) | Tag::Item));
    let blocks = Parser::new_ext(text, tree::extensions()).into_offset_iter();
    let levels = blocks.filter(|(event, _)| is_level(event));
    levels.map(|(_, own)| own).collect()
}

/// Whether a text can look other than it is written.
fn has_marks(text: &str) -> bool {
    text.contains(MARKS)
}

const MARKS: [char; 11] = ['`', '*', '_', '[', ']', '<', '&', '\\', '~', '!', '|'];

/// Whether a place is in a block or before it on its first line.
fn is_on_line(text: &str, own: &Range<usize>, place: usize) -> bool {
    let line = text[..own.start].rfind('\n').map_or(0, |end| end + 1);
    line <= place && place < own.end
}

/// Whether the cut at `start`, where `state` goes on, is one of the limits that
/// `docs/abi/api-0.4.md` names. `blocks` are those of [`blocks_with_limits`].
fn is_limit(
    text: &str,
    start: usize,
    state: &State,
    blocks: &[Range<usize>],
    limits: Limits,
) -> bool {
    let is_words = matches!(state.leaf, Leaf::Words { .. });
    if (is_words || state.within != Within::Nothing)
        && blocks.iter().any(|own| is_on_line(text, own, start))
    {
        return true;
    }
    let before = text[..start].rsplit('\n').next().unwrap_or_default();
    let line = text[start..].split('\n').next().unwrap_or_default();
    let is_mark = |own: char| own.is_ascii_digit() || " \t\r\n>-+*.)".contains(own);
    let is_empty = before.trim_matches(is_mark).is_empty();
    // Spaces alone are no part of indented code, and an empty line ends some HTML.
    if matches!(state.leaf, Leaf::Code | Leaf::Html(8)) && state.within == Within::Line {
        return is_empty;
    }
    // Long empty lines in a quote or an item have no place.
    let mut levels = levels(text).into_iter();
    let is_in_level = levels.any(|level| level.start < start && start < level.end);
    let is_closed = matches!(state.leaf, Leaf::Closed { .. }) && state.levels.is_empty();
    if is_closed && is_in_level {
        // Nor has a definition, whose length counts too.
        let parser = pulldown_cmark::Parser::new_ext(text, tree::extensions());
        let blank = |own: &char| own.is_whitespace() || *own == '>';
        let before = text[..start].chars().rev().take_while(blank).count();
        let after = text[start..].chars().take_while(blank).count();
        let mut definitions = parser.reference_definitions().iter();
        let own = definitions.find(|(_, link)| link.span.start == start + after);
        let is_long = own.is_some_and(|(_, link)| {
            let rest = text[link.span.end..].chars().take_while(blank).count();
            before + after + link.span.len() + rest >= limits.part - limits.words
        });
        return is_long || line.trim_matches([' ', '\t', '\r', '>']).is_empty();
    }
    let blanks = text[..start].chars().rev().take_while(|own| is_mark(*own));
    let blanks = blanks.chain(text[start..].chars().take_while(|own| is_mark(*own)));
    let is_long = blanks.count() >= limits.part - limits.words;
    is_words && (is_empty && is_long && is_in_level || is_block_of_its_own(&text[..start]))
}

/// Compares the parts of these sizes with the whole.
fn compare(text: &str, sizes: Sizes) -> Found {
    compare_parts(text, &outline(text, sizes, Vec::new()), sizes)
}

fn compare_parts(text: &str, parts: &[Known], sizes: Sizes) -> Found {
    let whole = super::whole(text).unwrap_or_else(|| Node::text("nothing"));
    let paragraphs = paragraphs(text, sizes.limits.words);
    let limits = blocks_with_limits(text, sizes.limits);
    let long = long_paragraphs(text, sizes.limits.words);
    let mut is_same = true;
    for part in parts {
        let state = State::read(part.state.as_deref()).unwrap_or_default();
        if is_limit(text, part.start, &state, &limits, sizes.limits) {
            return Found::Limit;
        }
        let line = text[part.start..].split('\n').next().unwrap_or_default();
        is_same &= state.leaf != Leaf::Code || !is_edge(text, part.start, &state);
        if !matches!(state.leaf, Leaf::Words { .. }) {
            continue;
        }
        is_same = false;
        let is_inside = |own: &Range<usize>| is_on_line(text, own, part.start);
        let mut paragraphs = paragraphs.iter().filter(|own| is_inside(own));
        let Some(paragraph) = paragraphs.next() else {
            // The spaces at the end of a line are no words.
            if line.trim_matches([' ', '\t', '\r', '>']).is_empty() {
                continue;
            }
            if !is_known_definition(text, part.start, sizes.limits) {
                return Found::Limit;
            }
            let states: Vec<_> = parts.iter().map(|part| (part.start, &part.state)).collect();
            let place = part.start;
            return Found::Wrong(format!(
                "no paragraph goes on at {place}: {states:?}\n{sizes:?}\n{text:?}"
            ));
        };
        if !long.contains(paragraph) && goes_on(text, part.start, &state) {
            let place = part.start;
            return Found::Wrong(format!(
                "a short paragraph is cut at {place}: {sizes:?}\n{text:?}"
            ));
        }
        if has_marks(&text[paragraph.clone()]) {
            // No tree says how a cut mark looks, but the same text without them does.
            let own = text[paragraph.clone()].replace(MARKS, "x");
            let (before, after) = (&text[..paragraph.start], &text[paragraph.end..]);
            return compare(&format!("{before}{own}{after}"), sizes);
        }
    }
    if is_too_long(&whole) {
        return Found::Limit;
    }
    let states = || -> Vec<_> { parts.iter().map(|part| (part.start, &part.state)).collect() };
    // Only the paragraphs that are cut may look otherwise.
    let shown = settled(&joined_with(text, parts, true), &whole);
    match difference(&shown, &whole) {
        None if is_same => Found::Same,
        None => Found::SameText,
        Some(found) => Found::Wrong(format!("{sizes:?} {:?}\n{text:?}\n{found}", states())),
    }
}

/// The same, also if the parts are none that Pleat takes or that can be joined.
fn compared(text: &str, sizes: Sizes) -> Found {
    let compare = std::panic::catch_unwind(|| compare(text, sizes));
    compare.unwrap_or_else(|error| {
        let text_of = error.downcast_ref::<&str>().map(ToString::to_string);
        let error = error.downcast_ref::<String>().cloned().or(text_of);
        let parts = std::panic::catch_unwind(|| outline(text, sizes, Vec::new()));
        let parts = parts.unwrap_or_default();
        let states: Vec<_> = parts.iter().map(|part| (part.start, &part.state)).collect();
        Found::Wrong(format!("no tree: {error:?} {sizes:?} {states:?}\n{text:?}"))
    })
}

/// The sizes with which each short text has all kinds of forced cuts.
fn tiny() -> Vec<Sizes> {
    let mut all = Vec::new();
    for (words, part) in [(8, 32), (8, 64), (16, 64), (13, 52)] {
        for (bytes, lines) in [(1, 1), (20, 2), (BYTES, LINES)] {
            all.push(Sizes {
                bytes,
                lines,
                limits: Limits { words, part },
            });
        }
    }
    all
}

/// A document of blocks with long lines, in quotes and items.
fn long_lines(damage: &mut Damage) -> String {
    let levels = [
        ("> ", "> "),
        (">", ">"),
        (">\t", ">\t"),
        (">\t", "> "),
        ("- ", "  "),
        ("- ", "\t"),
        ("-   ", "    "),
        ("1. ", "   "),
        ("-\t", "\t"),
    ];
    let mut text = String::new();
    let is_long_end = damage.below(3) == 0;
    for _ in 0..=damage.below(3) {
        let count = damage.below(6) / 2;
        let own: Vec<_> = (0..count)
            .map(|_| levels[damage.below(levels.len())])
            .collect();
        let first: String = own.iter().map(|own| own.0).collect();
        let next: String = own.iter().map(|own| own.1).collect();
        for line in 0..=damage.below(8) {
            text.push_str(if line == 0 { &first } else { &next });
            for _ in 0..=damage.below(3) {
                let atoms = [
                    "```",
                    "```",
                    "```",
                    "~~~",
                    "~~~~",
                    "    ",
                    "\t",
                    "<!--",
                    "-->",
                    "<pre>",
                    "</pre>",
                    "<div>",
                    "<?",
                    "?>",
                    "<![CDATA[",
                    "]]>",
                    "[a]: b",
                    "|a|b|",
                    "|-|-|",
                    "> ",
                    "- ",
                    "a",
                    "\u{e9}",
                    "# ",
                    "",
                ];
                text.push_str(atoms[damage.below(atoms.len())]);
                if damage.below(3) == 0 {
                    let runs = [" ", " ", "\t", "a", "`", "~", "\u{5b57}", "\u{e9} ", "a b "];
                    let run = runs[damage.below(runs.len())];
                    text.push_str(&run.repeat(damage.below(50)));
                }
            }
            text.push_str(if is_long_end { "\r\n" } else { "\n" });
        }
        text.push_str(["", "\n", "# end\n"][damage.below(3)]);
    }
    // Only the first definition of a name is known.
    let mut own = text.split("[a]");
    let mut text = own.next().unwrap_or_default().to_owned();
    for (number, own) in own.enumerate() {
        text.push_str("[a");
        text.push_str(&number.to_string());
        text.push(']');
        text.push_str(own);
    }
    text
}

fn all_same(texts: impl IntoIterator<Item = String>) -> [usize; 3] {
    let mut counts = [0; 3];
    let mut wrong = Vec::new();
    for text in texts {
        for sizes in tiny() {
            match compared(&text, sizes) {
                Found::Same => counts[0] += 1,
                Found::SameText => counts[1] += 1,
                Found::Limit => counts[2] += 1,
                Found::Wrong(_) => {
                    wrong.extend(shortest(&text, |text| match compared(text, sizes) {
                        Found::Wrong(found) => Some(found),
                        _ => None,
                    }));
                    break;
                }
            }
        }
        assert!(wrong.len() < 12, "{}", wrong.join("\n\n"));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    counts
}

/// The comparison takes no cut that a limit does not allow, and nothing else that changed.
#[test]
fn a_comparison_finds_a_wrong_cut() {
    let sizes = tiny()[0];
    let known = |text: &str, cuts: &[(usize, &str)]| {
        let ends = cuts.iter().map(|cut| cut.0).skip(1).chain([text.len()]);
        let parts = cuts.iter().zip(ends).map(|((start, state), end)| {
            let (defines, uses) = names::of_part(&text[*start..end], &State::default());
            let state = (*start > 0).then(|| (*state).to_owned());
            let part = Part {
                length: (end - start) as u64,
                seen: text.len() as u64 + 1,
                state: None,
                defines,
                uses,
            };
            Known {
                start: *start,
                state,
                part,
            }
        });
        compare_parts(text, &parts.collect::<Vec<_>>(), sizes)
    };
    let is_wrong = |found| matches!(found, Found::Wrong(_));
    // One of six letters is not cut, and one of twelve is.
    assert!(is_wrong(known("abcdef", &[(0, ""), (3, "w")])));
    assert_eq!(known("abcdefghijkl", &[(0, ""), (8, "w")]), Found::SameText);
    // The block after it has to be the same: here a space before it is missing.
    let text = "abcdefghijkl\n\n# b\n\nc";
    let right = [(0, ""), (8, "w"), (14, "b"), (19, "b")];
    assert_eq!(known(text, &right), Found::SameText);
    let wrong = [(0, ""), (8, "w"), (14, "b"), (19, "c")];
    assert!(is_wrong(known(text, &wrong)));
    // A mark at the end of a line of code does not end a fence, so no limit allows this cut.
    let text = format!("~~~\n{}~", "a".repeat(30));
    assert!(is_wrong(known(&text, &[(0, ""), (12, "w")])));
}

/// With limits of some bytes, each example has the cuts that only long lines have else.
#[test]
fn the_examples_with_forced_cuts_show_the_whole() {
    let examples = examples(include_str!("../../tests/commonmark-0.31.2.txt"));
    let texts = examples.iter().flat_map(|(source, _)| {
        let source = source.replace("\r\n", "\n");
        [source.replace('\n', "\r\n"), source]
    });
    let [same, text, limit] = all_same(texts);
    // The limits leave out few of them.
    assert!(limit * 25 < same + text, "{same} {text} {limit}");
}

#[test]
fn random_documents_with_forced_cuts_show_the_whole() {
    let documents = || (0..1_000).map(|seed| long_lines(&mut Damage::new(seed, &["a"])));
    let [same, text, limit] = all_same(documents());
    assert!(limit * 4 < same + text, "{same} {text} {limit}");
    // Each kind of a cut inside a line is there.
    let mut cuts = HashSet::new();
    for text in documents().take(200) {
        for part in outline(&text, tiny()[0], Vec::new()) {
            cuts.extend(part.state.and_then(|state| state.chars().next_back()));
        }
    }
    for kind in "blwmoe".chars() {
        assert!(cuts.contains(&kind), "{kind} in {cuts:?}");
    }
}

/// After each edit, the parts show what those of a new outline do.
#[test]
fn forced_cuts_after_edits_show_the_whole() {
    let mut count = 0;
    for seed in 0..200 {
        let mut damage = Damage::new(seed, &["a"]);
        let mut text = long_lines(&mut damage);
        let all = tiny();
        let sizes = all[damage.below(all.len())];
        let mut parts = outline(&text, sizes, Vec::new());
        for step in 0..20 {
            let start = text.floor_char_boundary(damage.below(text.len() + 1));
            let end = text.floor_char_boundary(start + damage.below(3) / 2 * damage.below(12));
            // A line has the same end as before.
            let is_cut = |at: usize| text[..at].ends_with('\r') && text[at..].starts_with('\n');
            let start = start - usize::from(is_cut(start));
            let end = end + usize::from(is_cut(end));
            let new = [
                "", "a", " ", "\n", "\r\n", "\n\n", "> ", "- ", "```", "\n```\n", "    ", "-->",
                "<!--",
            ];
            let new = new[damage.below(new.len())];
            edit(&mut text, &mut parts, start..end.max(start), new);
            parts = outline(&text, sizes, parts);
            match compared(&text, sizes) {
                Found::Limit => continue,
                Found::Wrong(found) => panic!("seed {seed}, step {step}: {found}"),
                Found::Same | Found::SameText => {}
            }
            count += 1;
            let fresh = outline(&text, sizes, Vec::new());
            let shown = |parts: &[Known]| joined_with(&text, parts, true);
            // Parts of another text cannot be joined.
            let own = std::panic::catch_unwind(|| shown(&parts)).ok();
            let new = std::panic::catch_unwind(|| shown(&fresh)).ok();
            let states = |parts: &[Known]| -> Vec<_> {
                let states = parts.iter().map(|part| (part.start, part.state.clone()));
                states.collect()
            };
            let is_same = match (&own, &new) {
                (Some(own), Some(new)) => {
                    // Only one of them can have a cut in a line of code.
                    let own = settled(own, new);
                    own == settled(new, &own)
                }
                _ => own == new,
            };
            assert!(
                is_same,
                "seed {seed}, step {step}, {sizes:?}\n{:?}\n{:?}\n{text:?}",
                states(&parts),
                states(&fresh)
            );
        }
    }
    assert!(count > 1_000, "{count}");
}

/// Changes the text and forgets the parts that saw it.
fn edit(text: &mut String, parts: &mut Vec<Known>, range: Range<usize>, new: &str) {
    let removed = range.len();
    text.replace_range(range.clone(), new);
    parts.retain_mut(|part| {
        if part.start + size(part.part.seen) <= range.start {
            return true;
        }
        let is_after = if removed == 0 {
            part.start > range.start
        } else {
            part.start >= range.end
        };
        if is_after {
            part.start = part.start - removed + new.len();
        }
        is_after
    });
}

/// After each edit, the view is the one that a new outline gives.
#[test]
fn the_parts_after_edits_show_the_whole() {
    let examples = examples(include_str!("../../tests/commonmark-0.31.2.txt"));
    for seed in 0..100 {
        let mut damage = Damage::new(seed, &["a"]);
        let mut text = document(&mut damage, &examples);
        let limits = limits(&mut damage);
        let mut parts = outline(&text, limits, Vec::new());
        for step in 0..20 {
            // Several places, one after the other.
            for _ in 0..=damage.below(3) {
                let start = text.floor_char_boundary(damage.below(text.len() + 1));
                let end = text.floor_char_boundary(start + damage.below(3) / 2 * damage.below(40));
                let new = [
                    "",
                    "a",
                    "\n",
                    "\n\n",
                    "> ",
                    "- ",
                    "```\n",
                    "\n```\n",
                    "    ",
                    "|",
                    "[foo]: x\n",
                    "<!--",
                    "-->",
                    "# ",
                    "\n[foo]\n",
                    "1. ",
                    "===\n",
                    "\n|-|\n",
                ];
                let new = new[damage.below(new.len())];
                edit(&mut text, &mut parts, start..end.max(start), new);
            }
            parts = outline(&text, limits, parts);
            let fresh = outline(&text, limits, Vec::new());
            let (shown, expected) = (joined(&text, &parts), joined(&text, &fresh));
            let places = |parts: &[Known]| -> Vec<_> {
                let places = parts.iter().map(|part| (part.start, part.state.clone()));
                places.collect()
            };
            let (known, new) = (places(&parts), places(&fresh));
            assert_eq!(
                difference(&shown, &expected),
                None,
                "seed {seed}, step {step}, {limits:?}\n{known:?}\n{new:?}\n{text:?}"
            );
            let wrong = shortest_mismatch(&text, limits);
            assert!(
                wrong.is_none(),
                "seed {seed}, step {step}: {}",
                wrong.unwrap_or_default()
            );
        }
    }
}

/// The parser reads only a small part of a long document.
#[test]
fn the_lines_alone_show_most_places() {
    let words = "words ".repeat(50);
    let text = format!(
        "# a\n\n{words}\nmore\n\n- b\n- c\n\n{words}\n\n```\n\nd\n\n```\n\n<div>\n\n</div>\n\n"
    )
    .repeat(2_000);
    let limits = (BYTES, LINES);
    let start = PartPlace {
        offset: 0,
        state: Some("b".to_owned()),
    };
    let answer = ask(&text, &start, limits, &[]);
    let length: u64 = answer.iter().map(|part| part.length).sum();
    assert!(length > 250_000, "{length} bytes in {} parts", answer.len());
    // What is not sure ends the look.
    for (text, count) in [
        ("a\n\nb\n\n c\n\n- d\n\n1. e\n\n\tf\n\ng", 2),
        ("```\n\na\n\n````\n\nb", 1),
        ("```a`\n\nb", 1),
        ("- a\n\n  ```\n\nb", 0),
        ("- a\n\n      ```\n\nb", 1),
        ("<div>\n```\n\nb", 0),
        ("<!-- a\n\nb", 0),
        ("<PRE>\n\nb", 0),
        // A tab behind the marks does not end the block.
        ("```\n\na\n\n```\t\n\nb", 0),
        ("```\n\na\n\n```  \r\n\nb", 1),
    ] {
        let lines: Vec<_> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(end, _)| end + 1))
            .collect();
        assert_eq!(scan::places(text, &lines).len(), count, "{text:?}");
    }
}

/// An edit asks for the parts around it.
#[test]
fn an_edit_keeps_the_other_parts() {
    let mut text = "some words\n\n".repeat(50_000);
    let mut parts = outline(&text, (BYTES, LINES), Vec::new());
    let before = parts.len();
    for new in ["xy", "\n\n"] {
        edit(&mut text, &mut parts, 120_004..120_004, new);
        let kept = parts.len();
        assert!(before - kept <= 2, "{before} {kept}");
        parts = outline(&text, (BYTES, LINES), parts);
        assert!(parts.len() - kept <= 3, "{kept} {}", parts.len());
    }
}

/// A long paragraph is cut after each 4,096 bytes from its beginning, wherever other
/// parts begin.
#[test]
fn a_long_paragraph_is_cut_at_spaces() {
    let words = "word ".repeat(2_000) + "end\n\nnext";
    for before in ["", "x\n\n", "- x\n\n  ", "> "] {
        let text = before.to_owned() + &words;
        let parts = outline(&text, (BYTES, LINES), Vec::new());
        let visible = parts.iter().filter(|part| {
            let state = part.state.as_deref().unwrap_or_default();
            state.ends_with('w')
        });
        assert_eq!(wrong_words(&text, &parts), None, "{before:?}");
        let starts: Vec<_> = visible.map(|part| part.start - before.len()).collect();
        assert_eq!(starts, [4_095, 8_190], "{before:?}");
        let whole = joined(&text, &parts);
        let mut shown = String::new();
        let mut open = vec![&whole];
        while let Some(node) = open.pop() {
            shown.push_str(node.content());
            open.extend(node.children().iter().rev());
        }
        assert_eq!(shown.matches("word").count(), 2_000, "{before:?}");
        assert!(
            shown.contains("end") && !shown.contains("a word"),
            "{before:?}"
        );
    }
    // One without a space, and one line of anything else.
    for text in [
        "\u{e9}".repeat(50_000),
        "|".repeat(200_000),
        "<p>".to_owned() + &"a".repeat(200_000),
    ] {
        let parts = outline(&text, (BYTES, LINES), Vec::new());
        assert!(parts.len() > 3 && parts.iter().all(|part| part.part.length <= 40_000));
        joined(&text, &parts);
    }
}

/// The last piece can have only the spaces at its end. What comes then is after it.
#[test]
fn a_block_after_a_cut_paragraph_has_its_space() {
    let words = "a".repeat(4_000) + &" ".repeat(200);
    for text in [
        format!("{words}\n# b\n"),
        format!("{words}\n\nb\n"),
        format!("> {words}\n> # b\n"),
        format!("- {words}\n  # b\n"),
    ] {
        let parts = outline(&text, (BYTES, LINES), Vec::new());
        assert!(!is_exact(&parts), "{:?}", &text[..5]);
        let sizes = (BYTES, LINES).into();
        assert_eq!(compare(&text, sizes), Found::SameText, "{:?}", &text[..5]);
    }
}

/// Code goes on behind empty lines that are longer than a part, and is no block of its own.
#[test]
fn indented_code_goes_on_after_a_long_empty_line() {
    let spaces = " ".repeat(20_000);
    for text in [
        format!("    a\n{spaces}\n{spaces}\n    b\n"),
        format!("x\n\n    a\n{spaces}\n{spaces}\n    b\n\n# c\n"),
        format!("> x\n>\n>     a\n>{spaces}\n>{spaces}\n>     b\n"),
    ] {
        let found = compare(&text, (BYTES, LINES).into());
        assert_eq!(found, Found::SameText, "{:?}", &text[..5]);
    }
    // Code outside of the quote is another block.
    for text in ["> \ta b c d e f g h i j k l m\n\n\tb", ">\ta\n\n>\tb"] {
        for sizes in tiny() {
            assert!(!matches!(compare(text, sizes), Found::Wrong(_)), "{text:?}");
        }
    }
}

/// The parser gives a space of a tab before the mark of a quote to the text.
#[test]
fn a_fence_in_a_quote_behind_a_tab_has_its_indent() {
    for tab in ["\t", " \t", "  \t", "   \t"] {
        for mark in ["> ", ">", ">  "] {
            let text =
                format!("> a\n{tab}{mark}~~~\n") + &format!("{tab}{mark}b\n>    c\n").repeat(5);
            same(&text, (1, 1));
        }
    }
}

/// The two characters that end a line stay together.
#[test]
fn a_long_paragraph_is_not_cut_in_the_end_of_a_line() {
    for before in ["", "x\r\n\r\n", "> "] {
        let text = format!("{before}{}\r\nb", "a".repeat(4_095));
        let parts = outline(&text, (BYTES, LINES), Vec::new());
        let state = parts.last().and_then(|part| part.state.as_deref());
        assert!(state.is_some_and(|state| state.ends_with('w')), "{state:?}");
    }
}

/// A link finds its definition in another part, also in one after it.
#[test]
fn a_name_is_looked_up_in_all_parts() {
    let filler = "words\n\n".repeat(400);
    let text = format!("[a] ![b][C  d]\n\n{filler}[A]: x\n[c D]: e.png\n\n[a]: y\n");
    let parts = same(&text, (BYTES, LINES));
    assert_eq!(parts[0].part.uses, ["a", "c d"]);
    let last = parts.last().map(|part| part.part.defines.clone());
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    assert_eq!(last, Some(vec![pair("a", "x"), pair("c d", "e.png")]));
    // The first definition counts, and it is in another part than the image.
    let text = format!("[a]: b.png\n\n{filler}![][a]\n\n[a]: c.png\n");
    same(&text, (BYTES, LINES));
    // The parser takes these labels for two.
    let text = format!("![x][\u{131}]\n\n{filler}[i]: wrong.png\n");
    same(&text, (BYTES, LINES));
}

/// The first definition of an image can have a longer address than the one of its part.
#[test]
fn images_with_a_long_address_of_another_part_have_room() {
    let filler = "words\n\n".repeat(400);
    let images = "![][a] ".repeat(17);
    let text = format!("[a]: {}\n\n{filler}{images}\n\n[a]: x\n", "b".repeat(4_000));
    let parts = outline(&text, (BYTES, LINES), Vec::new());
    let last = &parts[parts.len() - 1];
    assert!(text[last.range()].contains(&images));
    let mut size = 0;
    let shown = draw(&text, last, &values(&parts));
    let mut open = vec![&shown];
    while let Some(node) = open.pop() {
        size += node.content().len();
        open.extend(node.children());
    }
    assert!((10_000..=65_536).contains(&size), "{size}");
}

/// An address that is too long for a name is not another one.
#[test]
fn a_cut_address_has_a_mark() {
    let address = |length: usize| {
        let text = format!("[a]: {}\n", "\u{e9}".repeat(length / 2));
        let parts = outline(&text, (BYTES, LINES), Vec::new());
        parts[0].part.defines[0].1.clone()
    };
    assert_eq!(address(4_096), "\u{e9}".repeat(2_048));
    assert_eq!(address(4_098), "\u{e9}".repeat(2_046) + "\u{2026}");
}

/// The second line after a cut can say at its end that it is no table.
#[test]
fn a_long_line_that_is_no_table_any_more_is_seen() {
    for (before, after) in [("a\n", ""), ("a\n", "\n\nb\n"), ("- a\n\n  b\n  ", "\n")] {
        for length in [9_000, 14_500, 20_000, 40_000] {
            let row = before.len() + "|h|\n".len();
            let mut text = format!("{before}|h|\n");
            if before.starts_with('-') {
                text.push_str("  ");
            }
            text = format!("{text}|{}|{after}", "-".repeat(length));
            let mut parts = outline(&text, (BYTES, LINES), Vec::new());
            let at = row + length - 10;
            edit(&mut text, &mut parts, at..at + 1, "x");
            let parts = outline(&text, (BYTES, LINES), parts);
            let fresh = outline(&text, (BYTES, LINES), Vec::new());
            assert_eq!(
                joined(&text, &parts),
                joined(&text, &fresh),
                "{before:?} {length}"
            );
        }
    }
}

/// A part ends where Pleat has one, also where only the parser sees that it is right.
#[test]
fn a_place_without_an_empty_line_is_kept() {
    let start = PartPlace {
        offset: 0,
        state: Some("b".to_owned()),
    };
    let end = |offset| PartPlace {
        offset,
        ..start.clone()
    };
    let text = "# a\n# b\n\nc\n";
    for ends in [vec![end(4)], vec![end(4), end(9)]] {
        let parts = ask(text, &start, (BYTES, LINES), &ends);
        let lengths: Vec<_> = parts.iter().map(|part| part.length).collect();
        assert_eq!(lengths, [4], "{ends:?}");
    }
    // This one is in a paragraph.
    let parts = ask("a\nb\n\nc\n", &start, (BYTES, LINES), &[end(2)]);
    assert_eq!(parts.iter().map(|part| part.length).sum::<u64>(), 7);
}

/// The view passes over a part that shows nothing.
#[test]
fn definitions_show_nothing() {
    let text = lines(0..2_000, |number| format!("[a{number}]: b\n")) + "\n# end\n";
    let parts = same(&text, (BYTES, LINES));
    let is_empty = |part: &&Known| draw(&text, part, &HashMap::new()).children().is_empty();
    let count = parts.iter().filter(is_empty).count();
    assert!(count > 100 && count + 1 == parts.len(), "{count}");
}

/// Two labels are the same name if the parser takes them for the same one.
#[test]
fn a_name_is_written_as_the_parser_compares_labels() {
    let is_letter = |c: &char| !c.is_whitespace() && !c.is_control() && !c.is_ascii_punctuation();
    let letters: Vec<_> = ('\0'..=char::MAX).filter(is_letter).collect();
    let mut names_of_all: HashMap<String, Vec<char>> = HashMap::new();
    let mut wrong = Vec::new();
    for some in letters.chunks(512) {
        let text = lines(some, |c| format!("[{c}]: x\n\n"));
        let parser = pulldown_cmark::Parser::new(&text);
        let known = parser.reference_definitions();
        for letter in some {
            let name = names::name(&letter.to_string());
            if known.get(&name).is_none() {
                wrong.push(*letter);
            }
            names_of_all.entry(name).or_default().push(*letter);
        }
    }
    assert_eq!(wrong, []);
    let text = lines(names_of_all.keys(), |name| format!("[{name}]: x\n\n"));
    let parser = pulldown_cmark::Parser::new(&text);
    assert_eq!(
        parser.reference_definitions().iter().count(),
        names_of_all.len()
    );
    // And labels that have one name are one for the parser.
    for (name, labels) in names_of_all.iter().filter(|(_, labels)| labels.len() > 1) {
        let text = lines(labels, |label| format!("[{label}]: x\n\n"));
        let parser = pulldown_cmark::Parser::new(&text);
        let count = parser.reference_definitions().iter().count();
        assert_eq!(count, 1, "{name}: {labels:?}");
    }
}

/// R-033: the fuel of a call is limited, so no text takes a time that grows with the
/// square of its length.
#[test]
fn a_document_of_100_000_lines_has_short_parts() {
    let text = lines(0..100_000, |n| format!("- item {n}\n"));
    let parts = outline(&text, (BYTES, LINES), Vec::new());
    assert!(parts.iter().all(|part| part.part.length <= BYTES as u64));
    assert_eq!(parts.last().map(|part| part.range().end), Some(text.len()));
}

/// Nor does it with many quotes and items in each other, which have no cuts.
#[test]
fn blocks_deep_in_each_other_take_a_short_look() {
    let quotes = "> ".repeat(4_000);
    for text in [
        "- ".repeat(8_000) + "x\n",
        "1. ".repeat(5_000) + "x\n",
        "- ".repeat(8_000) + &" ".repeat(8_000) + "\n",
        format!("{quotes}a\n{quotes}{}b\n", "- ".repeat(4_000)),
        format!("{quotes}a\n>\n{}", format!("{quotes}b\n").repeat(4)),
    ] {
        outline::VISITS.set(0);
        outline(&text, (BYTES, LINES), Vec::new());
        let visits = outline::VISITS.get();
        assert!(visits < 100 * text.len(), "{visits}: {:?}", &text[..10]);
    }
}

/// A state that no outline writes is refused before anything is made of it: its numbers say
/// how often a text is repeated.
#[test]
fn a_state_has_limits() {
    let quotes = |count: usize| "q ".repeat(count);
    let cases = [
        // The last one that is right, and the ones beside it that are not.
        (quotes(8), vec![quotes(9), quotes(100_000)]),
        ("i-2:0".to_owned(), vec!["i-1:0".to_owned()]),
        (
            "i*8:0".to_owned(),
            vec!["i*9:0".to_owned(), "i+4294967295:0".to_owned()],
        ),
        ("i.3:2".to_owned(), vec!["i.2:2".to_owned()]),
        (
            "i)17:2".to_owned(),
            vec!["i)18:2".to_owned(), "ia17:2".to_owned()],
        ),
        (
            "i.3:4294967295".to_owned(),
            vec!["i.3:4294967296".to_owned()],
        ),
        ("n4294967295".to_owned(), vec!["n4294967296".to_owned()]),
        (
            "f`3:0".to_owned(),
            vec!["f`2:0".to_owned(), "f`0:0".to_owned(), "fa3:0".to_owned()],
        ),
        (
            "f~32768:3".to_owned(),
            vec!["f~32769:3".to_owned(), "f~4294967295:0".to_owned()],
        ),
        (
            "f~3:3".to_owned(),
            vec!["f~3:4".to_owned(), "f~3:4294967295".to_owned()],
        ),
        ("h8".to_owned(), vec!["h9".to_owned()]),
        ("t1".to_owned(), vec!["t0".to_owned()]),
        (
            "t4096".to_owned(),
            vec!["t4097".to_owned(), "t4294967295".to_owned()],
        ),
    ];
    let mut wrong = Vec::new();
    for (right, refused) in cases {
        if State::read(Some(&right)).is_none() {
            wrong.push(format!("{right:?} is refused"));
        }
        for text in refused {
            let status = crate::known(Some(&text)).map_err(|error| error.status());
            if status != Err(Status::InvalidArgument) {
                wrong.push(format!("{text:.20} is taken"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The outline has no such state either, so Pleat never gives one back.
#[test]
fn a_block_past_the_limits_of_a_state_has_no_cut_with_it() {
    for text in [
        format!("{0}\n{1}\n{0}\n", "`".repeat(40_000), "a\n".repeat(30_000)),
        format!(
            "|{}|\n|{}|\n{}",
            "a|".repeat(5_000),
            "-|".repeat(5_000),
            "|b|\n".repeat(3_000)
        ),
        format!("|{0}|\n|{0}|\n{1}", "-|".repeat(2_040), "|b|\n".repeat(30)),
        "123456789.     a\n\n                b\n\n".repeat(200),
    ] {
        // Each question has the state of an answer, which is read.
        outline(&text, (BYTES, LINES), Vec::new());
    }
}
