//! The sample plugin `lines.wat`, whose panel the window draws (plan
//! increment 11c2).

use pleat_kernel::Buffer;

use super::{named_files, trusted, wasm_with};
use crate::{
    Grants, Limits, Mode, NodeKind, PluginHost, Policy, Quarantine, RenderReason, Settings, Tree,
    Trigger,
};

const PANEL: &str = "example.lines.panel";

/// The tree of the panel for a document with this text.
fn tree(text: &str) -> Tree {
    let file = wasm_with(
        include_str!("../../samples/lines.wat"),
        include_str!("../../samples/lines.json"),
    );
    let files = [file];
    let settings = trusted(&files, |_| Mode::Lazy);
    let grants = Grants::new(["document.read", "ui.render"]);
    let grants = grants.unwrap_or_else(|error| panic!("{error}"));
    let quarantine = Quarantine::default();
    let mut host = PluginHost::new(named_files(&files), &Policy::Digest, &quarantine, |id| {
        Settings {
            grants: grants.clone(),
            // Enough to read a text of more than one chunk.
            limits: Limits {
                fuel: 100_000_000,
                ..Limits::default()
            },
            ..settings(id)
        }
    });
    let mut buffer = Buffer::from_text(text);
    host.trigger(Trigger::Command("example.lines.open"), &mut buffer);
    let size = (280, 600);
    let result = host.render_surface(PANEL, RenderReason::Open, size, &mut buffer);
    assert_eq!(result, Ok(()));
    assert_eq!(host.diagnostics(), []);
    let surfaces = host.surfaces();
    let [panel] = surfaces[..] else {
        panic!("{surfaces:?}");
    };
    assert_eq!((panel.id.as_str(), panel.title.as_str()), (PANEL, "Lines"));
    panel.tree.clone().unwrap_or_else(|| panic!("no tree"))
}

fn texts(tree: &Tree) -> Vec<&str> {
    let nodes = tree.nodes.iter();
    let texts = nodes.filter(|node| matches!(node.kind, NodeKind::Text(_)));
    texts.map(|node| node.text.as_str()).collect()
}

fn borders(tree: &Tree) -> usize {
    let nodes = tree.nodes.iter();
    nodes
        .filter(|node| node.kind == NodeKind::Border(1))
        .count()
}

#[test]
fn the_panel_counts_line_breaks_and_nests_as_many_borders() {
    let shown = tree("a\nb\n");
    assert_eq!(shown.revision, Some(0));
    assert_eq!(texts(&shown), ["Line breaks", "2", "inside"]);
    let parents: Vec<_> = shown.nodes.iter().map(|node| node.parent).collect();
    let column = Some(0);
    let table = [None, column, Some(1), Some(2), Some(3), Some(2), Some(5)];
    assert_eq!(parents[..7], table);
    assert_eq!(parents[7..], [column, Some(7), Some(8)]);
}

#[test]
fn the_panel_counts_in_empty_and_long_documents() {
    let empty = tree("");
    assert_eq!(texts(&empty), ["Line breaks", "0", "inside"]);
    assert_eq!(borders(&empty), 0);
    // More than one chunk of text, and more breaks than borders.
    let long = tree(&("\u{e9}".repeat(55) + "\n").repeat(10_050));
    assert_eq!(texts(&long), ["Line breaks", "10050", "inside"]);
    assert_eq!(borders(&long), 10_000);
}
