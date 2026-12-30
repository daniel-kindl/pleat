//! The view of a document that its renderer draws in parts (plan increment 13f,
//! AC-035): which parts to ask for, which trees to keep, and where the visible
//! ones stand. It draws nothing itself, so a test needs no window.
//!
//! The view keeps its place in the text and not in pixels: it knows the part at
//! the top and how much of it is out of sight. So nothing that the user looks at
//! moves when a part above it gets another height.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};

use pleat_kernel::TextChange;
use pleat_plugins::{
    KnownPart, Node, NodeKind, Outline, Part, PartIndex, PartRender, Parts, Tree, sum_of_names,
};

use super::is_drawable;

/// How long a part should be: about half a screen, so that a frame lays out little
/// more than it shows.
const PART_BYTES: usize = 1_024;
const PART_LINES: usize = 16;

/// The most trees that a view keeps, and the most bytes of them. Those that it asked for
/// last stay also if they are more, so that it does not ask for them again.
const MOST_TREES: usize = 64;
const MOST_SIZE: usize = 16_000_000;

/// The most parts that a frame shows with their trees. A part can be one line, and a high
/// display has more lines than [`MOST_TREES`].
const MOST_SHOWN: usize = 512;

/// The most parts that one frame looks at: some may have no height.
const MOST_PLACED: usize = 1_024;

/// How many screens the user passes at once so that the view does not go over each part.
const FAR: f32 = 4.;

/// The height of a byte before any part was drawn, in logical pixels: a line of 50
/// letters.
const HEIGHT_OF_A_BYTE: f32 = 0.4;

/// The space before the first part and after the last one, as around each panel.
const SPACE: f32 = 8.;

/// What the renderer drew for a part.
#[derive(Debug)]
pub struct Drawn {
    /// It has no nodes if the window cannot draw it: then nothing of it is kept.
    pub tree: Tree,
    size: usize,
    /// The sum of the names that it was drawn with, and [`Parts::values_version`] when that was
    /// looked at last.
    names: u64,
    version: u64,
    /// It is of an older part or has older names.
    is_old: bool,
    /// The question at which it was last near the visible text.
    used: u64,
}

/// A part with its item, how high that is, and whether it has a tree.
type Entry<T> = (PartIndex, T, f32, bool);

/// What to ask the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Outline(Outline),
    Part(PartRender),
}

/// Where the view is in the text.
#[derive(Clone, Copy, Debug)]
struct Top {
    /// The first byte of the part at the top.
    offset: usize,
    /// How much of that part is above the view, in logical pixels.
    hidden: f32,
    /// The height that the last frame gave it.
    height: f32,
    /// Whether that was the height of a tree.
    was_drawn: bool,
}

impl Default for Top {
    /// The beginning of the document, below the space before it.
    fn default() -> Self {
        Self {
            offset: 0,
            hidden: -SPACE,
            height: 0.,
            was_drawn: false,
        }
    }
}

/// A part that a frame shows.
#[derive(Debug)]
pub struct Placed<T> {
    pub item: T,
    /// Where it begins, from the top of the view.
    pub top: f32,
}

/// See the module.
#[derive(Debug)]
pub struct Pieces {
    parts: Parts,
    /// The document and the revision that `parts` are of.
    text: (u64, u64),
    drawn: HashMap<u64, Drawn>,
    top: Top,
    /// The user went to the end, so the view stays there.
    is_at_end: bool,
    width: f32,
    height: f32,
    /// The bytes and the height of the parts that were measured.
    measured: (f32, f32),
    /// The part whose tree was asked for, with the sum of its names.
    asked: Option<(u64, u64)>,
    questions: u64,
    /// The renderer failed for this text.
    has_failed: bool,
    /// How high the parts are together that the last frame laid out.
    laid_out: f32,
    /// See [`Pieces::take_work`].
    work: Work,
}

/// What a view did since somebody asked.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    /// How many trees the renderer drew.
    pub trees: usize,
    /// The most screens of parts that one frame laid out.
    pub screens: f32,
}

impl Pieces {
    /// Nothing is known of the document `text`, which has `length` bytes.
    pub fn new(text: (u64, u64), length: usize) -> Self {
        Self {
            parts: Parts::new(length),
            text,
            drawn: HashMap::new(),
            top: Top::default(),
            is_at_end: false,
            width: 0.,
            height: 0.,
            measured: (0., 0.),
            asked: None,
            questions: 0,
            has_failed: false,
            laid_out: 0.,
            work: Work::default(),
        }
    }

    pub const fn text(&self) -> (u64, u64) {
        self.text
    }

    /// Follows the document to `text`, which has `length` bytes. Without the
    /// `changes`, nothing of it is known any more.
    pub fn follow(&mut self, text: (u64, u64), changes: Option<Vec<TextChange>>, length: usize) {
        if self.text == text {
            return;
        }
        let is_same = self.text.0 == text.0;
        self.text = text;
        self.asked = None;
        self.has_failed = false;
        let Some(changes) = changes.filter(|_| is_same) else {
            self.parts = Parts::new(length);
            self.drawn.clear();
            if !is_same {
                (self.top, self.is_at_end) = (Top::default(), false);
            }
            return;
        };
        for change in changes {
            self.parts.change(change);
            let end = change.start + change.removed;
            let offset = &mut self.top.offset;
            if end <= *offset && change.start < *offset {
                *offset = *offset - change.removed + change.inserted;
            } else if change.start < *offset {
                *offset = change.start;
            }
        }
    }

    /// Asks for all of it anew: another instance of the plugin answers. What it drew
    /// stays until then.
    pub fn forget(&mut self) {
        self.parts.doubt();
        self.asked = None;
        self.has_failed = false;
    }

    /// The user asks for the view, so a renderer that failed gets another try.
    pub const fn retry(&mut self) {
        self.has_failed = false;
    }

    /// The renderer failed: it is not asked again for this text.
    pub fn fail(&mut self) {
        self.asked = None;
        self.has_failed = true;
    }

    pub fn is_empty(&self) -> bool {
        self.drawn.is_empty()
    }

    /// The trees that it keeps, first those that were near the visible text last.
    pub fn trees(&self) -> impl Iterator<Item = &Tree> {
        let mut drawn: Vec<_> = self.drawn.iter().collect();
        drawn.sort_by_key(|(id, drawn)| (Reverse(drawn.used), **id));
        drawn.into_iter().map(|(_, drawn)| &drawn.tree)
    }

    /// What it did since the last call, for the smoke driver.
    pub fn take_work(&mut self) -> Work {
        std::mem::take(&mut self.work)
    }

    fn height_of_a_byte(&self) -> f32 {
        let (bytes, height) = self.measured;
        if bytes > 0. {
            height / bytes
        } else {
            HEIGHT_OF_A_BYTE
        }
    }

    fn estimate(&self, part: &KnownPart) -> f32 {
        // A long stretch of which nothing is known has nothing to scroll through.
        let most = self.height.max(1.);
        part.height
            .unwrap_or_else(|| (float(part.length) * self.height_of_a_byte()).clamp(1., most))
    }

    /// The parts that the view shows, as far as the heights are known, and then the
    /// ones beside them. First comes the one that keeps its place.
    fn near(&self) -> (Vec<PartIndex>, Vec<PartIndex>) {
        let mut shown = Vec::new();
        // How many of them have no height yet, which can be less than what they get, and the
        // bytes of their trees.
        let (mut new, mut size) = (0, 0);
        let mut room = self.height;
        let mut next = if self.is_at_end {
            Some(self.parts.at(usize::MAX))
        } else {
            room += self.top.hidden;
            Some(self.parts.at(self.top.offset))
        };
        for _ in 0..MOST_PLACED {
            // More than a view keeps otherwise only if they are small.
            let is_small = shown.len() + 2 < MOST_TREES || size <= MOST_SIZE;
            let has_room = shown.len() < MOST_SHOWN && new + 2 < MOST_TREES && is_small;
            let Some(index) = next.filter(|_| has_room) else {
                break;
            };
            // What shows nothing takes no place of a tree.
            if !self.parts.is_empty(index) {
                let part = self.parts.get(index);
                room -= self.estimate(&part);
                // The user may have gone past what was at the top before.
                if self.is_at_end || room < self.height {
                    shown.push(index);
                    new += usize::from(part.height.is_none());
                    size += self.drawn.get(&part.id).map_or(0, |drawn| drawn.size);
                }
            }
            next = if room <= 0. {
                None
            } else if self.is_at_end {
                self.parts.before_filled(index)
            } else {
                self.parts.after_filled(index)
            };
        }
        let (first, last) = (shown.first(), shown.last());
        let above = |index: Option<&PartIndex>| self.beside(*index?, Parts::before_filled);
        let beside = if self.is_at_end {
            [above(last), None]
        } else {
            let below = last.and_then(|index| self.beside(*index, Parts::after_filled));
            [below, above(first)]
        };
        (shown, beside.into_iter().flatten().collect())
    }

    /// The first part that shows something, one `step` after the other from `index` on.
    fn beside(
        &self,
        index: PartIndex,
        step: impl Fn(&Parts, PartIndex) -> Option<PartIndex>,
    ) -> Option<PartIndex> {
        let parts =
            std::iter::successors(step(&self.parts, index), |index| step(&self.parts, *index));
        let mut parts = parts.take(MOST_PLACED);
        parts.find(|index| !self.parts.is_empty(*index))
    }

    /// Whether the view shows something that is not of the text as it is.
    pub fn is_outdated(&self) -> bool {
        let (shown, _) = self.near();
        shown.into_iter().any(|index| {
            let part = self.parts.get(index);
            let drawn = self.drawn.get(&part.id);
            drawn.is_some_and(|drawn| drawn.is_old || part.is_changed || !part.is_right)
        })
    }

    /// Whether the tree of a part shows it as it is.
    fn is_current(&mut self, index: PartIndex) -> bool {
        let part = self.parts.get(index);
        let version = self.parts.values_version();
        let Some(drawn) = self.drawn.get_mut(&part.id) else {
            return false;
        };
        if drawn.version != version {
            drawn.version = version;
            drawn.is_old |= sum_of_names(&self.parts.render(index).names) != drawn.names;
        }
        !drawn.is_old && !part.is_changed
    }

    /// What to ask next, if something is missing: the parts that are visible, then
    /// their trees, then the other parts.
    pub fn next_question(&mut self) -> Option<Ask> {
        if self.has_failed || self.height <= 0. {
            return None;
        }
        self.asked = None;
        self.questions += 1;
        // A part that showed nothing may show something with the names as they are now.
        self.parts.values_version();
        let (shown, beside) = self.near();
        for index in shown.iter().chain(&beside) {
            if let Some(drawn) = self.drawn.get_mut(&self.parts.get(*index).id) {
                drawn.used = self.questions;
            }
        }
        let has_wrong = shown.iter().any(|index| !self.parts.get(*index).is_right);
        let outline = |parts: &Parts| parts.question(PART_BYTES, PART_LINES).map(Ask::Outline);
        if has_wrong && let Some(outline) = outline(&self.parts) {
            return Some(outline);
        }
        let anchor = shown.first().copied();
        let is_new = |anchor: &PartIndex| self.parts.get(*anchor).height.is_none();
        let new = anchor.filter(|_| self.measured.0 <= 0.).filter(is_new);
        if new.is_some_and(|anchor| self.is_current(anchor)) {
            // The next frame says how high it is. Without that, nobody knows how many
            // parts the view shows.
            return None;
        }
        for index in shown.into_iter().chain(beside) {
            let part = self.parts.get(index);
            if part.is_right && !self.is_current(index) {
                let render = self.parts.render(index);
                self.asked = Some((part.id, sum_of_names(&render.names)));
                return Some(Ask::Part(render));
            }
        }
        outline(&self.parts)
    }

    /// Takes the parts that the renderer gave for the last question.
    pub fn take_outline(&mut self, parts: Vec<Part>) {
        for (old, new) in self.parts.answer(parts) {
            if let Some(mut drawn) = self.drawn.remove(&old) {
                drawn.is_old = true;
                self.drawn.insert(new, drawn);
            }
        }
    }

    /// Takes the tree that the renderer drew for the last question.
    pub fn take_tree(&mut self, mut tree: Tree) {
        let Some((id, names)) = self.asked.take() else {
            return;
        };
        self.work.trees += 1;
        if !is_drawable(&tree.nodes) {
            tree.nodes = Vec::new();
        }
        let texts = tree.nodes.iter().map(|node| node.text.len());
        let drawn = Drawn {
            size: size_of_val(&tree.nodes[..]) + texts.sum::<usize>(),
            tree,
            names,
            version: self.parts.values_version(),
            is_old: false,
            used: self.questions,
        };
        self.drawn.insert(id, drawn);
        loop {
            let size: usize = self.drawn.values().map(|drawn| drawn.size).sum();
            if self.drawn.len() <= MOST_TREES && size <= MOST_SIZE {
                break;
            }
            // The one that was near the visible text the longest time ago. What is near it
            // now stays: it would be asked for again at once.
            let is_far = |drawn: &Drawn| drawn.used < self.questions;
            let others = self.drawn.iter().filter(|(_, drawn)| is_far(drawn));
            let Some(oldest) = others.min_by_key(|(_, drawn)| drawn.used) else {
                break;
            };
            let oldest = *oldest.0;
            self.drawn.remove(&oldest);
        }
    }

    /// Scrolls down by this much, or up. The next frame finds the end.
    pub fn scroll_by(&mut self, distance: f32) {
        if self.is_at_end && distance >= 0. {
            return;
        }
        self.is_at_end = false;
        self.top.hidden += distance;
        if self.height > 0. && self.top.hidden.abs() > FAR * self.height {
            let from = self.parts.at(self.top.offset);
            let of_a_byte = self.height_of_a_byte();
            let (index, hidden) = self.parts.pass(from, self.top.hidden, of_a_byte);
            if index != from {
                self.top = Top {
                    offset: index.start(),
                    hidden,
                    height: 0.,
                    was_drawn: false,
                };
            }
        }
    }

    pub fn go_to_start(&mut self) {
        self.is_at_end = false;
        self.top = Top::default();
    }

    pub const fn go_to_end(&mut self) {
        self.is_at_end = true;
    }

    /// Finds the parts that a view of this size shows. `draw` makes the item of a part
    /// and says how high it is; it gets the tree, or how high it may be, and whether
    /// it is the rest of a document that is too long.
    pub fn place<T>(
        &mut self,
        (width, height): (f32, f32),
        mut draw: impl FnMut(Option<&Tree>, f32, bool) -> (T, f32),
    ) -> Vec<Placed<T>> {
        #[expect(clippy::float_cmp, reason = "it is the same number until a resize")]
        let is_wider = self.width != width;
        // The same share of the part at the top stays hidden.
        let share = (is_wider && self.top.height > 0. && self.top.hidden > 0.)
            .then(|| self.top.hidden / self.top.height);
        if is_wider {
            self.parts.forget_heights();
            self.measured = (0., 0.);
        }
        (self.width, self.height, self.laid_out) = (width, height, 0.);
        let first = if self.is_at_end {
            self.parts.at(usize::MAX)
        } else {
            self.parts.at(self.top.offset)
        };
        let entry = self.lay_out(first, &mut draw);
        let (own_height, is_drawn) = (entry.2, entry.3);
        let mut hidden = share.map_or(self.top.hidden, |share| share * own_height);
        if share.is_none() && is_drawn && !self.top.was_drawn && hidden > 0. && self.top.height > 0.
        {
            // The user came from below, so what is below it stays where it is.
            hidden += own_height - self.top.height;
        }
        let mut top = if self.is_at_end {
            height - SPACE - own_height
        } else {
            -hidden
        };
        let mut shown = VecDeque::from([entry]);
        let mut left = MOST_PLACED;
        self.fill_up(first, &mut shown, &mut top, &mut left, &mut draw);
        let mut bottom = top + shown.iter().map(|entry| entry.2).sum::<f32>();
        // The part above `bottom`, which can be out of sight already.
        let mut last = shown.back().map_or(first, |last| last.0);
        while bottom < height && left > 0 {
            left -= 1;
            let Some(next) = self.parts.after_filled(last) else {
                // The end of the document stands at the end of the view.
                let missing = (height - SPACE - bottom).max(0.);
                (top, bottom) = (top + missing, bottom + missing);
                break;
            };
            last = next;
            let known = self.parts.get(next).height;
            if let Some(known) = known.filter(|known| bottom + known <= 0.) {
                // The view only goes past it.
                shown.clear();
                bottom += known;
                top = bottom;
                continue;
            }
            let entry = self.lay_out(next, &mut draw);
            bottom += entry.2;
            shown.push_back(entry);
            // What is above the view by now is of no use.
            while let Some(above) = shown.front().filter(|e| top + e.2 <= 0.).map(|e| e.2) {
                if shown.len() == 1 {
                    break;
                }
                top += above;
                shown.pop_front();
            }
        }
        if shown.is_empty() {
            let entry = self.lay_out(last, &mut draw);
            top = bottom - entry.2;
            shown.push_back(entry);
        }
        let above = shown.front().map_or(first, |entry| entry.0);
        self.fill_up(above, &mut shown, &mut top, &mut left, &mut draw);
        if let Some((index, _, height, was_drawn)) = shown.front()
            // The place that the view had is somewhere in a long unknown stretch.
            && (*was_drawn || self.is_at_end || index.start() >= self.top.offset
                || self.parts.get(*index).is_right)
        {
            self.top = Top {
                offset: index.start(),
                hidden: -top,
                height: *height,
                was_drawn: *was_drawn,
            };
        }
        self.work.screens = self.work.screens.max(self.laid_out / height.max(1.));
        let mut at = top;
        let placed = shown.into_iter().map(|(_, item, height, _)| {
            let top = at;
            at += height;
            Placed { item, top }
        });
        let mut placed: Vec<_> = placed.collect();
        placed.retain(|placed| placed.top < height);
        placed
    }

    /// Makes the item of a part. What has a tree has a height from now on.
    fn lay_out<T>(
        &mut self,
        index: PartIndex,
        draw: &mut impl FnMut(Option<&Tree>, f32, bool) -> (T, f32),
    ) -> Entry<T> {
        let part = self.parts.get(index);
        let drawn = self.drawn.get(&part.id);
        let is_rest = self.parts.is_cut() && self.parts.after(index).is_none();
        let (item, height) = draw(drawn.map(|d| &d.tree), self.estimate(&part), is_rest);
        let is_drawn = drawn.is_some();
        if let Some(drawn) = drawn {
            // An image has no height before it is loaded.
            let is_image = |node: &Node| matches!(node.kind, NodeKind::Image(_));
            let is_right = part.is_right && !part.is_changed && !drawn.is_old;
            if height <= 0. && is_right && !drawn.tree.nodes.iter().any(is_image) {
                self.parts.set_empty(index, drawn.names);
            }
            // What shows nothing does not say how high a letter is.
            if part.height.is_none() && height > 0. {
                self.measured.0 += float(part.length);
                self.measured.1 += height;
            }
            self.parts.set_height(index, height);
            self.laid_out += height;
        }
        (index, item, height, is_drawn)
    }

    /// Adds the parts above `first`, whose top is given, up to the top of the view. The
    /// document begins below its space.
    fn fill_up<T>(
        &mut self,
        first: PartIndex,
        shown: &mut VecDeque<Entry<T>>,
        top: &mut f32,
        left: &mut usize,
        draw: &mut impl FnMut(Option<&Tree>, f32, bool) -> (T, f32),
    ) {
        let mut first = first;
        while *top > 0. && *left > 0 {
            *left -= 1;
            let Some(before) = self.parts.before_filled(first) else {
                *top = top.min(SPACE);
                break;
            };
            first = before;
            let known = self.parts.get(before).height;
            if let Some(known) = known.filter(|known| *top - known >= self.height) {
                // The view only goes past it.
                shown.clear();
                *top -= known;
                continue;
            }
            let entry = self.lay_out(before, draw);
            *top -= entry.2;
            shown.push_front(entry);
        }
        if shown.is_empty() {
            shown.push_back(self.lay_out(first, draw));
        }
    }
}

/// A number of bytes as one to calculate with.
fn float(bytes: usize) -> f32 {
    // A part has at most 64 KiB, and an estimate need not be exact.
    f32::from(u16::try_from(bytes).unwrap_or(u16::MAX))
}

#[cfg(test)]
mod tests;
