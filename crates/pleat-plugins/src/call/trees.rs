//! The trees of panels and surfaces that a call sends (section 7.8).

use std::collections::HashSet;

use pleat_plugin_api::{
    Items, NodeKind, Record, Refusal, RenderTree, Status, read_items, tree_text_size,
};
use pleat_strings::plugins as strings;

use super::document::stale_document;
use super::{Answer, Call, FUEL_PER_ITEM, fuel_for, item};
use crate::parts::PartAnswer;
use crate::surfaces::{Node, StagedTree, TREE_ROOM, Tree, tree_size};

impl Call {
    pub(super) fn surface_update(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        self.charge_trees(input)?;
        let Items { items, batch } = read_items::<RenderTree>(input)?;
        let mut surfaces = HashSet::new();
        for (index, tree) in items.iter().enumerate() {
            if !surfaces.insert(tree.surface) {
                let twice = strings::reason::SURFACE_TWICE.to_owned();
                return Err(Refusal::new(Status::InvalidArgument, twice).in_item(index));
            }
        }
        self.stage_trees(&items, batch)?;
        Ok(Vec::new())
    }

    /// Stages the tree that a `render` invocation wrote, like the input of a
    /// `surface_update` request. It is for the surface and the document that
    /// the plugin received (section 11.8).
    pub(super) fn render_output(&mut self, output: &[u8]) -> Answer<()> {
        // Not a batch, which a request may be.
        if !output.starts_with(&RenderTree::MAGIC) {
            return RenderTree::read(output).map(drop);
        }
        self.charge_trees(output)?;
        let tree = RenderTree::read(output)?;
        let other = self.transaction.rendering.is_none_or(|rendering| {
            tree.surface != rendering.surface || (tree.document != 0) != rendering.document_bound
        });
        if other {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::OTHER_SURFACE.to_owned(),
            ));
        }
        if self.transaction.rendering.is_some_and(|r| r.is_part) {
            return self.stage_part(&tree);
        }
        self.stage_trees(&[tree], false)
    }

    /// Stages the tree of a part. Pleat keeps few of them, those near what the
    /// user sees, so it counts by itself.
    fn stage_part(&mut self, tree: &RenderTree<'_>) -> Answer<()> {
        let look = self.surfaces.len() as u64;
        self.charge(tree.nodes.len() as u64 * FUEL_PER_ITEM + look)?;
        self.check_tree(tree)?;
        let limit = self.message_limit.saturating_mul(TREE_ROOM);
        if size_of_tree(tree) > limit {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::trees_too_large(&limit),
            ));
        }
        self.transaction.answer = Some(PartAnswer::Tree(kept_tree(tree)));
        Ok(())
    }

    /// Takes the fuel for reading trees, whose texts may overlap, so they can
    /// be far longer than the input, which is paid for.
    fn charge_trees(&mut self, input: &[u8]) -> Answer<()> {
        let more = tree_text_size(input).saturating_sub(input.len() as u64);
        self.charge(fuel_for(more))
    }

    /// Stages trees of distinct surfaces, or none of them.
    fn stage_trees(&mut self, trees: &[RenderTree<'_>], batch: bool) -> Answer<()> {
        let nodes = trees.iter().map(|tree| tree.nodes.len() as u64);
        let look = trees.len() as u64 * self.surfaces.len() as u64;
        self.charge(nodes.sum::<u64>() * FUEL_PER_ITEM + look)?;
        let limit = self.message_limit.saturating_mul(TREE_ROOM);
        let mut replaced = 0;
        let mut added = 0_usize;
        let mut places = Vec::new();
        for (index, tree) in trees.iter().enumerate() {
            let place = self.check_tree(tree);
            let place = place.map_err(|refusal| item(batch, index, refusal))?;
            if self.surfaces[place].in_parts {
                let whole = strings::reason::TREE_OF_A_VIEW_IN_PARTS.to_owned();
                let refusal = Refusal::new(Status::Unsupported, whole);
                return Err(item(batch, index, refusal));
            }
            let size = size_of_tree(tree);
            replaced += self.surfaces[place].shown;
            added = added.saturating_add(size);
            places.push((place, size));
        }
        // A batch counts as a whole, whatever the order of its trees.
        let kept = (self.trees_size - replaced).saturating_add(added);
        if kept > limit {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::trees_too_large(&limit),
            ));
        }
        self.trees_size = kept;
        for (tree, (place, size)) in trees.iter().zip(places) {
            self.surfaces[place].shown = 0;
            let staged = StagedTree {
                surface: tree.surface,
                revision: tree.revision,
                size,
                tree: kept_tree(tree),
            };
            self.transaction.trees.push((self.plugin, staged));
        }
        Ok(())
    }

    /// Checks what a tree names. Returns the place of its surface.
    fn check_tree(&self, tree: &RenderTree<'_>) -> Answer<usize> {
        let mut surfaces = self.surfaces.iter();
        let place = surfaces.position(|own| own.handle == tree.surface);
        let place = place.ok_or_else(|| {
            Refusal::new(
                Status::StaleHandle,
                strings::reason::STALE_SURFACE.to_owned(),
            )
        })?;
        let styles = self.surfaces[place].styles;
        for (index, node) in tree.nodes.iter().enumerate() {
            if usize::try_from(node.style).map_or(true, |style| style >= styles) {
                return Err(Refusal::new(
                    Status::InvalidArgument,
                    strings::reason::unknown_node_style(&index, &node.style, &styles),
                ));
            }
        }
        let mut kinds = tree.nodes.iter().map(|node| node.kind);
        if !self.surfaces[place].panel
            && kinds.any(|kind| matches!(kind, NodeKind::Button(_) | NodeKind::Input(_)))
        {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::BUTTON_OUTSIDE_A_PANEL.to_owned(),
            ));
        }
        if self.surfaces[place].view {
            let document = self.transaction.document.as_ref();
            let shown = document.and_then(|document| document.handle);
            if Some(tree.document) != shown {
                return Err(Refusal::new(
                    Status::InvalidArgument,
                    strings::reason::OTHER_DOCUMENT.to_owned(),
                ));
            }
        }
        if tree.document != 0 {
            let document = self.transaction.document.as_ref();
            let document = document.ok_or_else(stale_document)?;
            document.check(tree.document, tree.revision)?;
        }
        Ok(place)
    }
}

/// The bytes that `tree` takes in memory as Pleat keeps it.
fn size_of_tree(tree: &RenderTree<'_>) -> usize {
    let text = tree.nodes.iter().map(|node| node.text.len()).sum();
    tree_size(tree.nodes.len(), text)
}

/// `tree` as Pleat keeps it.
fn kept_tree(tree: &RenderTree<'_>) -> Tree {
    let nodes = tree.nodes.iter().map(|node| Node {
        kind: node.kind,
        parent: node.parent,
        style: usize::try_from(node.style).unwrap_or(usize::MAX),
        text: node.text.to_owned(),
    });
    Tree {
        // The buffer counts from 0.
        revision: tree.revision.checked_sub(1),
        nodes: nodes.collect(),
    }
}
