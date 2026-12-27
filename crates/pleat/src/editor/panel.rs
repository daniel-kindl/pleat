//! The panel of a plugin beside the text (plan increment 11c2, spec R-017).
//! The plugin describes it as a tree, and the window draws the tree.
//!
//! The panel is a view of its own that GPUI caches, so typing does not draw
//! it again. It never calls the plugin: the editor does, from its actions. The
//! views of a renderer (12l) are drawn in the same way.

mod pictures;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, Context, Corners, Div, Entity, Pixels, Rgba, ScrollHandle,
    SharedString, Size, StyleRefinement, Styled, Window, canvas, div, prelude::*, px, relative,
};
use pictures::{Folders, Pictures, Shown};
use pleat_config::Token;
use pleat_images::Space;
use pleat_plugins::{
    ImageFolder, Node, NodeKind, PluginError, RenderReason, Surface, SurfaceKind, Tree, Trigger,
};

use super::shell::list_width;
use super::{Editor, ShowPanel};
use crate::theme::{color, named};

/// The command that starts the sample plugin with a panel, until the
/// configuration says which panels are open (plan increment 12).
const SAMPLE_COMMAND: &str = "example.lines.open";

/// The panel's width in logical pixels.
const WIDTH: u16 = 280;

/// The width of the line on its left, in logical pixels.
const BORDER: u16 = 1;

/// The space around what it shows, in logical pixels.
const MARGIN: u16 = 8;

/// The most of the window's width that it takes, so the text stays visible.
const MOST_OF_WINDOW: f32 = 0.5;

/// The most of a row that its parts without text take together when others
/// have text, so the text stays readable.
const MOST_OF_ROW: f32 = 0.75;

/// How much more of the missing room in a row the parts with text give: they
/// can wrap, and an icon beside a long label keeps its size.
const TEXT_GIVES: f32 = 1000.;

/// What the window draws of a tree. A plugin may send much more, but GPUI
/// lays out a tree with one call inside another, and every node of it: a deep
/// one would overflow the stack, and a large one would stop the window.
const MOST_LEVELS: usize = 64;
const MOST_NODES: usize = 4096;
const MOST_TEXT: usize = 64 * 1024;

/// What the panel shows in place of a tree that is over a limit.
const TOO_LARGE: &str = "This panel is too large to show";
const VIEW_TOO_LARGE: &str = "This document is too large for a view";

/// The most characters of a panel's title that the window draws: the text
/// comes from the plugin and may be as long as a message.
const MOST_TITLE: usize = 80;

/// What it shows beside the title of a tree that is older than the text.
const OUTDATED: &str = "(out of date)";

/// The start of the message that F4 opened nothing.
const NOT_OPENED: &str = "The panel did not open";

/// What it shows without a tree, as after another document opened.
const EMPTY: &str = "Nothing to show";
const VIEW_EMPTY: &str = "Rendering\u{2026}";

/// A text that a frame painted. An image has its path and its size.
#[derive(Clone, Debug)]
pub struct PaintedText {
    pub text: SharedString,
    pub bounds: Bounds<Pixels>,
    /// The color of a text there.
    pub color: Rgba,
}

/// What the last frame with the panel painted.
type Painted = Rc<RefCell<Vec<PaintedText>>>;

/// Notes a text about what a frame painted at `bounds`, if it is visible.
fn note(painted: &Painted, text: SharedString, bounds: Bounds<Pixels>, window: &Window) {
    let shown = bounds.intersect(&window.content_mask().bounds);
    if shown.size.width > px(0.) && shown.size.height > px(0.) {
        painted.borrow_mut().push(PaintedText {
            text,
            bounds,
            color: window.text_style().color.into(),
        });
    }
}

/// What a tree is drawn for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Panel,
    /// A view of the document (R-016).
    Document,
}

/// The view of one panel, or of one renderer.
pub struct Panel {
    purpose: Purpose,
    id: String,
    title: SharedString,
    /// The theme tokens of the styles; a node has the index of one.
    styles: Vec<String>,
    tree: Option<Tree>,
    pictures: Pictures,
    /// The width and the folders that `pictures` were loaded for.
    space: f32,
    folders: Folders,
    /// Whether the text has changed since the tree was built (R-036).
    outdated: bool,
    /// Why there is no newer tree.
    problem: Option<SharedString>,
    scroll: ScrollHandle,
    painted: Painted,
}

impl Panel {
    fn of(surface: &Surface) -> Self {
        Self::new(Purpose::Panel, &surface.id, &surface.title, &surface.styles)
    }

    /// The one for the renderer `id` with this title.
    pub(super) fn of_renderer(id: &str, title: &str) -> Self {
        Self::new(Purpose::Document, id, title, &[])
    }

    fn new(purpose: Purpose, id: &str, title: &str, styles: &[String]) -> Self {
        Self {
            purpose,
            id: id.to_owned(),
            title: one_line(title).into(),
            styles: styles.to_vec(),
            tree: None,
            pictures: Pictures::default(),
            space: 0.,
            folders: Folders::default(),
            outdated: false,
            problem: None,
            scroll: ScrollHandle::new(),
            painted: Painted::default(),
        }
    }

    /// The view of it, which lets its images go when it closes.
    pub(super) fn open(self, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.on_release(|panel: &mut Self, cx| panel.pictures.release(cx))
                .detach();
            self
        })
    }

    /// Shows this tree, whose images are in `folders`, on a display with
    /// `scale` pixels for a logical one, in a panel of this width.
    fn show(
        &mut self,
        tree: Option<Tree>,
        folders: &Folders,
        (width, scale): (f32, f32),
        cx: &mut Context<Self>,
    ) {
        self.space = width;
        self.folders = folders.clone();
        let space = Space {
            width: (width - f32::from(BORDER + 2 * MARGIN)).max(1.),
            scale,
        };
        let nodes = tree.as_ref().map(|tree| &tree.nodes[..]);
        let nodes = nodes.filter(|nodes| is_drawable(nodes));
        self.pictures
            .follow(nodes.unwrap_or_default(), folders, space, cx);
        self.tree = tree;
        cx.notify();
    }

    /// Whether it is for the renderer or the surface `id`.
    pub(super) fn is_of(&self, id: &str) -> bool {
        self.id == id
    }

    /// Shows the tree of a view, if it is another one or has another width or
    /// other folders now, as after Save As.
    /// `styles` are the theme tokens of its nodes.
    pub(super) fn show_view(
        &mut self,
        tree: &Tree,
        styles: &[String],
        folders: &Folders,
        (width, scale): (f32, f32),
        cx: &mut Context<Self>,
    ) {
        let is_same = self.tree.as_ref() == Some(tree) && self.styles == styles;
        #[expect(clippy::float_cmp, reason = "it is the same number until a resize")]
        if !is_same || self.space != width || self.folders != *folders {
            self.styles = styles.to_vec();
            self.show(Some(tree.clone()), folders, (width, scale), cx);
        }
    }

    /// Says whether the tree is of an older text, and why there is no newer one.
    pub(super) fn mark(
        &mut self,
        outdated: bool,
        problem: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if (self.outdated, &self.problem) != (outdated, &problem) {
            self.outdated = outdated;
            self.problem = problem;
            cx.notify();
        }
    }

    /// Scrolls down by this much, or up, as far as there is something.
    pub(super) fn scroll_by(&self, distance: Pixels, cx: &mut Context<Self>) {
        let mut offset = self.scroll.offset();
        let most = self.scroll.max_offset().y;
        offset.y = (offset.y - distance).clamp(-most, px(0.));
        self.scroll.set_offset(offset);
        cx.notify();
    }

    /// The texts that the last frame painted, for the smoke driver.
    pub(super) fn painted(&self) -> Vec<PaintedText> {
        self.painted.borrow().clone()
    }

    /// A text that notes where a frame painted it.
    fn text(&self, text: SharedString) -> Div {
        let noted = text.clone();
        let painted = Rc::clone(&self.painted);
        div().child(text).relative().child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| note(&painted, noted, bounds, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    /// The image, with its proportions also where it has less room, or a text
    /// in its place.
    fn picture(&self, folder: ImageFolder, path: &str) -> Div {
        match self.pictures.get(folder, path) {
            Some(Shown::Picture(image, width, height)) => {
                let path = one_line(path);
                let place = div().w(px(*width)).max_w_full().flex_none();
                // Inside the place, as the layout keeps the height of what it
                // makes narrower itself.
                let mut inside = div().w_full();
                inside.style().aspect_ratio = Some(width / height);
                let image = Arc::clone(image);
                let painted = Rc::clone(&self.painted);
                // Not GPUI's `img`, which brings a decoder for each format
                // that it knows into the binary.
                let picture = canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let corners = Corners::default();
                        match window.paint_image(bounds, bounds, corners, image, 0, false) {
                            Ok(()) => {
                                let width = whole(bounds.size.width.round());
                                let height = whole(bounds.size.height.round());
                                let text = format!("{path} {width}x{height}");
                                note(&painted, text.into(), bounds, window);
                            }
                            Err(error) => eprintln!("pleat: cannot paint an image: {error:#}"),
                        }
                    },
                )
                .size_full();
                place.child(inside.child(picture))
            }
            Some(Shown::Text(text)) => self.text(text.clone()).min_w_0(),
            // The tree is not drawn.
            None => div(),
        }
    }

    /// The element of a tree within the limits. A theme that changes needs no
    /// new tree: the colors come from it in each frame.
    fn draw(&self, nodes: &[Node], cx: &App) -> AnyElement {
        let styles = self.styles.iter();
        let styles: Vec<_> = styles.map(|token| named(token, cx)).collect();
        let line = color(Token::Line, cx);
        // A node comes after its parent, so from the last to the first, each
        // one has all its children, the last child first.
        let mut children: Vec<Vec<AnyElement>> = Vec::new();
        children.resize_with(nodes.len(), Vec::new);
        let has_text = have_text(nodes);
        let most = most_of_rows(nodes, &has_text);
        for (index, node) in nodes.iter().enumerate().rev() {
            let mut inside = std::mem::take(&mut children[index]);
            inside.reverse();
            let style = styles.get(node.style).copied().flatten();
            let element = self.node(nodes, node, inside, (style, line));
            let parent = node.parent.and_then(|parent| nodes.get(parent));
            let element = if parent.is_some_and(|parent| parent.kind == NodeKind::Row) {
                let gives = if has_text[index] { TEXT_GIVES } else { 1. };
                let mut element = element.min_w_0();
                element.style().flex_shrink = Some(gives);
                element.when_some(most[index], |element, most| element.max_w(relative(most)))
            } else {
                element
            };
            let element = element.into_any_element();
            match node.parent {
                Some(parent) => children[parent].push(element),
                None => return element,
            }
        }
        // The host has checked that there is a root.
        div().into_any_element()
    }

    /// The element of one node. `style` is the color of its style, if the theme
    /// has it, and `line` the one of a border without.
    fn node(
        &self,
        nodes: &[Node],
        node: &Node,
        inside: Vec<AnyElement>,
        (style, line): (Option<Rgba>, Rgba),
    ) -> Div {
        let column = || div().flex().flex_col().min_w_0();
        let element = match node.kind {
            NodeKind::Column | NodeKind::Table(_) => column(),
            NodeKind::Row => div().flex().flex_row().min_w_0().gap(px(8.)),
            NodeKind::TableRow => div().flex().flex_row().min_w_0(),
            NodeKind::Text => {
                let text = self.text(node.text.clone().into()).min_w_0();
                text.when_some(style, Styled::text_color)
            }
            NodeKind::Border(width) => {
                // At most 16, as the host has checked.
                let width = f32::from(u8::try_from(width).unwrap_or(u8::MAX));
                let mut border = column().border_color(style.unwrap_or(line));
                let widths = &mut border.style().border_widths;
                widths.top = Some(px(width).into());
                widths.right = Some(px(width).into());
                widths.bottom = Some(px(width).into());
                widths.left = Some(px(width).into());
                border
            }
            NodeKind::TableCell => column().flex_none().w(relative(cell_width(nodes, node))),
            NodeKind::Image(folder) => self.picture(folder, &node.text),
        };
        element.children(inside)
    }
}

/// The beginning of a title, on one line. Characters that set the direction of
/// the text go, so it cannot turn around what is beside it.
fn one_line(title: &str) -> String {
    let turns = |c: &char| matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let mut rest = title.chars().filter(|c| !turns(c));
    let shown = rest.by_ref().take(MOST_TITLE);
    let mut line: String = shown
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if rest.next().is_some() {
        line.push('\u{2026}');
    }
    line
}

/// The part of its table's width that a cell takes: the columns are equal.
fn cell_width(nodes: &[Node], cell: &Node) -> f32 {
    let parent = |node: &Node| node.parent.and_then(|parent| nodes.get(parent));
    let table = parent(cell).and_then(parent);
    let Some(NodeKind::Table(columns)) = table.map(|table| table.kind) else {
        return 1.;
    };
    // At most 64, as the host has checked.
    1. / f32::from(u8::try_from(columns).unwrap_or(u8::MAX)).max(1.)
}

/// Whether each node is a text or has one inside it.
fn have_text(nodes: &[Node]) -> Vec<bool> {
    let mut have: Vec<bool> = nodes
        .iter()
        .map(|node| node.kind == NodeKind::Text)
        .collect();
    // A node comes after its parent.
    for (index, node) in nodes.iter().enumerate().rev() {
        if let (true, Some(parent)) = (have[index], node.parent) {
            have[parent] = true;
        }
    }
    have
}

/// The most of its row that each node takes: only one without text beside one
/// with text has a limit. `has_text` says which have one.
fn most_of_rows(nodes: &[Node], has_text: &[bool]) -> Vec<Option<f32>> {
    let row = |index: usize| {
        let parent = nodes[index].parent?;
        let is_shared = nodes[parent].kind == NodeKind::Row && has_text[parent];
        (is_shared && !has_text[index]).then_some(parent)
    };
    let mut sharing = vec![0.; nodes.len()];
    for parent in (0..nodes.len()).filter_map(row) {
        sharing[parent] += 1.;
    }
    let most = |index| row(index).map(|parent| MOST_OF_ROW / sharing[parent]);
    (0..nodes.len()).map(most).collect()
}

/// Whether the window can draw these nodes.
fn is_drawable(nodes: &[Node]) -> bool {
    if nodes.len() > MOST_NODES {
        return false;
    }
    let mut levels: Vec<usize> = Vec::with_capacity(nodes.len());
    let mut text = 0;
    for node in nodes {
        let level = node.parent.map_or(1, |parent| levels[parent] + 1);
        levels.push(level);
        text += node.text.len();
        if level > MOST_LEVELS || text > MOST_TEXT {
            return false;
        }
    }
    true
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.painted.borrow_mut().clear();
        let title = div()
            .flex_none()
            .flex()
            .flex_row()
            .gap(px(4.))
            .px(px(8.))
            .text_size(px(13.))
            .bg(color(Token::Surface, cx))
            .child(self.text(self.title.clone()).min_w_0().truncate())
            .children(
                self.outdated
                    .then(|| self.text(OUTDATED.into()).flex_none().whitespace_nowrap()),
            );
        let (too_large, empty) = match self.purpose {
            Purpose::Panel => (TOO_LARGE, EMPTY),
            Purpose::Document if self.problem.is_some() => (VIEW_TOO_LARGE, ""),
            Purpose::Document => (VIEW_TOO_LARGE, VIEW_EMPTY),
        };
        let content = match &self.tree {
            Some(tree) if is_drawable(&tree.nodes) => self.draw(&tree.nodes, cx),
            Some(_) => self.text(too_large.into()).into_any_element(),
            None => self.text(empty.into()).into_any_element(),
        };
        let problem = self.problem.clone();
        let problem = problem.map(|problem| self.text(problem).pb(px(8.)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(Token::Background, cx))
            // A view has the size of the text, and a line only beside it.
            .when(self.purpose == Purpose::Panel, |panel| {
                panel
                    .border_l(px(f32::from(BORDER)))
                    .border_color(color(Token::Line, cx))
                    .text_size(px(13.))
            })
            .child(title)
            .child(
                div()
                    .id("panel")
                    .flex_1()
                    .min_h_0()
                    .p(px(f32::from(MARGIN)))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(problem)
                    .child(content),
            )
    }
}

impl Editor {
    /// F4: opens the panel of the sample plugin, or closes it. When there is
    /// none to show, the status line says why.
    pub(super) fn show_panel(
        &mut self,
        _: &ShowPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.set_panel(None, cx) {
            cx.notify();
            return;
        }
        // An event of the call may edit the text.
        if self.refuse_read_only(cx) {
            return;
        }
        let Some(mut host) = self.plugin_host(NOT_OPENED, window, cx) else {
            return;
        };
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        host.trigger(Trigger::Command(SAMPLE_COMMAND), &mut self.buffer);
        let surfaces = host.surfaces();
        let mut panels = surfaces.iter();
        let panel = panels.find(|surface| surface.kind == SurfaceKind::Panel);
        let result = if let Some(id) = panel.map(|panel| panel.id.clone()) {
            let text = self.drawn_height();
            let mut room = window.viewport_size();
            if self.tools.read(cx).has_list {
                room.width -= list_width(room.width);
            }
            let size = panel_size(room, text);
            let result = host.render_surface(&id, RenderReason::Open, size, &mut self.buffer);
            result.map(|()| id).map_err(|error| error.to_string())
        } else if let Some(diagnostic) = host.diagnostics()[known..].first() {
            Err(diagnostic.problem.to_string())
        } else if host.is_quarantined(Trigger::Command(SAMPLE_COMMAND)) {
            // It was before this call, which therefore says nothing new.
            Err(PluginError::Quarantined.to_string())
        } else {
            Err("the plugin has none".to_owned())
        };
        self.put_host(host, cx);
        let said = result.as_ref().err().map_or("", String::as_str);
        let failure = self.after_plugins(known, revision, said, window, cx);
        match result {
            Ok(id) if self.open_panel(&id, window, cx) => {
                // An event after the call may have failed.
                if !failure.is_empty() {
                    self.report(format!("A plugin failed{failure}"), cx);
                }
            }
            Ok(_) => self.report(format!("{NOT_OPENED}: the plugin stopped{failure}"), cx),
            Err(error) => self.report(format!("{NOT_OPENED}: {error}{failure}"), cx),
        }
    }

    /// Opens the panel `id`, unless an event after its render has stopped the
    /// plugin. Returns whether it did.
    fn open_panel(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        let host = self.tools.read(cx).plugins.as_ref();
        let surfaces = host.map(|host| host.surfaces());
        let mut surfaces = surfaces.into_iter().flatten();
        let Some(surface) = surfaces.find(|surface| surface.id == id) else {
            return false;
        };
        let (panel, tree) = (Panel::of(surface), surface.tree.clone());
        let (folders, scale) = (self.folders(id, cx), window.scale_factor());
        let panel = panel.open(cx);
        panel.update(cx, |panel, cx| {
            panel.show(tree, &folders, (f32::from(WIDTH), scale), cx);
        });
        self.set_panel(Some(panel), cx);
        // Only its own message.
        if self.status.starts_with(NOT_OPENED) {
            self.status = SharedString::default();
        }
        // The text has less room now: the caret stays in it.
        self.follow_caret_x = true;
        self.mark_panel(cx);
        cx.notify();
        true
    }

    /// Shows what the plugins say now: call it after each call of the host. A
    /// panel whose plugin stopped goes.
    pub(super) fn sync_panel(&mut self, window: &Window, cx: &mut Context<Self>) {
        let tools = self.tools.read(cx);
        let Some(panel) = tools.panel.clone() else {
            return;
        };
        if !tools.shows(cx.entity_id()) {
            return;
        }
        let surfaces = tools.plugins.as_ref().map(|host| host.surfaces());
        let mut surfaces = surfaces.into_iter().flatten();
        let id = &panel.read(cx).id;
        if let Some(surface) = surfaces.find(|surface| surface.id == *id) {
            if panel.read(cx).tree != surface.tree {
                let tree = surface.tree.clone();
                let (folders, scale) = (self.folders(id, cx), window.scale_factor());
                let space = (f32::from(WIDTH), scale);
                panel.update(cx, |panel, cx| panel.show(tree, &folders, space, cx));
            }
            self.mark_panel(cx);
        } else {
            self.set_panel(None, cx);
            cx.notify();
        }
    }

    /// Shows this panel, or none, and says whether there was one.
    fn set_panel(&self, panel: Option<Entity<Panel>>, cx: &mut Context<Self>) -> bool {
        self.tools.update(cx, |tools, _| {
            std::mem::replace(&mut tools.panel, panel).is_some()
        })
    }

    /// Where the images of the surface or the renderer `id` are.
    pub(super) fn folders(&self, id: &str, cx: &App) -> Folders {
        let host = self.tools.read(cx).plugins.as_ref();
        let plugin = host.and_then(|host| host.folder_of(id));
        let document = self.target.path().and_then(Path::parent);
        Folders {
            plugin: plugin.map(Path::to_path_buf),
            document: document.map(Path::to_path_buf),
        }
    }

    /// Says on the panel whether its tree is of an older text.
    pub(super) fn mark_panel(&self, cx: &mut Context<Self>) {
        let tools = self.tools.read(cx);
        let Some(panel) = tools.panel.clone() else {
            return;
        };
        if !tools.shows(cx.entity_id()) {
            return;
        }
        let revision = panel.read(cx).tree.as_ref().and_then(|tree| tree.revision);
        let outdated = revision.is_some_and(|revision| revision != self.buffer.revision());
        panel.update(cx, |panel, cx| panel.mark(outdated, None, cx));
    }

    /// The panel beside the text, if one is open.
    pub(super) fn panel_element(&self, cx: &App) -> Option<AnyElement> {
        let panel = self.tools.read(cx).panel.clone()?;
        let style = StyleRefinement::default().size_full();
        Some(panel.cached(style).into_any_element())
    }

    /// The texts of the panel that the last frame painted, for the smoke
    /// driver; none without a panel.
    pub fn painted_panel(&self, cx: &App) -> Option<Vec<PaintedText>> {
        let panel = self.tools.read(cx).panel.as_ref()?;
        Some(panel.read(cx).painted())
    }
}

/// The width of the panel in the room that the document list leaves.
pub(super) fn panel_width(room: Pixels) -> Pixels {
    px(f32::from(WIDTH)).min(room * MOST_OF_WINDOW)
}

/// The size of the panel for the plugin, in whole logical pixels: as wide as
/// it is drawn in the room that the document list leaves, and as high as the
/// text and its banners beside it, or as the window before the text is laid out.
fn panel_size(room: Size<Pixels>, text_height: Option<Pixels>) -> (u32, u32) {
    let height = text_height.unwrap_or(room.height);
    (whole(panel_width(room.width)), whole(height))
}

/// A length in whole logical pixels.
pub(super) fn whole(length: Pixels) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a window's height is positive and far below 2^32"
    )]
    let whole = f32::from(length).max(0.) as u32;
    whole
}

#[cfg(test)]
mod tests {
    use gpui::{px, size};
    use pleat_plugins::{ImageFolder, Node, NodeKind};

    use super::{
        MOST_LEVELS, MOST_NODES, MOST_OF_ROW, MOST_TEXT, MOST_TITLE, cell_width, have_text,
        is_drawable, most_of_rows, one_line, panel_size,
    };

    fn node(kind: NodeKind, parent: Option<usize>, text: &str) -> Node {
        Node {
            kind,
            parent,
            style: 0,
            text: text.to_owned(),
        }
    }

    /// Columns, each inside the one before it.
    fn nested(levels: usize) -> Vec<Node> {
        (0..levels)
            .map(|index| node(NodeKind::Column, index.checked_sub(1), ""))
            .collect()
    }

    #[test]
    fn a_node_with_a_text_inside_has_text() {
        let image = NodeKind::Image(ImageFolder::Plugin);
        let nodes = [
            node(NodeKind::Row, None, ""),
            node(NodeKind::Column, Some(0), ""),
            node(image, Some(1), "icon.png"),
            node(NodeKind::Column, Some(0), ""),
            node(NodeKind::Border(1), Some(3), ""),
            node(NodeKind::Text, Some(4), "label"),
        ];
        let expected = [true, false, false, true, true, true];
        assert_eq!(have_text(&nodes), expected);
    }

    #[test]
    fn images_leave_room_for_the_text_beside_them() {
        let image = NodeKind::Image(ImageFolder::Plugin);
        let mut nodes = vec![
            node(NodeKind::Column, None, ""),
            node(NodeKind::Row, Some(0), ""),
            node(image, Some(1), "a.png"),
            node(NodeKind::Column, Some(1), ""),
            node(image, Some(3), "b.png"),
            node(NodeKind::Row, Some(0), ""),
            node(image, Some(5), "c.png"),
        ];
        let most = |nodes: &[Node]| most_of_rows(nodes, &have_text(nodes));
        assert_eq!(most(&nodes), [None; 7]);
        nodes.push(node(NodeKind::Text, Some(1), "label"));
        let half = Some(MOST_OF_ROW / 2.);
        let expected = [None, None, half, half, None, None, None, None];
        assert_eq!(most(&nodes), expected);
    }

    #[test]
    fn a_tree_is_drawn_up_to_64_levels() {
        assert!(is_drawable(&nested(MOST_LEVELS)));
        assert!(!is_drawable(&nested(MOST_LEVELS + 1)));
        // The most that a plugin can send.
        assert!(!is_drawable(&nested(65_536)));
    }

    #[test]
    fn a_tree_is_drawn_up_to_4096_nodes_and_64_kib_of_text() {
        let flat = |count: usize, text: &str| {
            let mut nodes = nested(1);
            nodes.resize(count, node(NodeKind::Text, Some(0), text));
            nodes
        };
        assert!(is_drawable(&flat(MOST_NODES, "a")));
        assert!(!is_drawable(&flat(MOST_NODES + 1, "a")));
        let half = "a".repeat(MOST_TEXT / 2);
        assert!(is_drawable(&flat(3, &half)));
        let more = "a".repeat(MOST_TEXT / 2 + 1);
        assert!(!is_drawable(&flat(3, &more)));
    }

    #[test]
    fn a_plugin_gets_the_size_that_the_window_draws() {
        let wide = size(px(1000.), px(700.));
        assert_eq!(panel_size(wide, Some(px(650.5))), (280, 650));
        assert_eq!(panel_size(wide, None), (280, 700));
        assert_eq!(panel_size(size(px(400.), px(300.)), None), (200, 300));
    }

    #[test]
    fn a_title_is_one_short_line() {
        let longest = "\u{e9}".repeat(MOST_TITLE);
        assert_eq!(one_line(&longest), longest);
        assert_eq!(one_line(&(longest.clone() + "a")), longest + "\u{2026}");
        assert_eq!(one_line("a\nb\tc"), "a b c");
        assert_eq!(one_line("\u{202e}a\u{2067}\u{200f}b\u{5d0}"), "ab\u{5d0}");
        assert_eq!(one_line(&"\n".repeat(1_000_000)).chars().count(), 81);
    }

    #[test]
    fn the_cells_of_a_table_have_equal_widths() {
        let nodes = [
            node(NodeKind::Table(4), None, ""),
            node(NodeKind::TableRow, Some(0), ""),
            node(NodeKind::TableCell, Some(1), ""),
        ];
        let width = cell_width(&nodes, &nodes[2]);
        assert!((width - 0.25).abs() < f32::EPSILON, "{width}");
    }
}
