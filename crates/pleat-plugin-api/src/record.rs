//! The binary records of section 7. A reader checks a
//! record in the order of section 3.4 and stops at the first failure.

use crate::{ABI_VERSION, MAX_BATCH_COUNT, MAX_EDIT_ENTRIES, MAX_RENDER_NODES, Refusal, Status};

const HEADER_SIZE: usize = 16;
const BATCH: [u8; 4] = *b"PBAT";
const BATCH_SIZE: usize = 24;
const RANGE_SIZE: usize = 48;
const TEXT_CHUNK_SIZE: usize = 64;
const EDIT_SIZE: usize = 40;
const EDIT_ENTRY_SIZE: usize = 24;
const EDIT_RESULT_SIZE: usize = 32;
const COMMAND_SIZE: usize = 64;
const TRANSFORM_SIZE: usize = 64;
const RENDER_TREE_SIZE: usize = 48;
const RENDER_NODE_SIZE: usize = 24;
const HIGHLIGHT_SIZE: usize = 40;
const HIGHLIGHT_SPAN_SIZE: usize = 24;
const HIGHLIGHT_REQUEST_SIZE: usize = 64;

/// A record that one side reads after the other wrote it.
pub trait Record<'a>: Sized {
    /// The magic number of its header.
    const MAGIC: [u8; 4];

    /// Reads a record that fills `bytes`.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] with the status of the first check of section 3.4 that
    /// fails.
    fn read(bytes: &'a [u8]) -> Result<Self, Refusal>;
}

/// The input of a request: one record, or a batch of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Items<T> {
    /// The records in their order; exactly one if `batch` is false.
    pub items: Vec<T>,
    /// Whether they came as a batch, so the result must be a batch too.
    pub batch: bool,
}

/// A byte range of a document (section 7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// The document's handle.
    pub document: u64,
    /// The revision the offsets are for; 0 means the current one.
    pub revision: u64,
    /// The first byte.
    pub start: u64,
    /// The byte after the last one.
    pub end: u64,
}

/// Text of a document (section 7.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChunk<'a> {
    /// The document's handle.
    pub document: u64,
    /// The revision the text is from.
    pub revision: u64,
    /// The offset of its first byte.
    pub start: u64,
    /// The document's length in bytes.
    pub length: u64,
    /// The text.
    pub text: &'a str,
}

/// One replacement of an [`Edit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replacement<'a> {
    /// The first byte to replace.
    pub start: u64,
    /// The byte after the last one.
    pub end: u64,
    /// The new text.
    pub text: &'a str,
}

/// Replacements in one document (section 7.6). They are sorted and do not
/// overlap, and all offsets are in the text at `base_revision`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit<'a> {
    /// The document's handle.
    pub document: u64,
    /// The revision the offsets are for.
    pub base_revision: u64,
    /// The replacements, at least one.
    pub replacements: Vec<Replacement<'a>>,
}

/// The answer to an [`Edit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditResult {
    /// The document's handle.
    pub document: u64,
    /// The new revision.
    pub revision: u64,
}

/// The input of a command (section 7.9). Without a document, its handle, the
/// revision and the selection are 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command<'a> {
    /// The active document's handle.
    pub document: u64,
    /// Its revision.
    pub revision: u64,
    /// The fixed end of the selection.
    pub anchor: u64,
    /// The moving end of the selection: the caret.
    pub head: u64,
    /// The command's identifier.
    pub command: &'a str,
    /// A JSON object, or empty.
    pub arguments: &'a str,
}

/// The input of a text transform (section 7.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform<'a> {
    /// The document's handle.
    pub document: u64,
    /// The revision the text is from.
    pub revision: u64,
    /// The offset of its first byte.
    pub start: u64,
    /// The transform's identifier.
    pub transform: &'a str,
    /// The text to transform.
    pub text: &'a str,
}

/// The input of a highlighter (section 7.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightRequest<'a> {
    /// The document's handle.
    pub document: u64,
    /// The revision the offsets are for.
    pub revision: u64,
    /// The first byte to highlight.
    pub start: u64,
    /// The byte after the last one.
    pub end: u64,
    /// The highlighter's identifier.
    pub highlighter: &'a str,
    /// The document's language.
    pub language: &'a str,
}

/// The output of a highlighter (section 7.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlight {
    /// The document's handle.
    pub document: u64,
    /// The revision the offsets are for.
    pub revision: u64,
    /// The spans, sorted. None is empty and no two overlap.
    pub spans: Vec<HighlightSpan>,
}

/// One span of a [`Highlight`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    /// The first byte.
    pub start: u64,
    /// The byte after the last one.
    pub end: u64,
    /// The index of its style in the list that the highlighter registered.
    pub style: u32,
}

/// The content of a panel or a surface (section 7.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderTree<'a> {
    /// The surface's handle.
    pub surface: u64,
    /// The handle of the document it was built from, or 0.
    pub document: u64,
    /// That document's revision; 0 exactly when `document` is.
    pub revision: u64,
    /// The nodes, at least the root, each after its parent.
    pub nodes: Vec<RenderNode<'a>>,
}

/// One node of a [`RenderTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderNode<'a> {
    /// What it is.
    pub kind: NodeKind,
    /// The index of its parent; none for the root, which is the first node.
    pub parent: Option<usize>,
    /// The index of its style in the list that the surface registered.
    pub style: u32,
    /// The text of a text node, or the path of an image.
    pub text: &'a str,
}

/// The kinds of nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Its children are below each other.
    Column,
    /// Its children are next to each other.
    Row,
    /// A run of text.
    Text,
    /// A border of this many logical pixels, at most 16, around its children.
    Border(u32),
    /// A table of this many columns, 1 to 64. Its children are rows.
    Table(u32),
    /// A row of a table. Its children are cells, at most one a column.
    TableRow,
    /// A cell of a table.
    TableCell,
    /// A PNG or SVG file. Its path is relative to this folder, separated by
    /// `/`, and does not leave it unless a link does.
    Image(ImageFolder),
}

/// Where the path of an image begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageFolder {
    /// At the plugin's folder.
    Plugin,
    /// At the folder of the tree's document.
    Document,
}

/// Reads one record, or a batch of them (section 7.3).
///
/// # Errors
///
/// A [`Refusal`] with the status of the first check that fails. For an item
/// of a batch, the reason names its index.
pub fn read_items<'a, T: Record<'a>>(bytes: &'a [u8]) -> Result<Items<T>, Refusal> {
    if !bytes.starts_with(&BATCH) {
        return Ok(Items {
            items: vec![T::read(bytes)?],
            batch: false,
        });
    }
    let batch = View::new(bytes, BATCH, BATCH_SIZE, "the batch")?;
    let count = batch.count(20, MAX_BATCH_COUNT)?;
    if count == 0 {
        return Err(batch.invalid("has no items"));
    }
    if bytes[16..20] != T::MAGIC {
        return Err(batch.invalid("holds another type of record than this request takes"));
    }
    let mut items = Vec::new();
    let mut at = BATCH_SIZE;
    for index in 0..count {
        let outside = || batch.refuse(Status::BadLength, "ends inside an item");
        let place = bytes.get(at..).ok_or_else(outside)?;
        let size = word(place, 8).filter(|&size| size >= HEADER_SIZE);
        let size = size.ok_or_else(outside)?;
        let item = place.get(..size).ok_or_else(outside)?;
        items.push(T::read(item).map_err(|refusal| refusal.in_item(index))?);
        let end = at + size;
        at = end.next_multiple_of(8);
        let padding = bytes
            .get(end..at)
            .ok_or_else(|| batch.refuse(Status::BadSize, "has a bad size"))?;
        if padding.iter().any(|&byte| byte != 0) {
            return Err(batch.invalid("has padding that is not 0"));
        }
    }
    if at != bytes.len() {
        return Err(batch.refuse(Status::BadSize, "has a bad size"));
    }
    Ok(Items { items, batch: true })
}

/// The most bytes of replacement texts that [`read_items`] can read from the
/// input of an `edit` request. It reads fewer when it refuses a text or a
/// field after a text. Texts may overlap (section 3.4), so this can be far
/// more than the input holds, and the host asks before it reads them. An edit
/// that is refused before its first text counts 0, and so does what follows
/// it.
#[must_use]
pub fn edit_text_size(bytes: &[u8]) -> u64 {
    text_size(bytes, Edit::MAGIC, Edit::texts)
}

/// The same for the render trees of a `surface_update` request.
#[must_use]
pub fn tree_text_size(bytes: &[u8]) -> u64 {
    text_size(bytes, RenderTree::MAGIC, RenderTree::texts)
}

/// The bytes of the texts that `texts` finds in the record, or in the batch
/// of records of the type `magic`.
fn text_size<'a>(
    bytes: &'a [u8],
    magic: [u8; 4],
    texts: impl Fn(&'a [u8]) -> Result<Vec<&'a [u8]>, Refusal>,
) -> u64 {
    let size = |record| {
        let texts: Vec<&[u8]> = texts(record).ok()?;
        Some(texts.iter().map(|text| text.len() as u64).sum::<u64>())
    };
    if !bytes.starts_with(&BATCH) {
        return size(bytes).unwrap_or(0);
    }
    let batch = View::new(bytes, BATCH, BATCH_SIZE, "the batch");
    let Ok(count) = batch.and_then(|batch| batch.count(20, MAX_BATCH_COUNT)) else {
        return 0;
    };
    if bytes[16..20] != magic {
        return 0;
    }
    let mut all = 0_u64;
    let mut at = BATCH_SIZE;
    for _ in 0..count {
        let place = bytes.get(at..).unwrap_or_default();
        let length = word(place, 8).filter(|&length| length >= HEADER_SIZE);
        let item = length.and_then(|length| place.get(..length));
        let Some((item, texts)) = item.and_then(|item| Some((item, size(item)?))) else {
            break;
        };
        all = all.saturating_add(texts);
        at = (at + item.len()).next_multiple_of(8);
    }
    all
}

impl<'a> Edit<'a> {
    /// The bytes of each text, not read yet: steps 1 to 7 of section 3.4.
    fn texts(bytes: &'a [u8]) -> Result<Vec<&'a [u8]>, Refusal> {
        let view = View::new(bytes, Self::MAGIC, EDIT_SIZE, "the edit")?;
        let count = view.count(32, MAX_EDIT_ENTRIES)?;
        let data = EDIT_SIZE + count * EDIT_ENTRY_SIZE;
        if data > bytes.len() {
            return Err(view.refuse(Status::BadLength, "ends inside its entries"));
        }
        let entries = (EDIT_SIZE..data).step_by(EDIT_ENTRY_SIZE);
        entries.map(|entry| view.span(entry + 16, data)).collect()
    }
}

/// Writes a batch of written records of the type `magic`.
#[must_use]
pub fn write_batch(magic: [u8; 4], items: &[Vec<u8>]) -> Vec<u8> {
    let mut writer = Writer::new(BATCH);
    writer.bytes.extend(magic);
    writer.word(items.len());
    for item in items {
        writer.bytes.extend(item);
        let end = writer.bytes.len().next_multiple_of(8);
        writer.bytes.resize(end, 0);
    }
    writer.finish()
}

impl Record<'_> for Range {
    const MAGIC: [u8; 4] = *b"PRNG";

    fn read(bytes: &[u8]) -> Result<Self, Refusal> {
        let view = View::new(bytes, Self::MAGIC, RANGE_SIZE, "the range")?;
        if bytes.len() != RANGE_SIZE {
            return Err(view.refuse(Status::BadSize, "has a bad size"));
        }
        let range = Self {
            document: view.long(16),
            revision: view.long(24),
            start: view.long(32),
            end: view.long(40),
        };
        if range.start > range.end {
            return Err(view.invalid("starts after it ends"));
        }
        Ok(range)
    }
}

impl Range {
    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.revision);
        writer.long(self.start);
        writer.long(self.end);
        writer.finish()
    }
}

impl Edit<'_> {
    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.base_revision);
        writer.word(self.replacements.len());
        writer.word(0);
        let mut data = EDIT_SIZE + self.replacements.len() * EDIT_ENTRY_SIZE;
        for replacement in &self.replacements {
            writer.long(replacement.start);
            writer.long(replacement.end);
            writer.span(data, replacement.text);
            data += replacement.text.len();
        }
        for replacement in &self.replacements {
            writer.bytes.extend(replacement.text.as_bytes());
        }
        writer.finish()
    }
}

impl<'a> Record<'a> for Edit<'a> {
    const MAGIC: [u8; 4] = *b"PEDT";

    fn read(bytes: &'a [u8]) -> Result<Self, Refusal> {
        // All spans are checked before the first text (section 3.4).
        let texts = Self::texts(bytes)?;
        let view = View {
            bytes,
            what: "the edit",
        };
        let count = texts.len();
        let entries = (EDIT_SIZE..EDIT_SIZE + count * EDIT_ENTRY_SIZE).step_by(EDIT_ENTRY_SIZE);
        let texts: Vec<&str> = texts
            .into_iter()
            .map(|text| view.utf8(text))
            .collect::<Result<_, _>>()?;
        if word(bytes, 36) != Some(0) {
            return Err(view.invalid("has a reserved field that is not 0"));
        }
        if count == 0 {
            return Err(view.invalid("has no entries"));
        }
        let edit = Self {
            document: view.long(16),
            base_revision: view.long(24),
            replacements: entries
                .zip(texts)
                .map(|(entry, text)| Replacement {
                    start: view.long(entry),
                    end: view.long(entry + 8),
                    text,
                })
                .collect(),
        };
        if edit.base_revision == 0 {
            return Err(view.invalid("has base revision 0"));
        }
        let mut before = 0;
        for (index, entry) in edit.replacements.iter().enumerate() {
            if entry.start > entry.end {
                return Err(view.invalid(&format!("has entry {index} that starts after it ends")));
            }
            if entry.start < before {
                return Err(view.invalid(&format!(
                    "has entry {index} that starts before the previous one ends"
                )));
            }
            before = entry.end;
        }
        Ok(edit)
    }
}

impl Record<'_> for Highlight {
    const MAGIC: [u8; 4] = *b"PHLT";

    fn read(bytes: &[u8]) -> Result<Self, Refusal> {
        let view = View::new(bytes, Self::MAGIC, HIGHLIGHT_SIZE, "the highlight")?;
        let (spans, rest) = bytes[HIGHLIGHT_SIZE..].as_chunks::<HIGHLIGHT_SPAN_SIZE>();
        // Its limit is the message's, which the bytes are within.
        if !rest.is_empty() || word(bytes, 32) != Some(spans.len()) {
            return Err(view.refuse(Status::BadLength, "does not hold as many spans as it says"));
        }
        if word(bytes, 36) != Some(0) {
            return Err(view.invalid("has a reserved field that is not 0"));
        }
        let highlight = Self {
            document: view.long(16),
            revision: view.long(24),
            spans: (HIGHLIGHT_SIZE..bytes.len())
                .step_by(HIGHLIGHT_SPAN_SIZE)
                .map(|span| HighlightSpan {
                    start: view.long(span),
                    end: view.long(span + 8),
                    style: view.int(span + 16),
                })
                .collect(),
        };
        if highlight.revision == 0 {
            return Err(view.invalid("has revision 0"));
        }
        let mut before = 0;
        for (index, span) in highlight.spans.iter().enumerate() {
            let problem = if word(&spans[index], 20) != Some(0) {
                "has a reserved field that is not 0"
            } else if span.start >= span.end {
                "is empty or starts after it ends"
            } else if span.start < before {
                "starts before the previous one ends"
            } else {
                before = span.end;
                continue;
            };
            return Err(view.invalid(&format!("has span {index} that {problem}")));
        }
        Ok(highlight)
    }
}

impl Highlight {
    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.revision);
        writer.word(self.spans.len());
        writer.word(0);
        for span in &self.spans {
            writer.long(span.start);
            writer.long(span.end);
            writer.int(span.style);
            writer.word(0);
        }
        writer.finish()
    }
}

impl RenderTree<'_> {
    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.surface);
        writer.long(self.document);
        writer.long(self.revision);
        writer.word(self.nodes.len());
        writer.word(0);
        let mut data = RENDER_TREE_SIZE + self.nodes.len() * RENDER_NODE_SIZE;
        for node in &self.nodes {
            // The flags are the upper half, and there are none.
            let (kind, value) = match node.kind {
                NodeKind::Column => (1, 0),
                NodeKind::Row => (2, 0),
                NodeKind::Text => (3, 0),
                NodeKind::Border(width) => (4, width),
                NodeKind::Table(columns) => (5, columns),
                NodeKind::TableRow => (6, 0),
                NodeKind::TableCell => (7, 0),
                NodeKind::Image(ImageFolder::Plugin) => (8, 0),
                NodeKind::Image(ImageFolder::Document) => (8, 1),
            };
            writer.int(kind);
            // No parent is all ones, as is one that no tree can have.
            writer.word(node.parent.unwrap_or(usize::MAX));
            writer.int(node.style);
            writer.int(value);
            writer.span(data, node.text);
            data += node.text.len();
        }
        for node in &self.nodes {
            writer.bytes.extend(node.text.as_bytes());
        }
        writer.finish()
    }
}

impl<'a> RenderTree<'a> {
    /// The bytes of each node's text, not read yet: steps 1 to 7 of section
    /// 3.4.
    fn texts(bytes: &'a [u8]) -> Result<Vec<&'a [u8]>, Refusal> {
        let view = View::new(bytes, Self::MAGIC, RENDER_TREE_SIZE, "the tree")?;
        let count = view.count(40, MAX_RENDER_NODES)?;
        let data = RENDER_TREE_SIZE + count * RENDER_NODE_SIZE;
        if data > bytes.len() {
            return Err(view.refuse(Status::BadLength, "ends inside its nodes"));
        }
        let nodes = (RENDER_TREE_SIZE..data).step_by(RENDER_NODE_SIZE);
        nodes.map(|node| view.span(node + 16, data)).collect()
    }
}

impl<'a> Record<'a> for RenderTree<'a> {
    const MAGIC: [u8; 4] = *b"PRND";

    fn read(bytes: &'a [u8]) -> Result<Self, Refusal> {
        let texts = Self::texts(bytes)?;
        let view = View {
            bytes,
            what: "the tree",
        };
        let texts: Vec<&str> = texts
            .into_iter()
            .map(|text| view.utf8(text))
            .collect::<Result<_, _>>()?;
        if word(bytes, 44) != Some(0) {
            return Err(view.invalid("has a reserved field that is not 0"));
        }
        if texts.is_empty() {
            return Err(view.invalid("has no nodes"));
        }
        let mut tree = Self {
            surface: view.long(16),
            document: view.long(24),
            revision: view.long(32),
            nodes: Vec::with_capacity(texts.len()),
        };
        if (tree.document == 0) != (tree.revision == 0) {
            return Err(view.invalid("names a document or a revision without the other"));
        }
        // How many children each node has so far.
        let mut children = vec![0_u32; texts.len()];
        for (index, text) in texts.into_iter().enumerate() {
            let at = RENDER_TREE_SIZE + index * RENDER_NODE_SIZE;
            let node = tree.node(&view, at, text).and_then(|node| {
                if let Some(parent) = node.parent {
                    children[parent] += 1;
                    if let NodeKind::TableRow = tree.nodes[parent].kind
                        && let Some(NodeKind::Table(columns)) = tree.nodes[parent]
                            .parent
                            .map(|table| tree.nodes[table].kind)
                        && children[parent] > columns
                    {
                        return Err("is a cell more than its table has columns");
                    }
                }
                Ok(node)
            });
            match node {
                Ok(node) => tree.nodes.push(node),
                Err(reason) => {
                    return Err(view.invalid(&format!("has node {index} that {reason}")));
                }
            }
        }
        Ok(tree)
    }
}

impl<'a> RenderTree<'a> {
    /// The next node, whose bytes are at `at`, or what is wrong with it.
    fn node(
        &self,
        view: &View<'_>,
        at: usize,
        text: &'a str,
    ) -> Result<RenderNode<'a>, &'static str> {
        let value = view.int(at + 12);
        let kind = match view.int(at) {
            1 => NodeKind::Column,
            2 => NodeKind::Row,
            3 => NodeKind::Text,
            4 if value <= 16 => NodeKind::Border(value),
            5 if (1..=64).contains(&value) => NodeKind::Table(value),
            6 => NodeKind::TableRow,
            7 => NodeKind::TableCell,
            8 if value == 0 => NodeKind::Image(ImageFolder::Plugin),
            8 if value == 1 && self.document != 0 => NodeKind::Image(ImageFolder::Document),
            4 | 5 | 8 => return Err("has a value that its kind does not allow"),
            // The flags are the upper half.
            _ => return Err("has a kind or a flag that is unknown"),
        };
        let valued = matches!(
            kind,
            NodeKind::Border(_) | NodeKind::Table(_) | NodeKind::Image(_)
        );
        if !valued && value != 0 {
            return Err("has a value that its kind does not allow");
        }
        match kind {
            NodeKind::Text => {}
            NodeKind::Image(_) => {
                if !is_image_path(text) {
                    return Err("has a path that is not one of an image in its folder");
                }
            }
            _ if !text.is_empty() => return Err("has a text, which its kind does not allow"),
            _ => {}
        }
        let parent = match (view.int(at + 4), self.nodes.len()) {
            (u32::MAX, 0) => None,
            (parent, count) => {
                let parent = usize::try_from(parent).unwrap_or(usize::MAX);
                Some(parent)
                    .filter(|&parent| parent < count)
                    .map(Some)
                    .ok_or("does not come after its parent")?
            }
        };
        let parent_kind = parent.map(|parent| self.nodes[parent].kind);
        let fits = match (parent_kind, kind) {
            (Some(NodeKind::Text | NodeKind::Image(_)), _) => false,
            (Some(NodeKind::Table(_)), _) | (_, NodeKind::TableRow) => {
                matches!(
                    (parent_kind, kind),
                    (Some(NodeKind::Table(_)), NodeKind::TableRow)
                )
            }
            (Some(NodeKind::TableRow), _) | (_, NodeKind::TableCell) => {
                parent_kind == Some(NodeKind::TableRow) && kind == NodeKind::TableCell
            }
            _ => true,
        };
        if !fits {
            return Err("cannot be where it is");
        }
        Ok(RenderNode {
            kind,
            parent,
            style: view.int(at + 8),
            text,
        })
    }
}

/// Whether `path` is one that an image may have (section 7.8). A backslash or
/// a colon could lead out of the folder on Windows, so no path has one.
fn is_image_path(path: &str) -> bool {
    let relative = !path.starts_with(['/', '\u{feff}']) && !path.contains(['\\', ':', '\0']);
    let inside = path.split('/').all(|part| part != "..");
    let end = path.rsplit_once('.').map(|(_, end)| end);
    let image = end.is_some_and(|end| {
        ["png", "svg"]
            .iter()
            .any(|known| end.eq_ignore_ascii_case(known))
    });
    relative && inside && image
}

impl<'a> Record<'a> for TextChunk<'a> {
    const MAGIC: [u8; 4] = *b"PTXT";

    fn read(bytes: &'a [u8]) -> Result<Self, Refusal> {
        let view = View::new(bytes, Self::MAGIC, TEXT_CHUNK_SIZE, "the text chunk")?;
        let chunk = Self {
            document: view.long(16),
            revision: view.long(24),
            start: view.long(32),
            length: view.long(48),
            text: view.utf8(view.span(56, TEXT_CHUNK_SIZE)?)?,
        };
        if chunk.revision == 0 {
            return Err(view.invalid("has revision 0"));
        }
        let end = chunk.start.checked_add(chunk.text.len() as u64);
        if end != Some(view.long(40)) {
            return Err(view.invalid("does not end where its text does"));
        }
        if end > Some(chunk.length) {
            return Err(view.invalid("ends after its document"));
        }
        Ok(chunk)
    }
}

impl TextChunk<'_> {
    /// The size of a chunk without text.
    pub const EMPTY_SIZE: usize = TEXT_CHUNK_SIZE;

    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.revision);
        writer.long(self.start);
        writer.long(self.start + self.text.len() as u64);
        writer.long(self.length);
        writer.span(TEXT_CHUNK_SIZE, self.text);
        writer.bytes.extend(self.text.as_bytes());
        writer.finish()
    }
}

impl Record<'_> for EditResult {
    const MAGIC: [u8; 4] = *b"PEDR";

    fn read(bytes: &[u8]) -> Result<Self, Refusal> {
        let view = View::new(bytes, Self::MAGIC, EDIT_RESULT_SIZE, "the edit result")?;
        if bytes.len() != EDIT_RESULT_SIZE {
            return Err(view.refuse(Status::BadSize, "has a bad size"));
        }
        let result = Self {
            document: view.long(16),
            revision: view.long(24),
        };
        if result.revision == 0 {
            return Err(view.invalid("has revision 0"));
        }
        Ok(result)
    }
}

impl EditResult {
    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.revision);
        debug_assert_eq!(writer.bytes.len(), EDIT_RESULT_SIZE);
        writer.finish()
    }
}

impl<'a> Record<'a> for Command<'a> {
    const MAGIC: [u8; 4] = *b"PCMD";

    fn read(bytes: &'a [u8]) -> Result<Self, Refusal> {
        let view = View::new(bytes, Self::MAGIC, COMMAND_SIZE, "the command")?;
        // Both spans are checked before the first text (section 3.4).
        let command = view.span(48, COMMAND_SIZE)?;
        let arguments = view.span(56, COMMAND_SIZE)?;
        let command = Self {
            document: view.long(16),
            revision: view.long(24),
            anchor: view.long(32),
            head: view.long(40),
            command: view.utf8(command)?,
            arguments: view.utf8(arguments)?,
        };
        view.protocol(command.command)?;
        view.protocol(command.arguments)?;
        view.identifier(command.command)?;
        if (command.document == 0) != (command.revision == 0) {
            return Err(view.invalid("names a document or a revision without the other"));
        }
        if command.document == 0 && (command.anchor, command.head) != (0, 0) {
            return Err(view.invalid("has a selection without a document"));
        }
        Ok(command)
    }
}

impl Command<'_> {
    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.revision);
        writer.long(self.anchor);
        writer.long(self.head);
        writer.span(COMMAND_SIZE, self.command);
        writer.span(COMMAND_SIZE + self.command.len(), self.arguments);
        writer.bytes.extend(self.command.as_bytes());
        writer.bytes.extend(self.arguments.as_bytes());
        writer.finish()
    }
}

impl<'a> Record<'a> for Transform<'a> {
    const MAGIC: [u8; 4] = *b"PTRF";

    fn read(bytes: &'a [u8]) -> Result<Self, Refusal> {
        let view = View::new(bytes, Self::MAGIC, TRANSFORM_SIZE, "the transform")?;
        let transform = view.span(48, TRANSFORM_SIZE)?;
        let text = view.span(56, TRANSFORM_SIZE)?;
        let (transform, text) = (view.utf8(transform)?, view.utf8(text)?);
        view.protocol(transform)?;
        view.identifier(transform)?;
        let (revision, start, end) = view.place()?;
        if end - start != text.len() as u64 {
            return Err(view.invalid("does not end where its text does"));
        }
        Ok(Self {
            document: view.long(16),
            revision,
            start,
            transform,
            text,
        })
    }
}

impl Transform<'_> {
    /// The size of a record without its texts.
    pub const EMPTY_SIZE: usize = TRANSFORM_SIZE;

    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.revision);
        writer.long(self.start);
        writer.long(self.start + self.text.len() as u64);
        writer.span(TRANSFORM_SIZE, self.transform);
        writer.span(TRANSFORM_SIZE + self.transform.len(), self.text);
        writer.bytes.extend(self.transform.as_bytes());
        writer.bytes.extend(self.text.as_bytes());
        writer.finish()
    }
}

impl<'a> Record<'a> for HighlightRequest<'a> {
    const MAGIC: [u8; 4] = *b"PHRQ";

    fn read(bytes: &'a [u8]) -> Result<Self, Refusal> {
        let what = "the highlight request";
        let view = View::new(bytes, Self::MAGIC, HIGHLIGHT_REQUEST_SIZE, what)?;
        let highlighter = view.span(48, HIGHLIGHT_REQUEST_SIZE)?;
        let language = view.span(56, HIGHLIGHT_REQUEST_SIZE)?;
        let (highlighter, language) = (view.utf8(highlighter)?, view.utf8(language)?);
        for text in [highlighter, language] {
            view.protocol(text)?;
            view.identifier(text)?;
        }
        let (revision, start, end) = view.place()?;
        Ok(Self {
            document: view.long(16),
            revision,
            start,
            end,
            highlighter,
            language,
        })
    }
}

impl HighlightRequest<'_> {
    /// The record's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::new(Self::MAGIC);
        writer.long(self.document);
        writer.long(self.revision);
        writer.long(self.start);
        writer.long(self.end);
        let language = HIGHLIGHT_REQUEST_SIZE + self.highlighter.len();
        writer.span(HIGHLIGHT_REQUEST_SIZE, self.highlighter);
        writer.span(language, self.language);
        writer.bytes.extend(self.highlighter.as_bytes());
        writer.bytes.extend(self.language.as_bytes());
        writer.finish()
    }
}

/// The little-endian `u32` at `at`.
fn word(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

/// A record whose header is checked: its bytes hold at least the fixed part.
struct View<'a> {
    bytes: &'a [u8],
    /// What the record is, for the messages.
    what: &'static str,
}

impl<'a> View<'a> {
    /// Steps 1 to 5 of section 3.4.
    fn new(
        bytes: &'a [u8],
        magic: [u8; 4],
        fixed: usize,
        what: &'static str,
    ) -> Result<Self, Refusal> {
        let view = Self { bytes, what };
        let size_error = || view.refuse(Status::BadSize, "has a bad size");
        let header = bytes.get(..HEADER_SIZE).ok_or_else(size_error)?;
        if header[..4] != magic {
            return Err(view.refuse(Status::BadMagic, "has a wrong magic number"));
        }
        if header[4..6] != ABI_VERSION.to_le_bytes() {
            return Err(view.refuse(Status::BadVersion, "has another ABI version"));
        }
        if header[6..8] != [0; 2] || header[12..] != [0; 4] {
            return Err(view.invalid("has a reserved field that is not 0"));
        }
        if bytes.len() < fixed || word(bytes, 8) != Some(bytes.len()) {
            return Err(size_error());
        }
        Ok(view)
    }

    fn refuse(&self, status: Status, reason: &str) -> Refusal {
        Refusal::new(status, format!("{} {reason}", self.what))
    }

    fn invalid(&self, reason: &str) -> Refusal {
        self.refuse(Status::InvalidArgument, reason)
    }

    /// Step 6: the count at `at`, at most `limit`.
    fn count(&self, at: usize, limit: usize) -> Result<usize, Refusal> {
        word(self.bytes, at)
            .filter(|&count| count <= limit)
            .ok_or_else(|| {
                self.refuse(
                    Status::LimitExceeded,
                    &format!("has more than {limit} entries"),
                )
            })
    }

    /// The little-endian `u64` at `at`, which lies inside the fixed part or
    /// an array that fits.
    fn long(&self, at: usize) -> u64 {
        let mut long = [0; 8];
        long.copy_from_slice(&self.bytes[at..at + 8]);
        u64::from_le_bytes(long)
    }

    /// The same for a `u32`.
    fn int(&self, at: usize) -> u32 {
        let mut int = [0; 4];
        int.copy_from_slice(&self.bytes[at..at + 4]);
        u32::from_le_bytes(int)
    }

    /// Step 7: the bytes that the span at `at` names, which start at `data`
    /// or later.
    fn span(&self, at: usize, data: usize) -> Result<&'a [u8], Refusal> {
        let bytes = match (word(self.bytes, at), word(self.bytes, at + 4)) {
            (Some(0), Some(0)) => Some(&[][..]),
            (Some(start), Some(length)) if start >= data && length > 0 => start
                .checked_add(length)
                .and_then(|end| self.bytes.get(start..end)),
            _ => None,
        };
        bytes.ok_or_else(|| self.refuse(Status::BadLength, "names text outside its data"))
    }

    /// The rules of section 3.3 for a protocol string.
    fn protocol(&self, text: &str) -> Result<(), Refusal> {
        if text.starts_with('\u{feff}') || text.contains('\0') {
            return Err(self.invalid("holds text with a byte order mark or a U+0000"));
        }
        Ok(())
    }

    /// Refuses a field without the identifier it must have.
    fn identifier(&self, text: &str) -> Result<(), Refusal> {
        if text.is_empty() {
            return Err(self.invalid("has no identifier"));
        }
        Ok(())
    }

    /// The revision and the range that the input of a highlighter or a
    /// transform has at the same places.
    fn place(&self) -> Result<(u64, u64, u64), Refusal> {
        let (revision, start, end) = (self.long(24), self.long(32), self.long(40));
        if revision == 0 {
            return Err(self.invalid("has revision 0"));
        }
        if start > end {
            return Err(self.invalid("starts after it ends"));
        }
        Ok((revision, start, end))
    }

    /// Step 8.
    fn utf8(&self, text: &'a [u8]) -> Result<&'a str, Refusal> {
        std::str::from_utf8(text)
            .map_err(|_| self.refuse(Status::InvalidUtf8, "holds text that is not UTF-8"))
    }
}

/// A record in the making. A message is far smaller than 4 GiB, so every
/// length fits 32 bits; a larger record gets a size that no reader takes.
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn new(magic: [u8; 4]) -> Self {
        let mut bytes = magic.to_vec();
        bytes.extend(ABI_VERSION.to_le_bytes());
        // Flags, the size that `finish` sets, and the reserved field.
        bytes.resize(HEADER_SIZE, 0);
        Self { bytes }
    }

    fn word(&mut self, value: usize) {
        self.int(u32::try_from(value).unwrap_or(u32::MAX));
    }

    fn int(&mut self, value: u32) {
        self.bytes.extend(value.to_le_bytes());
    }

    fn long(&mut self, value: u64) {
        self.bytes.extend(value.to_le_bytes());
    }

    fn span(&mut self, start: usize, text: &str) {
        self.word(if text.is_empty() { 0 } else { start });
        self.word(text.len());
    }

    fn finish(mut self) -> Vec<u8> {
        let size = u32::try_from(self.bytes.len()).unwrap_or(u32::MAX);
        self.bytes[8..12].copy_from_slice(&size.to_le_bytes());
        self.bytes
    }
}

#[cfg(test)]
mod tests;
