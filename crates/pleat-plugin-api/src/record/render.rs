//! The tree that a panel or a custom surface shows (section 7.8).

use super::Record;
use super::bytes::{View, Writer, word};
use crate::{MAX_RENDER_NODES, Refusal, Status};

const RENDER_TREE_SIZE: usize = 48;
const RENDER_NODE_SIZE: usize = 24;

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
    pub(super) fn texts(bytes: &'a [u8]) -> Result<Vec<&'a [u8]>, Refusal> {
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
