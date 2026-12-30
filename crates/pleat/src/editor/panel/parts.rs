//! The drawing of a document in parts (plan increment 13f): the visible trees
//! stand below each other, and only these are laid out.

use std::collections::HashSet;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, Div, Pixels, ScrollEvent, SharedString,
    Window, canvas, div, point, prelude::*, px, size,
};
use pleat_kernel::TextChange;
use pleat_plugins::PartAnswer;

use super::pieces::{Ask, Pieces, Placed, Work};
use super::{Folders, MARGIN, Panel, pictures, space};
use crate::strings;

impl Panel {
    /// The document and the revision that its parts are of, if it has parts.
    pub(in crate::editor) fn text_of_parts(&self) -> Option<(u64, u64)> {
        self.pieces.as_ref().map(Pieces::text)
    }

    /// Its parts follow the document to `text`, which has `length` bytes.
    pub(in crate::editor) fn follow_text(
        &mut self,
        text: (u64, u64),
        changes: Option<Vec<TextChange>>,
        length: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(pieces) = &mut self.pieces {
            pieces.follow(text, changes, length);
        } else {
            // What a renderer without parts drew goes when the first part is there.
            self.tree = None;
            self.pieces = Some(Pieces::new(text, length));
        }
        cx.notify();
    }

    /// What to ask the renderer now, if something is missing.
    pub(in crate::editor) fn next_question(&mut self) -> Option<Ask> {
        self.pieces.as_mut().and_then(Pieces::next_question)
    }

    /// Takes the answer to the last question.
    pub(in crate::editor) fn take_answer(&mut self, answer: PartAnswer, cx: &mut Context<Self>) {
        let Some(pieces) = &mut self.pieces else {
            return;
        };
        match answer {
            PartAnswer::Outline(parts) => pieces.take_outline(parts),
            PartAnswer::Tree(tree) => {
                let new: HashSet<_> = pictures::names(&tree.nodes).into_iter().collect();
                pieces.take_tree(tree);
                self.follow_pictures(|name| !new.contains(name), !new.is_empty(), cx);
            }
        }
        cx.notify();
    }

    /// Shows the images of the parts that it keeps. Those that `keeps` names are not
    /// loaded anew. Without a `must`, nothing happens if they are the same images.
    fn follow_pictures(
        &mut self,
        keeps: impl Fn(&pictures::Name) -> bool,
        must: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(pieces) = &self.pieces else {
            return;
        };
        let nodes: Vec<_> = pieces.trees().flat_map(|tree| &tree.nodes).collect();
        if must || !self.pictures.are(&pictures::names(nodes.iter().copied())) {
            let space = space((self.space, self.scale));
            self.pictures.follow(nodes, &self.folders, space, keeps, cx);
        }
    }

    /// Draws its parts with these styles and folders, in a view of this width on a
    /// display with this scale.
    pub(in crate::editor) fn follow_look(
        &mut self,
        styles: &[String],
        folders: &Folders,
        (width, scale): (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if self.styles != styles {
            self.styles = styles.to_vec();
            cx.notify();
        }
        let is_same = (self.space, self.scale) == (width, scale) && self.folders == *folders;
        if !is_same {
            (self.space, self.scale) = (width, scale);
            self.folders = folders.clone();
            self.follow_pictures(|_| false, true, cx);
            cx.notify();
        }
    }

    /// The renderer failed for this text.
    pub(in crate::editor) fn fail_parts(&mut self) {
        if let Some(pieces) = &mut self.pieces {
            pieces.fail();
        }
    }

    /// The renderer that failed may be asked again.
    pub(in crate::editor) fn retry_parts(&mut self) {
        if let Some(pieces) = &mut self.pieces {
            pieces.retry();
        }
    }

    /// Another instance of the plugin answers from now on.
    pub(in crate::editor) fn forget_parts(&mut self) {
        if let Some(pieces) = &mut self.pieces {
            pieces.forget();
        }
    }

    /// Whether it shows a part that is not of the text as it is. None without parts.
    pub(in crate::editor) fn has_old_parts(&self) -> Option<bool> {
        self.pieces.as_ref().map(Pieces::is_outdated)
    }

    /// Goes to the beginning of the document, or to its end.
    pub(in crate::editor) fn go_to(&mut self, is_end: bool, cx: &mut Context<Self>) {
        match &mut self.pieces {
            Some(pieces) if is_end => pieces.go_to_end(),
            Some(pieces) => pieces.go_to_start(),
            None => self.scroll_by(px(if is_end { f32::MAX } else { f32::MIN }), cx),
        }
        cx.notify();
    }

    /// What it did since the last call, for the smoke driver. None without parts.
    pub(in crate::editor) fn take_work(&mut self) -> Option<Work> {
        self.pieces.as_mut().map(Pieces::take_work)
    }

    /// The place of the parts, below the `problem`. As long as there is none, it says
    /// that it is `empty`.
    pub(super) fn parts_element(
        &self,
        problem: Option<Div>,
        empty: Option<&'static str>,
        cx: &Context<Self>,
    ) -> Div {
        let margin = px(f32::from(MARGIN));
        let empty = empty.map(|empty| {
            let text = self.text(SharedString::from(empty));
            div().absolute().top(margin).left(margin).child(text)
        });
        let problem = problem.map(|problem| div().flex_none().px(margin).pt(margin).child(problem));
        let panel = cx.entity();
        let parts = canvas(
            move |bounds, window, cx| {
                panel.update(cx, |panel, cx| panel.place_parts(bounds, window, cx))
            },
            |_, mut parts, window, cx| {
                for part in &mut parts {
                    part.paint(window, cx);
                }
            },
        );
        let scroll = cx.listener(|panel: &mut Self, event: &ScrollEvent, window, cx| {
            let distance = event.delta.pixel_delta(window.line_height()).y;
            if distance != px(0.) {
                panel.scroll_by(-distance, cx);
            }
        });
        let place = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .on_scroll(scroll)
            .child(parts.size_full())
            .children(empty);
        let element = div().flex_1().min_h_0().flex().flex_col();
        element.children(problem).child(place)
    }

    /// Lays out the parts that are visible in `bounds`.
    fn place_parts(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(mut pieces) = self.pieces.take() else {
            return Vec::new();
        };
        let margin = px(f32::from(MARGIN));
        let width = (bounds.size.width - margin * 2.).max(px(1.));
        let view = (f32::from(width), f32::from(bounds.size.height));
        let placed = pieces.place(view, |tree, may_be, is_rest| {
            let content = match tree {
                Some(tree) if tree.nodes.is_empty() => {
                    self.text(strings::PART_TOO_LARGE.into()).into_any_element()
                }
                Some(tree) => self.draw(&tree.nodes, window, cx),
                None if is_rest => self
                    .text(strings::DOCUMENT_GOES_ON.into())
                    .into_any_element(),
                None => return (None, may_be),
            };
            let mut element = div().w(width).child(content).into_any_element();
            let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
            let cx: &mut App = cx;
            let size = element.layout_as_root(room, window, cx);
            (Some(element), f32::from(size.height))
        });
        self.pieces = Some(pieces);
        let left = bounds.left() + margin;
        let elements = placed.into_iter().filter_map(|Placed { item, top }| {
            let mut element = item?;
            element.prepaint_at(point(left, bounds.top() + px(top)), window, cx);
            Some(element)
        });
        elements.collect()
    }
}
