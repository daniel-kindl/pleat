//! Makes the tree of a view from the text of a document.

use std::collections::{HashMap, VecDeque};

use pleat_plugin_sdk::{ImageFolder, Node, TextStyle, is_image_path};
use pleat_strings::markdown as strings;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Tag, TagEnd};

use crate::state::{Leaf, Level, State, Within};
use crate::{links, names};

/// The colors of a view. A node has the index of one.
pub const STYLES: [&str; 4] = ["text", "accent", "syntax-string", "muted"];
const PLAIN: u32 = 0;
const LINK: u32 = 1;
const CODE: u32 = 2;
const MUTED: u32 = 3;

/// The window draws no tree with more levels, nodes or bytes of text: 64, 4,096
/// and 65,536. What is open here takes at most three levels each, and a cell
/// four.
const MOST_OPEN: usize = 18;
const MOST_NODES: usize = 4_000;
const MOST_TEXT: usize = 60_000;
/// The most columns that a table of Pleat has.
const MOST_COLUMNS: usize = 64;

/// How many parts of the text come between two looks at the cancellation.
const LOOK: usize = 256;

/// The extensions of GitHub Flavored Markdown that the parser knows. Addresses
/// without a mark are in [`links`].
pub fn extensions() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// The tree of the part `source`, at whose beginning `state` goes on, or nothing if the
/// call `is_cancelled`. `addresses` are those of the links that parts define, by their
/// names.
pub fn draw(
    source: &str,
    state: &State,
    addresses: &HashMap<String, String>,
    is_cancelled: impl Fn() -> bool,
) -> Option<Node> {
    let mut drawing = Drawing::new(state);
    let mut has_room = true;
    let text = state.opening() + source;
    for (index, event) in names::parser(&text, addresses).enumerate() {
        if index % LOOK == 0 && is_cancelled() {
            return None;
        }
        let event = with_address(event, addresses);
        let room = MOST_TEXT.saturating_sub(drawing.text);
        if drawing.nodes > MOST_NODES || event_size(&event) > room {
            has_room = false;
            // A line can be longer than a view.
            if let Event::Text(text) = event {
                let beginning = &text[..text.floor_char_boundary(room)];
                drawing.event(Event::Text(beginning.into()));
            }
            break;
        }
        drawing.text += event_size(&event);
        drawing.event(event);
        if drawing.is_full {
            break;
        }
    }
    Some(drawing.finish(has_room))
}

/// An image shows its address, and the first definition in the document counts, which
/// may be in another part.
fn with_address<'a>(event: Event<'a>, addresses: &'a HashMap<String, String>) -> Event<'a> {
    match event {
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let own = names::is_by_name(link_type).then(|| addresses.get(&names::name(&id)));
            let dest_url = own.flatten().map_or(dest_url, |own| own.as_str().into());
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            })
        }
        event => event,
    }
}

fn event_size(event: &Event) -> usize {
    match event {
        Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
            text.len()
        }
        // The address of an image can stand in for it.
        Event::Start(Tag::Image { dest_url, .. }) => dest_url.len() + 3,
        _ => 2,
    }
}

/// What a part that is open becomes when it ends.
enum Kind {
    /// The document, and what is open too deep to have a place of its own.
    Blocks,
    Quote,
    /// With the number of the next item, if it has numbers.
    List(Option<u64>),
    /// With its mark.
    Item(String),
    /// With its rows.
    Table(Vec<Vec<Node>>),
    Cell,
}

struct Part {
    kind: Kind,
    blocks: Vec<Node>,
    /// The part of the document before this one has a block of it.
    is_after: bool,
}

impl Part {
    const fn new(kind: Kind) -> Self {
        Self {
            kind,
            blocks: Vec::new(),
            is_after: false,
        }
    }
}

/// An image whose other text goes on.
struct Image {
    address: String,
    text: String,
}

struct Drawing {
    /// The document first, and at the end what is inside all others.
    open: Vec<Part>,
    /// The paragraph that goes on.
    texts: Vec<Node>,
    /// Text without any mark in it, whose addresses are not found yet.
    plain: String,
    bold: usize,
    italic: usize,
    struck: usize,
    links: usize,
    heading: Option<u8>,
    image: Option<Image>,
    /// How many images are open inside [`Drawing::image`].
    images: usize,
    /// The block of code or of HTML that goes on, with its style.
    literal: Option<(String, u32)>,
    is_in_head: bool,
    nodes: usize,
    text: usize,
    /// A text had no place any more: one text of the parser can have thousands of
    /// addresses, each with nodes of its own.
    is_full: bool,
    /// What goes on at the beginning, as far as nothing has begun it yet.
    opening: VecDeque<Level>,
    leaf: Leaf,
    /// The characters of a paragraph that only say that it goes on.
    skipped: usize,
    /// How many characters of the first line of code or HTML only say so too.
    skipped_line: usize,
    /// The part begins behind a block that is not there.
    is_after: bool,
}

impl Drawing {
    fn new(state: &State) -> Self {
        let is_after = state.levels.is_empty() && state.is_after();
        Self {
            open: vec![Part {
                is_after,
                ..Part::new(Kind::Blocks)
            }],
            opening: state.levels.iter().cloned().collect(),
            leaf: state.leaf,
            skipped: match state.leaf {
                Leaf::Words { .. } => 2,
                _ => 0,
            },
            skipped_line: match state.within {
                Within::Nothing | Within::Opening => 0,
                Within::Line => 1,
                Within::End if state.is_after() => 0,
                Within::End => state.end().len(),
            },
            is_after: state.is_after(),
            texts: Vec::new(),
            plain: String::new(),
            bold: 0,
            italic: 0,
            struck: 0,
            links: 0,
            heading: None,
            image: None,
            images: 0,
            literal: None,
            is_in_head: false,
            nodes: 1,
            text: 0,
            is_full: false,
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) if let Some((literal, _)) = &mut self.literal => {
                literal.push_str(&text);
            }
            Event::Text(text) | Event::InlineHtml(text) | Event::Html(text) => {
                self.words(&text);
            }
            Event::Code(code) => {
                if let Some(image) = &mut self.image {
                    image.text.push_str(&code);
                } else {
                    self.end_words();
                    self.add(&code, TextStyle::MONOSPACED, CODE);
                }
            }
            Event::SoftBreak => self.words(" "),
            Event::HardBreak => self.words("\n"),
            Event::Rule => {
                self.end_paragraph();
                self.block(Node::border(1, Vec::new()));
            }
            Event::TaskListMarker(is_done) => {
                let mark = if is_done { "\u{2611}" } else { "\u{2610}" };
                if let Some(Part {
                    kind: Kind::Item(own),
                    ..
                }) = self.open.last_mut()
                {
                    mark.clone_into(own);
                }
            }
            // The extensions that have these are off.
            Event::InlineMath(_) | Event::DisplayMath(_) | Event::FootnoteReference(_) => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { level, .. } => {
                // The text of an item has no paragraph of its own if no space is around it.
                self.end_paragraph();
                self.heading = Some(number(level));
            }
            Tag::BlockQuote(_) => {
                self.begin(Kind::Quote);
                if self.opening.pop_front().is_some()
                    && self.opening.is_empty()
                    && let Some(part) = self.open.last_mut()
                {
                    part.is_after = self.is_after;
                }
            }
            Tag::CodeBlock(kind) => {
                self.end_paragraph();
                // The language of the code is not shown.
                let (CodeBlockKind::Fenced(_) | CodeBlockKind::Indented) = kind;
                self.literal = Some((String::new(), CODE));
            }
            Tag::HtmlBlock => {
                self.end_paragraph();
                self.literal = Some((String::new(), MUTED));
            }
            Tag::List(first) => {
                let mut first = first;
                if let Leaf::List(next) = self.leaf
                    && self.opening.is_empty()
                {
                    first = first.map(|_| next);
                    self.leaf = Leaf::Closed { is_after: true };
                }
                self.begin(Kind::List(first));
            }
            Tag::Item => {
                let mark = self.next_mark();
                self.begin(Kind::Item(mark));
            }
            Tag::Table(_) => self.begin(Kind::Table(Vec::new())),
            Tag::TableHead => {
                self.is_in_head = true;
                self.begin_row();
            }
            Tag::TableRow => self.begin_row(),
            Tag::TableCell => self.begin(Kind::Cell),
            Tag::Emphasis => {
                self.end_words();
                self.italic += 1;
            }
            Tag::Strong => {
                self.end_words();
                self.bold += 1;
            }
            Tag::Strikethrough => {
                self.end_words();
                self.struck += 1;
            }
            Tag::Link { .. } => {
                self.end_words();
                self.links += 1;
            }
            Tag::Image { dest_url, .. } => {
                if self.image.is_some() {
                    self.images += 1;
                } else {
                    self.end_words();
                    self.image = Some(Image {
                        address: dest_url.into_string(),
                        text: String::new(),
                    });
                }
            }
            // A paragraph begins with its text; the others are off.
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.end_paragraph(),
            TagEnd::Heading(_) => {
                self.end_paragraph();
                self.heading = None;
            }
            TagEnd::CodeBlock | TagEnd::HtmlBlock => self.end_literal(),
            TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::Table
            | TagEnd::TableCell => self.end_part(),
            TagEnd::TableHead => {
                self.is_in_head = false;
                if let Leaf::Table(_) = self.leaf {
                    self.leaf = Leaf::Closed { is_after: true };
                    if let Some(Part {
                        kind: Kind::Table(rows),
                        ..
                    }) = self.open.last_mut()
                    {
                        rows.clear();
                    }
                }
            }
            TagEnd::Emphasis => {
                self.end_words();
                self.italic -= 1;
            }
            TagEnd::Strong => {
                self.end_words();
                self.bold -= 1;
            }
            TagEnd::Strikethrough => {
                self.end_words();
                self.struck -= 1;
            }
            TagEnd::Link => {
                self.end_words();
                self.links -= 1;
            }
            TagEnd::Image if self.images > 0 => self.images -= 1,
            TagEnd::Image => self.end_image(),
            _ => {}
        }
    }

    /// Goes on with the text of a paragraph or of an image.
    fn words(&mut self, text: &str) {
        let mut rest = text.chars();
        while self.skipped > 0 && rest.next().is_some() {
            self.skipped -= 1;
        }
        let text = rest.as_str();
        if let Some(image) = &mut self.image {
            image.text.push_str(text);
        } else {
            self.plain.push_str(text);
        }
    }

    /// Ends the text that has one style.
    fn end_words(&mut self) {
        let words = std::mem::take(&mut self.plain);
        if self.links > 0 {
            return self.add(&words, TextStyle::UNDERLINED, LINK);
        }
        let mut at = 0;
        for link in links::find(&words) {
            self.add(&words[at..link.start], TextStyle::PLAIN, PLAIN);
            self.add(&words[link.clone()], TextStyle::UNDERLINED, LINK);
            at = link.end;
        }
        self.add(&words[at..], TextStyle::PLAIN, PLAIN);
    }

    /// Adds a text in the style of what is open.
    fn add(&mut self, text: &str, style: TextStyle, color: u32) {
        if text.is_empty() {
            return;
        }
        if self.nodes > MOST_NODES {
            self.is_full = true;
            return;
        }
        let mut style = style;
        if self.bold > 0 || self.heading.is_some() || self.is_in_head {
            style = style.and(TextStyle::BOLD);
        }
        if self.italic > 0 {
            style = style.and(TextStyle::ITALIC);
        }
        if self.struck > 0 {
            style = style.and(TextStyle::STRUCK);
        }
        if let Some(level) = self.heading {
            style = style.and(TextStyle::heading(level));
        }
        self.nodes += 1;
        self.texts.push(Node::styled(text, style).style(color));
    }

    /// An image stands between two paragraphs, or its text in its place if
    /// Pleat does not show it.
    fn end_image(&mut self) {
        let Some(Image { address, text }) = self.image.take() else {
            return;
        };
        let path = decoded(&address);
        if is_image_path(&path) {
            self.end_paragraph();
            return self.block(Node::image(ImageFolder::Document, path));
        }
        let text = match (text.is_empty(), address.is_empty()) {
            (true, _) => address,
            (false, true) => text,
            (false, false) => format!("{text} ({address})"),
        };
        self.add(&text, TextStyle::PLAIN, MUTED);
    }

    fn end_literal(&mut self) {
        let Some((text, style)) = self.literal.take() else {
            return;
        };
        let mut text = text.as_str();
        if let Leaf::Html(_) = self.leaf {
            self.leaf = Leaf::Closed { is_after: true };
            text = text.split_once('\n').map_or("", |(_, own)| own);
        }
        if self.is_after && matches!(self.leaf, Leaf::Fence { .. }) {
            // The block is there only to end.
            self.leaf = Leaf::Closed { is_after: true };
            return;
        }
        text = text
            .get(std::mem::take(&mut self.skipped_line)..)
            .unwrap_or_default();
        let text = text.strip_suffix('\n').unwrap_or(text);
        let text = Node::styled(text, TextStyle::MONOSPACED).style(style);
        self.nodes += 1;
        self.block(if style == CODE {
            Node::left_border(1, vec![text])
        } else {
            text
        });
    }

    fn end_paragraph(&mut self) {
        self.end_words();
        if self.skipped == 1 {
            // Nothing of the paragraph goes on, but what comes now is after it.
            self.skipped = 0;
            if let Some(part) = self.open.last_mut() {
                part.is_after = true;
            }
        }
        if !self.texts.is_empty() {
            let texts = std::mem::take(&mut self.texts);
            self.block(Node::paragraph(texts));
        }
    }

    /// Adds a block to what is open.
    fn block(&mut self, block: Node) {
        // With the space before it.
        self.nodes += 2;
        if let Some(part) = self.open.last_mut() {
            part.blocks.push(block);
        }
    }

    fn begin(&mut self, kind: Kind) {
        self.end_paragraph();
        let is_too_deep = self.open.len() > MOST_OPEN;
        let kind = match kind {
            // Its blocks go on in one column.
            Kind::Quote | Kind::List(_) | Kind::Item(_) if is_too_deep => Kind::Blocks,
            kind => kind,
        };
        self.open.push(Part::new(kind));
    }

    fn begin_row(&mut self) {
        self.nodes += 1;
        if let Some(Part {
            kind: Kind::Table(rows),
            ..
        }) = self.open.last_mut()
        {
            rows.push(Vec::new());
        }
    }

    /// The mark of the next item of the list that is open.
    fn next_mark(&mut self) -> String {
        if let Some(Level::Item { mark, next, .. }) = self.opening.pop_front() {
            if let Some(Part {
                kind: Kind::List(Some(own)),
                ..
            }) = self.open.last_mut()
            {
                *own = next;
            }
            return space_of_mark(mark, next);
        }
        match self.open.last_mut() {
            Some(Part {
                kind: Kind::List(Some(next)),
                ..
            }) => {
                let mark = format!("{next}.");
                *next = next.saturating_add(1);
                mark
            }
            _ => "\u{2022}".to_owned(),
        }
    }

    /// Ends what was opened last.
    fn end_part(&mut self) {
        self.end_paragraph();
        // The document itself stays open.
        if self.open.len() < 2 {
            return;
        }
        let Some(Part {
            kind,
            blocks,
            is_after,
        }) = self.open.pop()
        else {
            return;
        };
        let block = match kind {
            Kind::Blocks => {
                if let Some(part) = self.open.last_mut() {
                    part.blocks.extend(blocks);
                }
                return;
            }
            Kind::Quote => {
                self.nodes += 1;
                Node::left_border(3, vec![apart(blocks, is_after)])
            }
            Kind::List(_) => Node::column(blocks),
            Kind::Item(mark) => {
                self.nodes += 2;
                self.text += mark.len();
                let mark = Node::text(mark).style(MUTED);
                Node::row(vec![mark, Node::column(blocks)])
            }
            Kind::Table(rows) => table(rows),
            Kind::Cell => {
                self.nodes += 2;
                if let Some(Part {
                    kind: Kind::Table(rows),
                    ..
                }) = self.open.last_mut()
                    && let Some(row) = rows.last_mut()
                {
                    row.push(Node::column(blocks));
                }
                return;
            }
        };
        self.block(block);
    }

    fn finish(mut self, has_room: bool) -> Node {
        if self.image.is_some() {
            self.end_image();
        }
        self.end_literal();
        while self.open.len() > 1 {
            self.end_part();
        }
        self.end_paragraph();
        self.open.truncate(1);
        if !has_room || self.is_full {
            self.block(Node::text(strings::TOO_LONG).style(MUTED));
        }
        let part = self.open.pop();
        part.map_or_else(
            || Node::column(Vec::new()),
            |part| apart(part.blocks, part.is_after),
        )
    }
}

/// The space of the mark of an item that goes on, whose list has the number `next` for
/// the one after it. These spaces are as wide as a digit and as a dot.
fn space_of_mark(mark: u8, next: u64) -> String {
    if !matches!(mark, b'.' | b')') {
        return "\u{2002}".to_owned();
    }
    let digits = next.saturating_sub(1).to_string().len();
    "\u{2007}".repeat(digits) + "\u{2008}"
}

/// The blocks below each other, with a small space between them, and before them if
/// they come after another one.
fn apart(blocks: Vec<Node>, is_after: bool) -> Node {
    let mut spaced = Vec::with_capacity(blocks.len() * 2);
    for block in blocks {
        if is_after || !spaced.is_empty() {
            spaced.push(Node::text(" "));
        }
        spaced.push(block);
    }
    Node::column(spaced)
}

fn table(mut rows: Vec<Vec<Node>>) -> Node {
    let columns = rows.first().map_or(1, Vec::len).clamp(1, MOST_COLUMNS);
    for row in &mut rows {
        row.truncate(columns);
    }
    Node::table(u32::try_from(columns).unwrap_or(1), rows)
}

const fn number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// The path that an address such as `a%20b.png` names.
fn decoded(address: &str) -> String {
    let hex = |byte: Option<&u8>| char::from(*byte?).to_digit(16);
    let bytes = address.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let code = match (byte, hex(bytes.get(at + 1)), hex(bytes.get(at + 2))) {
            (b'%', Some(high), Some(low)) => u8::try_from(high * 16 + low).ok(),
            _ => None,
        };
        decoded.push(code.unwrap_or(*byte));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(decoded).unwrap_or_else(|_| address.to_owned())
}
