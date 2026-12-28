//! What a plugin shows in a panel or a surface (`docs/abi/v1.md`, section
//! 7.8), as nodes that hold their children.

use pleat_plugin_api::{ImageFolder, NodeKind, RenderNode, RenderTree, TextStyle};

/// A part of a panel or a surface, with the parts inside it.
///
/// Its style is the index of a name in the list that the panel or surface
/// registered, 0 unless [`Node::style`] sets another one, so the list has at
/// least one name. Pleat checks the
/// whole tree and refuses it with the reason, for example when a row is
/// longer than its table is wide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    kind: NodeKind,
    style: u32,
    text: String,
    children: Vec<Self>,
}

impl Node {
    const fn new(kind: NodeKind, text: String, children: Vec<Self>) -> Self {
        Self {
            kind,
            style: 0,
            text,
            children,
        }
    }

    /// Nodes below each other.
    #[must_use]
    pub const fn column(children: Vec<Self>) -> Self {
        Self::new(NodeKind::Column, String::new(), children)
    }

    /// Nodes next to each other.
    #[must_use]
    pub const fn row(children: Vec<Self>) -> Self {
        Self::new(NodeKind::Row, String::new(), children)
    }

    /// A run of text.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::styled(text, TextStyle::PLAIN)
    }

    /// A run of text that looks like this.
    #[must_use]
    pub fn styled(text: impl Into<String>, style: TextStyle) -> Self {
        Self::new(NodeKind::Text(style), text.into(), Vec::new())
    }

    /// One text that wraps as a whole. Its parts are texts, at least one, and
    /// all have the size of the first one.
    #[must_use]
    pub const fn paragraph(texts: Vec<Self>) -> Self {
        Self::new(NodeKind::Paragraph, String::new(), texts)
    }

    /// A line of `width` logical pixels, at most 16, on the left of nodes, as
    /// beside a quote.
    #[must_use]
    pub const fn left_border(width: u32, children: Vec<Self>) -> Self {
        Self::new(NodeKind::LeftBorder(width), String::new(), children)
    }

    /// A border of `width` logical pixels, at most 16, around nodes.
    #[must_use]
    pub const fn border(width: u32, children: Vec<Self>) -> Self {
        Self::new(NodeKind::Border(width), String::new(), children)
    }

    /// A table of 1 to 64 columns. Each row holds the nodes of its cells, at
    /// most one a column.
    #[must_use]
    pub fn table(columns: u32, rows: Vec<Vec<Self>>) -> Self {
        let cell = |node| Self::new(NodeKind::TableCell, String::new(), vec![node]);
        let row = |cells: Vec<Self>| {
            let cells = cells.into_iter().map(cell).collect();
            Self::new(NodeKind::TableRow, String::new(), cells)
        };
        let rows = rows.into_iter().map(row).collect();
        Self::new(NodeKind::Table(columns), String::new(), rows)
    }

    /// What the user can press, which looks like `children`, at least one. Pleat
    /// says so with [`Plugin::action`](crate::Plugin::action) and this number,
    /// which is not 0 and which no other button of the tree has. Only a panel can
    /// have buttons, and none is inside another one.
    #[must_use]
    pub const fn button(action: u16, children: Vec<Self>) -> Self {
        Self::new(NodeKind::Button(action), String::new(), children)
    }

    /// One line of text that the user can change, which starts with `text`: at most
    /// 4,096 bytes without a control character. Its number is one as a button has.
    /// Pleat gives the text to each [`Plugin::action`](crate::Plugin::action).
    ///
    /// The text of the user stays in the next tree that has the line with this
    /// number, unless `text` is another one than before. Only a panel can have one,
    /// at most 16 of them, and none in a button.
    #[must_use]
    pub fn input(action: u16, text: impl Into<String>) -> Self {
        Self::new(NodeKind::Input(action), text.into(), Vec::new())
    }

    /// A PNG or SVG file. Its `path` is relative to `folder`, separated by
    /// `/`, and does not leave it. Only a tree of a document can have one in
    /// [`ImageFolder::Document`].
    #[must_use]
    pub fn image(folder: ImageFolder, path: impl Into<String>) -> Self {
        Self::new(NodeKind::Image(folder), path.into(), Vec::new())
    }

    /// The same node in another style.
    #[must_use]
    pub const fn style(mut self, style: u32) -> Self {
        self.style = style;
        self
    }

    /// The text of a text node or an input line, or the path of an image; empty for
    /// others.
    #[must_use]
    pub fn content(&self) -> &str {
        &self.text
    }

    /// The nodes inside it.
    #[must_use]
    pub fn children(&self) -> &[Self] {
        &self.children
    }

    /// The record of the tree with this root. `document` is the handle and
    /// the revision of the document it was built from.
    pub(crate) fn write(&self, surface: u64, document: Option<(u64, u64)>) -> Vec<u8> {
        let (document, revision) = document.unwrap_or_default();
        // Each node comes before its children, and those before the next node
        // beside it. Without a call inside another one, however deep it is.
        let mut found = Vec::new();
        let mut open = vec![(None, self)];
        while let Some((parent, node)) = open.pop() {
            let children = node.children.iter().rev();
            open.extend(children.map(|child| (Some(found.len()), child)));
            found.push((parent, node));
        }
        let nodes = found.into_iter().map(|(parent, node)| RenderNode {
            kind: node.kind,
            parent,
            style: node.style,
            text: &node.text,
        });
        let tree = RenderTree {
            surface,
            document,
            revision,
            nodes: nodes.collect(),
        };
        tree.write()
    }
}

#[cfg(test)]
mod tests {
    use pleat_plugin_api::Record;

    use super::*;

    #[test]
    fn a_tree_is_written_with_each_node_before_what_is_inside() {
        let root = Node::column(vec![
            Node::text("title").style(2),
            Node::table(
                2,
                vec![
                    vec![Node::text("a"), Node::text("b")],
                    vec![Node::border(1, vec![Node::row(Vec::new())])],
                ],
            ),
            Node::image(ImageFolder::Document, "a/b.png"),
            Node::left_border(
                3,
                vec![Node::paragraph(vec![Node::styled("c", TextStyle::BOLD)])],
            ),
        ]);
        let bytes = root.write(5, Some((6, 7)));
        let tree = RenderTree::read(&bytes).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!((tree.surface, tree.document, tree.revision), (5, 6, 7));
        let nodes: Vec<_> = tree
            .nodes
            .iter()
            .map(|node| (node.kind, node.parent, node.style, node.text))
            .collect();
        assert_eq!(
            nodes,
            [
                (NodeKind::Column, None, 0, ""),
                (NodeKind::Text(TextStyle::PLAIN), Some(0), 2, "title"),
                (NodeKind::Table(2), Some(0), 0, ""),
                (NodeKind::TableRow, Some(2), 0, ""),
                (NodeKind::TableCell, Some(3), 0, ""),
                (NodeKind::Text(TextStyle::PLAIN), Some(4), 0, "a"),
                (NodeKind::TableCell, Some(3), 0, ""),
                (NodeKind::Text(TextStyle::PLAIN), Some(6), 0, "b"),
                (NodeKind::TableRow, Some(2), 0, ""),
                (NodeKind::TableCell, Some(8), 0, ""),
                (NodeKind::Border(1), Some(9), 0, ""),
                (NodeKind::Row, Some(10), 0, ""),
                (
                    NodeKind::Image(ImageFolder::Document),
                    Some(0),
                    0,
                    "a/b.png"
                ),
                (NodeKind::LeftBorder(3), Some(0), 0, ""),
                (NodeKind::Paragraph, Some(13), 0, ""),
                (NodeKind::Text(TextStyle::BOLD), Some(14), 0, "c"),
            ]
        );
        let alone = Node::text("a").write(5, None);
        let tree = RenderTree::read(&alone).map(|tree| (tree.document, tree.revision));
        assert_eq!(tree, Ok((0, 0)));
    }
}
