//! A panel of a plugin beside the text (plan increment 11c2, spec R-017).
//! The plugin describes it as a tree, and the window draws the tree.
//!
//! The panel is a view of its own that GPUI caches, so typing does not draw
//! it again. It never calls the plugin: the editor does, after a frame. Custom
//! surfaces (12m) and the views of a renderer (12l) are drawn in the same way.

mod controls;
mod input;
mod parts;
mod pictures;
mod pieces;
mod texts;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Corners, Div, Entity, EventEmitter, FocusHandle,
    Hsla, Pixels, Rgba, ScrollHandle, SharedString, Styled, StyledText, Window, canvas, div,
    prelude::*, px, relative,
};
pub(super) use pictures::Folders;
use pictures::{Pictures, Shown};
pub(super) use pieces::Ask;
use pieces::Pieces;
use pleat_config::Token;
use pleat_images::Space;
use pleat_plugins::{Did, ImageFolder, JobState, Node, NodeKind, Side, Surface, Tree};

use super::text_line::TextLine;
use crate::log;
use crate::smoke;
use crate::strings;
use crate::theme::{color, named};
use texts::Look;

use controls::Controls;

/// The width of the panels beside the text in logical pixels. Those on the left
/// are as wide as the document list.
pub(super) const WIDTH: u16 = 280;

/// The width of the line on its left, in logical pixels.
const BORDER: u16 = 1;

/// The size of its text, in logical pixels.
const TEXT_SIZE: f32 = 13.;

/// The height of a line of a heading, as a part of its size.
const HEADING_LINE: f32 = 1.4;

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

/// The most characters of a text that keeps its width in a row.
const MOST_MARK: usize = 8;

/// What the window draws of a tree. A plugin may send much more, but GPUI
/// lays out a tree with one call inside another, and every node of it: a deep
/// one would overflow the stack, and a large one would stop the window.
const MOST_LEVELS: usize = 64;
const MOST_NODES: usize = 4096;
const MOST_TEXT: usize = 64 * 1024;

/// The most characters of a panel's title that the window draws: the text
/// comes from the plugin and may be as long as a message.
const MOST_TITLE: usize = 80;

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
    if text.trim().is_empty() {
        return;
    }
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
    /// Also a custom surface.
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
    /// The document of a renderer that draws it in parts, in place of `tree`.
    pieces: Option<Pieces>,
    pictures: Pictures,
    /// The width, the scale and the folders that `pictures` were loaded for.
    space: f32,
    scale: f32,
    folders: Folders,
    /// Whether the text has changed since the tree was built (R-036).
    outdated: bool,
    /// Why there is no newer tree.
    problem: Option<SharedString>,
    side: Side,
    /// What the jobs of its plugin do, as its title says.
    jobs: JobState,
    controls: Controls,
    scroll: ScrollHandle,
    painted: Painted,
}

/// What the user clicked.
#[derive(Clone, Copy)]
pub(super) enum Clicked {
    /// The button with this action number.
    Button(u16),
    /// "Stop" in the title.
    Stop,
}

impl EventEmitter<Clicked> for Panel {}

impl Panel {
    pub(super) fn of(surface: &Surface, cx: &App) -> Self {
        let focus = cx.focus_handle();
        let title = &surface.title;
        let panel = Self::new(Purpose::Panel, &surface.id, title, &surface.styles, focus);
        Self {
            side: surface.side,
            ..panel
        }
    }

    /// The one for the renderer `id` with this title.
    pub(super) fn of_renderer(id: &str, title: &str, cx: &App) -> Self {
        Self::new(Purpose::Document, id, title, &[], cx.focus_handle())
    }

    fn new(purpose: Purpose, id: &str, title: &str, styles: &[String], focus: FocusHandle) -> Self {
        Self {
            purpose,
            id: id.to_owned(),
            title: one_line(title).into(),
            styles: styles.to_vec(),
            tree: None,
            pieces: None,
            pictures: Pictures::default(),
            space: 0.,
            scale: 1.,
            folders: Folders::default(),
            outdated: false,
            problem: None,
            side: Side::default(),
            jobs: JobState::None,
            controls: Controls::new(focus),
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
        (self.space, self.scale) = (width, scale);
        self.folders = folders.clone();
        let space = space((width, scale));
        let nodes = tree.as_ref().map(|tree| &tree.nodes[..]);
        let nodes = nodes.filter(|nodes| is_drawable(nodes));
        self.pictures
            .follow(nodes.unwrap_or_default(), folders, space, |_| false, cx);
        self.controls.follow(nodes.unwrap_or_default());
        self.tree = tree;
        self.pieces = None;
        cx.notify();
    }

    /// Where the keyboard is while it is in the panel.
    pub(super) const fn focus(&self) -> &FocusHandle {
        &self.controls.focus
    }

    pub(super) const fn side(&self) -> Side {
        self.side
    }

    /// Whether the keyboard is in it.
    pub(super) fn has_keyboard(&self, window: &Window) -> bool {
        self.controls.focus.is_focused(window)
    }

    /// Whether there is a button or an input line for the keyboard. None as long as its plugin
    /// has not answered.
    pub(super) fn has_buttons(&self) -> Option<bool> {
        let has_answered = self.tree.is_some() || self.problem.is_some();
        has_answered.then(|| self.controls.has_any())
    }

    /// The keyboard comes in: it is on the first button or input line.
    pub(super) fn enter(&mut self, cx: &mut Context<Self>) {
        self.controls.enter();
        cx.notify();
    }

    /// The keyboard goes to the next button or input line, or the previous one.
    pub(super) fn step(&mut self, is_forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_line(window);
        self.controls.step(is_forward);
        cx.notify();
    }

    /// What Enter does where the keyboard is, with the tree that has it, if the
    /// last frame showed that tree.
    pub(super) fn chosen(&self) -> Option<(Did, Tree)> {
        let did = self.controls.chosen()?;
        self.tree.clone().map(|tree| (did, tree))
    }

    /// The texts of the input lines, by their action numbers.
    pub(super) fn texts(&self) -> BTreeMap<u16, String> {
        self.controls.texts()
    }

    /// The tree that it shows.
    pub(super) const fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// The texts in the button or the input line that the keyboard is on, for the
    /// smoke driver.
    pub(super) fn chosen_text(&self) -> Option<String> {
        let (did, tree) = self.chosen()?;
        let action = match did {
            Did::Press(action) => action,
            Did::Submit(action) => return self.controls.line(action).map(TextLine::text),
        };
        let mut inside: Vec<bool> = Vec::with_capacity(tree.nodes.len());
        let mut texts = Vec::new();
        for node in &tree.nodes {
            let is_in = node.parent.is_some_and(|parent| inside[parent]);
            if is_in && matches!(node.kind, NodeKind::Text(_)) {
                texts.push(node.text.as_str());
            }
            inside.push(is_in || node.kind == NodeKind::Button(action));
        }
        Some(texts.join(" "))
    }

    /// Whether it is for the renderer or the surface `id`.
    pub(super) fn is_of(&self, id: &str) -> bool {
        self.id == id
    }

    /// Shows this tree, if it is another one or has another width or other
    /// folders now, as after Save As. `styles` are the theme tokens of its
    /// nodes.
    pub(super) fn follow(
        &mut self,
        tree: Option<&Tree>,
        styles: &[String],
        folders: &Folders,
        (width, scale): (f32, f32),
        cx: &mut Context<Self>,
    ) {
        let is_same = self.tree.as_ref() == tree && self.styles == styles;
        #[expect(clippy::float_cmp, reason = "it is the same number until a resize")]
        if !is_same || self.space != width || self.folders != *folders {
            self.styles = styles.to_vec();
            self.show(tree.cloned(), folders, (width, scale), cx);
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

    /// Says in the title what the jobs of its plugin do.
    pub(super) fn show_jobs(&mut self, jobs: JobState, cx: &mut Context<Self>) {
        if self.jobs != jobs {
            self.jobs = jobs;
            cx.notify();
        }
    }

    /// Whether its title has the button "Stop".
    pub(super) fn has_stop(&self) -> bool {
        self.jobs == JobState::Working
    }

    /// The end of the title: "Stop", or that the jobs end.
    fn stop(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let text = match self.jobs {
            JobState::None => return None,
            JobState::Working => strings::STOP,
            JobState::Stopping => strings::STOPPING,
        };
        let text = self.text(text.into()).flex_none().whitespace_nowrap();
        let text = text.ml_auto();
        if !self.has_stop() {
            return Some(text.into_any_element());
        }
        let click = cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(Clicked::Stop));
        let button = text.id("stop").text_color(color(Token::Accent, cx));
        Some(button.on_click(click).into_any_element())
    }

    /// Scrolls down by this much, or up, as far as there is something.
    pub(super) fn scroll_by(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        if let Some(pieces) = &mut self.pieces {
            pieces.scroll_by(f32::from(distance));
            cx.notify();
            return;
        }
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
        self.noted(text.clone(), text)
    }

    /// The element of `text` that notes where a frame painted it.
    fn noted(&self, text: impl IntoElement, noted: SharedString) -> Div {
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
                                let text = smoke::note(format!("{path} {width}x{height}"));
                                note(&painted, text.into(), bounds, window);
                            }
                            Err(error) => {
                                eprintln!("pleat: cannot paint an image: {error:#}");
                                log::warning("cannot paint an image", &[]);
                            }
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
    fn draw(&self, nodes: &[Node], window: &Window, cx: &Context<Self>) -> AnyElement {
        let styles = self.styles.iter();
        let styles: Vec<_> = styles.map(|token| named(token, cx)).collect();
        let line = color(Token::Line, cx);
        let look = Look::new(window, self.size(window), cx);
        // A node comes after its parent, so from the last to the first, each
        // one has all its children, the last child first.
        let mut children: Vec<Vec<AnyElement>> = Vec::new();
        children.resize_with(nodes.len(), Vec::new);
        // The texts of each paragraph, the last one first.
        let mut texts: Vec<Vec<(&Node, Option<Rgba>)>> = vec![Vec::new(); nodes.len()];
        let has_text = have_text(nodes);
        let most = most_of_rows(nodes, &has_text);
        for (index, node) in nodes.iter().enumerate().rev() {
            let mut inside = std::mem::take(&mut children[index]);
            inside.reverse();
            let style = styles.get(node.style).copied().flatten();
            let parent = node.parent.and_then(|parent| nodes.get(parent));
            if let (Some(NodeKind::Paragraph), Some(at)) =
                (parent.map(|parent| parent.kind), node.parent)
            {
                texts[at].push((node, style));
                continue;
            }
            let element = match node.kind {
                NodeKind::Text(_) => self.paragraph(&[(node, style)], &look),
                NodeKind::Paragraph => {
                    texts[index].reverse();
                    self.paragraph(&texts[index], &look)
                }
                NodeKind::Button(action) => self.button(action, inside, window, cx),
                NodeKind::Input(action) => self.input(action, (style, line), window, cx),
                _ => self.node(nodes, node, inside, (style, line)),
            };
            let element = if parent.is_some_and(|parent| parent.kind == NodeKind::Row) {
                let gives = if has_text[index] && !is_mark(node) {
                    TEXT_GIVES
                } else {
                    1.
                };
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

    /// What the user can press. The one that the keyboard is on has an outline
    /// and stays in view.
    fn button(
        &self,
        action: u16,
        inside: Vec<AnyElement>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let is_chosen = self.has_keyboard(window) && self.controls.is_on(Did::Press(action));
        let outline = if is_chosen {
            color(Token::Accent, cx).into()
        } else {
            Hsla::transparent_black()
        };
        let shown = self.controls.shown();
        let click = cx.listener(move |panel, _: &ClickEvent, _, cx| {
            // Another tree may have come since the frame that the user saw.
            if panel.controls.shown() == shown {
                panel.controls.choose(Did::Press(action));
                cx.emit(Clicked::Button(action));
                cx.notify();
            }
        });
        let button = div()
            .id(("button", usize::from(action)))
            .flex()
            .flex_col()
            .min_w_0()
            .border_2()
            .border_color(outline)
            .on_click(click)
            .children(inside);
        let place = is_chosen.then(|| self.kept_in_view(cx));
        div().min_w_0().relative().child(button).children(place)
    }

    /// Lies over the button or the input line that the keyboard is on, and scrolls
    /// to it when the keyboard has moved.
    fn kept_in_view(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let follows = Rc::clone(&self.controls.follows);
        let (scroll, panel) = (self.scroll.clone(), cx.weak_entity());
        let place = canvas(
            |_, _, _| (),
            move |bounds, (), _, cx| {
                if !follows.replace(false) {
                    return;
                }
                let view = scroll.bounds();
                let distance = controls::distance(
                    (view.top(), view.bottom()),
                    (bounds.top(), bounds.bottom()),
                );
                if distance != px(0.) {
                    // Not while the panel is drawn.
                    cx.defer(move |cx| {
                        let scroll = |panel: &mut Self, cx: &mut Context<Self>| {
                            panel.scroll_by(distance, cx);
                        };
                        panel.update(cx, scroll).ok();
                    });
                }
            },
        );
        place.absolute().top_0().left_0().size_full()
    }

    /// The size of a text without another one.
    fn size(&self, window: &Window) -> Pixels {
        match self.purpose {
            Purpose::Panel => px(TEXT_SIZE),
            Purpose::Document => {
                let size = window.text_style().font_size;
                size.to_pixels(window.rem_size())
            }
        }
    }

    /// One text made of these nodes, each with the color of its style.
    fn paragraph(&self, texts: &[(&Node, Option<Rgba>)], look: &Look) -> Div {
        let whole: String = texts.iter().map(|(node, _)| node.text.as_str()).collect();
        let whole = SharedString::from(whole);
        if whole.is_empty() {
            return self.text(whole);
        }
        let runs = texts.iter().map(|(node, color)| look.run(node, *color));
        let styled = StyledText::new(whole.clone()).with_runs(runs.collect());
        let first = texts.first();
        let color = first.and_then(|(_, color)| *color);
        self.noted(styled, whole)
            .min_w_0()
            .when_some(color, Styled::text_color)
            .when_some(
                first.and_then(|(node, _)| look.heading(node)),
                |text, size| text.text_size(size).line_height(relative(HEADING_LINE)),
            )
    }

    /// The element of one node but a text. `style` is the color of its style, if the theme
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
            NodeKind::Text(_) | NodeKind::Paragraph | NodeKind::Button(_) | NodeKind::Input(_) => {
                div()
            }
            NodeKind::LeftBorder(width) => {
                // At most 16, as the host has checked.
                let width = f32::from(u8::try_from(width).unwrap_or(u8::MAX));
                let mut border = column().border_color(style.unwrap_or(line)).pl(px(8.));
                border.style().border_widths.left = Some(px(width).into());
                border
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
        .map(|node| matches!(node.kind, NodeKind::Text(_)))
        .collect();
    // A node comes after its parent.
    for (index, node) in nodes.iter().enumerate().rev() {
        if let (true, Some(parent)) = (have[index], node.parent) {
            have[parent] = true;
        }
    }
    have
}

/// Whether `node` is a text so short that it keeps its width beside a longer
/// one, such as the number of an item in a list.
fn is_mark(node: &Node) -> bool {
    matches!(node.kind, NodeKind::Text(_)) && node.text.chars().nth(MOST_MARK).is_none()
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .children(self.outdated.then(|| {
                self.text(strings::OUTDATED.into())
                    .flex_none()
                    .whitespace_nowrap()
            }))
            .children(self.stop(cx));
        let too_large = match self.purpose {
            Purpose::Panel => strings::PANEL_TOO_LARGE,
            Purpose::Document => strings::DOCUMENT_TOO_LARGE,
        };
        let empty = if self.problem.is_some() {
            ""
        } else {
            strings::RENDERING
        };
        self.controls.drawn();
        let content = match &self.tree {
            _ if self.pieces.is_some() => div().into_any_element(),
            Some(tree) if is_drawable(&tree.nodes) => self.draw(&tree.nodes, window, cx),
            Some(_) => self.text(too_large.into()).into_any_element(),
            None => self.text(empty.into()).into_any_element(),
        };
        let problem = self.problem.clone();
        let problem = problem.map(|problem| self.text(problem).pb(px(8.)));
        let content = if let Some(pieces) = &self.pieces {
            let empty = pieces.is_empty().then_some(empty);
            self.parts_element(problem, empty, cx).into_any_element()
        } else {
            div()
                .id("panel")
                .flex_1()
                .min_h_0()
                .p(px(f32::from(MARGIN)))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .children(problem)
                .child(content)
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(Token::Background, cx))
            // A view has the size of the text, and a line only beside it.
            .when(self.purpose == Purpose::Panel, |panel| {
                let border = px(f32::from(BORDER));
                let panel = match self.side {
                    Side::Left => panel.border_r(border),
                    Side::Right => panel.border_l(border),
                };
                panel
                    .border_color(color(Token::Line, cx))
                    .text_size(px(TEXT_SIZE))
            })
            .child(title)
            .child(content)
    }
}

/// The room for the images of a panel of this width, on a display with this scale.
fn space((width, scale): (f32, f32)) -> Space {
    Space {
        width: (width - f32::from(BORDER + 2 * MARGIN)).max(1.),
        scale,
    }
}

/// The width of the panels in the room that the document list leaves.
pub(super) fn panel_width(room: Pixels) -> Pixels {
    px(f32::from(WIDTH)).min(room * MOST_OF_WINDOW)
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
    use pleat_plugins::{ImageFolder, Node, NodeKind, TextStyle};

    use super::{
        MOST_LEVELS, MOST_NODES, MOST_OF_ROW, MOST_TEXT, MOST_TITLE, cell_width, have_text,
        is_drawable, most_of_rows, one_line,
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
            node(NodeKind::Text(TextStyle::PLAIN), Some(4), "label"),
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
        nodes.push(node(NodeKind::Text(TextStyle::PLAIN), Some(1), "label"));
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
            nodes.resize(count, node(NodeKind::Text(TextStyle::PLAIN), Some(0), text));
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
