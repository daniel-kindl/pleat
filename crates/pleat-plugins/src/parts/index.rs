//! What Pleat knows of the parts of a document (`docs/abi/v1.md`, section 11.15):
//! where they are, which of them an edit made wrong, and the names that they
//! define. It knows no window and no plugin.
//!
//! The parts lie in chunks with sums, and a part knows its length and not its
//! place, so an edit costs the changed parts and a look at each chunk.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use pleat_kernel::TextChange;
use pleat_plugin_api::MAX_PARTS;

use super::{Outline, Part, PartPlace, PartRender};
use values::{Defined, Places, Values, size_of_value};

mod values;

/// How many parts a chunk has after it was cut.
const CHUNK: usize = 256;
/// The most parts of a document.
const MAX_COUNT: usize = 1_000_000;
/// The most bytes for them, with their states and names, and the old values of these.
const MAX_SIZE: usize = 64_000_000;
/// What a part counts at least.
const PART_SIZE: usize = 64;

/// The names of a part. Most parts have none.
#[derive(Debug, Default)]
struct Names {
    defines: Defined,
    uses: Vec<Box<str>>,
}

/// A part, or a stretch of text whose parts are not known.
#[derive(Debug)]
struct Entry {
    id: u64,
    length: usize,
    /// How many bytes from its beginning say what it is.
    seen: usize,
    /// What goes on at its beginning.
    state: Option<Box<str>>,
    names: Option<Box<Names>>,
    /// How high the last frame that had it drew it.
    height: Option<f32>,
    /// It showed nothing, with names that have this sum.
    empty: Option<u64>,
    /// The renderer gave it, and no edit changed what it saw since.
    is_right: bool,
    /// Its text or its state are others than those that the renderer drew.
    is_changed: bool,
}

impl Entry {
    /// A stretch of `length` bytes that the renderer has to look at.
    fn unknown(id: u64, length: usize, state: Option<Box<str>>) -> Self {
        Self {
            id,
            length,
            seen: 0,
            state,
            names: None,
            height: None,
            empty: None,
            is_right: false,
            is_changed: true,
        }
    }

    /// Whether it shows nothing, whatever the names have for values.
    fn is_always_empty(&self) -> bool {
        self.uses().is_empty() && self.empty.is_some() && self.is_right && !self.is_changed
    }

    fn defines(&self) -> &[(Rc<str>, Rc<str>)] {
        self.names
            .as_ref()
            .map_or(&[], |names| &names.defines.names)
    }

    /// What it defines, if that is something.
    fn defined(&self) -> Option<&Defined> {
        let defined = self.names.as_ref().map(|names| &names.defines);
        defined.filter(|defined| !defined.names.is_empty())
    }

    fn uses(&self) -> &[Box<str>] {
        self.names.as_ref().map_or(&[], |names| &names.uses)
    }

    fn size(&self) -> usize {
        let defines = self.defines().iter();
        let defines = defines.map(|(name, value)| size_of_value(name, value));
        let uses = self.uses().iter().map(|name| name.len() + PART_SIZE / 2);
        let state = self.state.as_ref().map_or(0, |state| state.len());
        // What stands for these numbers: a part itself and the room that a list and
        // a map take for each text.
        PART_SIZE + state + defines.sum::<usize>() + uses.sum::<usize>()
    }

    /// Begins with another state than it had.
    fn begin_with(&mut self, state: Option<Box<str>>) {
        if self.state != state {
            self.state = state;
            self.is_right = false;
            self.is_changed = true;
        }
    }
}

/// Some parts that follow each other, with their sums.
#[derive(Debug, Default)]
struct Chunk {
    entries: Vec<Entry>,
    bytes: usize,
    size: usize,
    /// How far from its beginning the right ones of it saw.
    reach: usize,
    has_wrong: bool,
    has_right: bool,
    has_defines: bool,
    /// How many of them may show something.
    filled: usize,
    height: Height,
}

/// How high some parts are together: those that were drawn, and the bytes of the others.
#[derive(Clone, Copy, Debug, Default)]
struct Height {
    known: f32,
    unknown: f32,
}

impl Height {
    fn of(entries: &[Entry]) -> Self {
        let mut sum = Self::default();
        for entry in entries {
            if let Some(height) = entry.height {
                sum.known += height;
            } else {
                // A part has at most 64 KiB, and more is only a guess.
                sum.unknown += f32::from(u16::try_from(entry.length).unwrap_or(u16::MAX));
            }
        }
        sum
    }

    /// If a byte that was not drawn is as high as `of_a_byte`.
    fn guess(self, of_a_byte: f32) -> f32 {
        self.unknown.mul_add(of_a_byte, self.known)
    }
}

impl Chunk {
    fn of(entries: Vec<Entry>) -> Self {
        let mut chunk = Self {
            entries,
            ..Self::default()
        };
        chunk.count();
        chunk
    }

    fn count(&mut self) {
        (self.bytes, self.size, self.reach, self.filled) = (0, 0, 0, 0);
        (self.has_wrong, self.has_right, self.has_defines) = (false, false, false);
        self.height = Height::of(&self.entries);
        for entry in &self.entries {
            if entry.is_right {
                self.reach = self.reach.max(self.bytes.saturating_add(entry.seen));
            }
            self.bytes += entry.length;
            self.size += entry.size();
            self.filled += usize::from(!entry.is_always_empty());
            self.has_wrong |= !entry.is_right;
            self.has_right |= entry.is_right;
            self.has_defines |= !entry.defines().is_empty();
        }
    }
}

/// Where a part is among the others. It holds until they change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartIndex {
    chunk: usize,
    entry: usize,
    start: usize,
}

impl PartIndex {
    /// The first byte of the part.
    #[must_use]
    pub const fn start(self) -> usize {
        self.start
    }
}

/// A part of the document as Pleat keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnownPart {
    /// The same number has the same state and text, unless it
    /// [`is_changed`](Self::is_changed).
    pub id: u64,
    /// Its first byte.
    pub start: usize,
    /// How many bytes it has.
    pub length: usize,
    /// How high it was drawn.
    pub height: Option<f32>,
    /// Whether the renderer gave it for the text as it is. If not, it is an old
    /// part, or a stretch whose parts nobody knows.
    pub is_right: bool,
    /// Whether an edit changed what it shows.
    pub is_changed: bool,
}

/// The parts of a document. See the module.
#[derive(Debug)]
pub struct Parts {
    chunks: Vec<Chunk>,
    length: usize,
    next_id: u64,
    /// The value of each name. A part that defines something and changed keeps the old ones
    /// until the renderer has given all parts.
    values: Values,
    /// The last stretch, if it is not asked for: there is no room for more parts.
    full_from: Option<u64>,
    max_count: usize,
    max_size: usize,
    /// How many parts and chunks the questions looked at.
    #[cfg(test)]
    visits: std::cell::Cell<usize>,
}

impl Parts {
    /// Nothing is known of a text of `length` bytes.
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self::with_limits(length, MAX_COUNT, MAX_SIZE)
    }

    fn with_limits(length: usize, max_count: usize, max_size: usize) -> Self {
        Self {
            chunks: vec![Chunk::of(vec![Entry::unknown(0, length, None)])],
            length,
            next_id: 1,
            values: Values::default(),
            full_from: None,
            max_count,
            max_size,
            #[cfg(test)]
            visits: std::cell::Cell::default(),
        }
    }

    /// The chunk that has the byte `offset`, and where it begins. The end of the
    /// text is in the last one.
    fn chunk_at(&self, offset: usize) -> (usize, usize) {
        let mut start = 0;
        for (index, chunk) in self.chunks.iter().enumerate() {
            if offset < start + chunk.bytes || index + 1 == self.chunks.len() {
                return (index, start);
            }
            start += chunk.bytes;
        }
        (0, 0)
    }

    /// The part that has the byte `offset`; the last one for the end of the text.
    #[must_use]
    pub fn at(&self, offset: usize) -> PartIndex {
        let (chunk, mut start) = self.chunk_at(offset);
        let entries = &self.chunks[chunk].entries;
        for (index, entry) in entries.iter().enumerate() {
            if offset < start + entry.length || index + 1 == entries.len() {
                return PartIndex {
                    chunk,
                    entry: index,
                    start,
                };
            }
            start += entry.length;
        }
        PartIndex {
            chunk,
            entry: 0,
            start,
        }
    }

    /// The part after another one.
    #[must_use]
    pub fn after(&self, index: PartIndex) -> Option<PartIndex> {
        let start = index.start + self.entry(index).length;
        if index.entry + 1 < self.chunks[index.chunk].entries.len() {
            return Some(PartIndex {
                entry: index.entry + 1,
                start,
                ..index
            });
        }
        self.first_of(index.chunk + 1, start)
    }

    /// The first part of a chunk that begins at `start`, if there is this chunk.
    fn first_of(&self, chunk: usize, start: usize) -> Option<PartIndex> {
        (chunk < self.chunks.len()).then_some(PartIndex {
            chunk,
            entry: 0,
            start,
        })
    }

    /// The part before another one.
    #[must_use]
    pub fn before(&self, index: PartIndex) -> Option<PartIndex> {
        let (chunk, entry) = match (index.chunk, index.entry) {
            (0, 0) => return None,
            (chunk, 0) => (chunk - 1, self.chunks[chunk - 1].entries.len() - 1),
            (chunk, entry) => (chunk, entry - 1),
        };
        let start = index.start - self.chunks[chunk].entries[entry].length;
        Some(PartIndex {
            chunk,
            entry,
            start,
        })
    }

    /// The part after another one that may show something. A long run of parts that show
    /// nothing costs a look at each chunk.
    #[must_use]
    pub fn after_filled(&self, index: PartIndex) -> Option<PartIndex> {
        let mut next = self.after(index);
        while let Some(index) = next {
            let chunk = &self.chunks[index.chunk];
            next = if index.entry == 0 && chunk.filled == 0 {
                self.first_of(index.chunk + 1, index.start + chunk.bytes)
            } else if self.entry(index).is_always_empty() {
                self.after(index)
            } else {
                break;
            };
        }
        next
    }

    /// The part before another one that may show something.
    #[must_use]
    pub fn before_filled(&self, index: PartIndex) -> Option<PartIndex> {
        let mut next = self.before(index);
        while let Some(index) = next {
            let chunk = &self.chunks[index.chunk];
            next = if index.entry + 1 == chunk.entries.len() && chunk.filled == 0 {
                let end = index.start + self.entry(index).length;
                self.before(PartIndex {
                    chunk: index.chunk,
                    entry: 0,
                    start: end - chunk.bytes,
                })
            } else if self.entry(index).is_always_empty() {
                self.before(index)
            } else {
                break;
            };
        }
        next
    }

    fn entry(&self, index: PartIndex) -> &Entry {
        &self.chunks[index.chunk].entries[index.entry]
    }

    /// What is known of a part.
    #[must_use]
    pub fn get(&self, index: PartIndex) -> KnownPart {
        let entry = self.entry(index);
        KnownPart {
            id: entry.id,
            start: index.start,
            length: entry.length,
            height: entry.height,
            is_right: entry.is_right,
            is_changed: entry.is_changed,
        }
    }

    /// Keeps how high a part was drawn. One that shows something is not empty any more: its
    /// tree has to go when its names are again those with which it showed nothing.
    pub fn set_height(&mut self, index: PartIndex, height: f32) {
        let chunk = &mut self.chunks[index.chunk];
        if height > 0. {
            let entry = &mut chunk.entries[index.entry];
            chunk.filled += usize::from(entry.is_always_empty());
            entry.empty = None;
        }
        let known = &mut chunk.entries[index.entry].height;
        if *known != Some(height) {
            *known = Some(height);
            chunk.height = Height::of(&chunk.entries);
        }
    }

    /// Goes from the beginning of the part `from` down by `distance`, or up, but only over
    /// whole chunks, whose heights are known or guessed. Returns a part near that place and
    /// how far the place is below its beginning.
    #[must_use]
    pub fn pass(&self, from: PartIndex, distance: f32, of_a_byte: f32) -> (PartIndex, f32) {
        let (mut index, mut left) = (from, distance);
        let entries = &self.chunks[from.chunk].entries;
        let bytes = |entries: &[Entry]| entries.iter().map(|entry| entry.length).sum::<usize>();
        if distance > 0. {
            let mut rest = Height::of(&entries[from.entry..]).guess(of_a_byte);
            let mut end = from.start + bytes(&entries[from.entry..]);
            while left >= rest
                && let Some(next) = self.first_of(index.chunk + 1, end)
            {
                left -= rest;
                index = next;
                let chunk = &self.chunks[index.chunk];
                rest = chunk.height.guess(of_a_byte);
                end += chunk.bytes;
            }
            return (index, left);
        }
        let above = Height::of(&entries[..from.entry]).guess(of_a_byte);
        if left + above >= 0. {
            return (index, left);
        }
        left += above;
        index.start -= bytes(&entries[..from.entry]);
        index.entry = 0;
        while left < 0. && index.chunk > 0 {
            index.chunk -= 1;
            let chunk = &self.chunks[index.chunk];
            index.start -= chunk.bytes;
            left += chunk.height.guess(of_a_byte);
        }
        (index, left)
    }

    /// Keeps that a part showed nothing when it was drawn with names of this
    /// [`sum_of_names`].
    pub fn set_empty(&mut self, index: PartIndex, names: u64) {
        let chunk = &mut self.chunks[index.chunk];
        let entry = &mut chunk.entries[index.entry];
        let was_empty = entry.is_always_empty();
        entry.empty = Some(names);
        if entry.is_always_empty() && !was_empty {
            chunk.filled -= 1;
        }
    }

    /// Whether a part shows nothing, as far as it was drawn as it is.
    #[must_use]
    pub fn is_empty(&self, index: PartIndex) -> bool {
        let entry = self.entry(index);
        let is_same = |empty| entry.uses().is_empty() || empty == sum_of_names(&self.names(entry));
        entry.is_right && !entry.is_changed && entry.empty.is_some_and(is_same)
    }

    /// Forgets the heights: the view has another width.
    pub fn forget_heights(&mut self) {
        let entries = self.chunks.iter_mut().flat_map(|chunk| &mut chunk.entries);
        for entry in entries {
            entry.height = None;
        }
        for chunk in &mut self.chunks {
            chunk.height = Height::of(&chunk.entries);
        }
    }

    /// Another instance of the plugin answers from now on, so nothing that is known
    /// counts. The parts stay in their places until there are others.
    pub fn doubt(&mut self) {
        for chunk in &mut self.chunks {
            for entry in &mut chunk.entries {
                entry.is_right = false;
                entry.is_changed = true;
            }
            chunk.count();
        }
        self.full_from = None;
        // The first part of a document begins with nothing.
        if let Some(first) = self.chunks.first_mut().and_then(|c| c.entries.first_mut()) {
            first.state = None;
        }
    }

    /// Whether the document goes on after the last part that there is room for.
    #[must_use]
    pub fn is_cut(&self) -> bool {
        let last = self.chunks.last().and_then(|chunk| chunk.entries.last());
        self.full_from.is_some() && last.map(|entry| entry.id) == self.full_from
    }

    /// Follows a change of the text. Each part whose text that it saw changed is
    /// wrong now, and the others move.
    ///
    /// # Panics
    ///
    /// The change is not one of this text.
    pub fn change(&mut self, change: TextChange) {
        let end = change.start + change.removed;
        assert!(end <= self.length, "the change is outside the text");
        let target = self.at(change.start);
        self.length = self.length - change.removed + change.inserted;
        // An insertion at the beginning of a part changes this part.
        let is_after = |start: usize| {
            if change.removed == 0 {
                start > change.start
            } else {
                start >= end
            }
        };
        let mut start = 0;
        let mut last = target.chunk;
        for (index, chunk) in self.chunks.iter_mut().enumerate() {
            let next = start + chunk.bytes;
            if is_after(start) && index > target.chunk {
                break;
            }
            if index >= target.chunk || start.saturating_add(chunk.reach) > change.start {
                let mut at = start;
                for (place, entry) in chunk.entries.iter_mut().enumerate() {
                    let length = entry.length;
                    if at.saturating_add(entry.seen) > change.start && !is_after(at) {
                        entry.is_right = false;
                    }
                    let overlap = end.min(at + length).saturating_sub(change.start.max(at));
                    entry.length -= overlap;
                    entry.is_changed |= overlap > 0;
                    if (index, place) == (target.chunk, target.entry) {
                        entry.length += change.inserted;
                        entry.is_changed = true;
                        entry.is_right = false;
                    }
                    at += length;
                }
                if index < target.chunk {
                    chunk.count();
                }
                last = last.max(index);
            }
            start = next;
        }
        self.join(target.chunk, last);
        let size = self.size();
        let count: usize = self.chunks.iter().map(|chunk| chunk.entries.len()).sum();
        if size < self.max_size / 10 * 9 && count < self.max_count / 10 * 9 {
            // There is room for more of them again.
            self.full_from = None;
        }
    }

    /// Drops the parts without text in the chunks from `first` to `last`. What was
    /// after one of them begins now where it began.
    fn join(&mut self, first: usize, last: usize) {
        // The one after them may begin otherwise, and the one before them says
        // whether that counts.
        let first = first.saturating_sub(1);
        let last = (last + 1).min(self.chunks.len() - 1);
        let is_empty = self.length == 0;
        let mut values = std::mem::take(&mut self.values);
        self.rebuild(first, last, |entries| {
            let mut kept: Vec<Entry> = Vec::with_capacity(entries.len());
            let mut dropped: Option<Option<Box<str>>> = None;
            for mut entry in entries.drain(..) {
                if let Some(state) = dropped.take() {
                    entry.begin_with(state);
                }
                let is_only = is_empty && kept.is_empty();
                if entry.length > 0 || is_only {
                    kept.push(entry);
                    continue;
                }
                if let Some(defined) = entry.defined() {
                    values.remove(defined);
                }
                // After a wrong part nobody knows how the next one begins.
                let is_known = kept
                    .last()
                    .map_or(first == 0, |before: &Entry| before.is_right);
                if is_known {
                    dropped = Some(entry.state);
                }
            }
            *entries = kept;
        });
        self.values = values;
    }

    /// Changes the entries of the chunks from `first` to `last`, and cuts them anew.
    fn rebuild<T>(
        &mut self,
        first: usize,
        last: usize,
        change: impl FnOnce(&mut Vec<Entry>) -> T,
    ) -> T {
        let old = self.chunks.splice(first..=last, std::iter::empty());
        let mut entries: Vec<Entry> = old.flat_map(|chunk| chunk.entries).collect();
        let result = change(&mut entries);
        let mut chunks = Vec::new();
        while entries.len() > 2 * CHUNK {
            let rest = entries.split_off(CHUNK);
            chunks.push(Chunk::of(std::mem::replace(&mut entries, rest)));
        }
        if !entries.is_empty() {
            chunks.push(Chunk::of(entries));
        }
        self.chunks.splice(first..first, chunks);
        result
    }

    /// The first wrong part.
    fn first_wrong(&self) -> Option<PartIndex> {
        let mut start = 0;
        let chunk = self.chunks.iter().position(|chunk| {
            if !chunk.has_wrong {
                start += chunk.bytes;
            }
            chunk.has_wrong
        })?;
        for (entry, known) in self.chunks[chunk].entries.iter().enumerate() {
            if !known.is_right {
                return Some(PartIndex {
                    chunk,
                    entry,
                    start,
                });
            }
            start += known.length;
        }
        None
    }

    /// Where the first wrong part begins: all before it are right.
    #[must_use]
    pub fn right_until(&self) -> Option<usize> {
        self.first_wrong().map(|first| first.start)
    }

    /// The first wrong part that the renderer can be asked for.
    fn wanted(&self) -> Option<PartIndex> {
        let first = self.first_wrong()?;
        (!self.is_cut() || self.after(first).is_some()).then_some(first)
    }

    /// What to ask the renderer next for parts of at most `bytes` and `lines`; none
    /// if all are right.
    #[must_use]
    pub fn question(&self, bytes: usize, lines: usize) -> Option<Outline> {
        let first = self.wanted()?;
        let start = PartPlace {
            offset: first.start,
            state: self.state(first),
        };
        let mut ends = Vec::new();
        let mut next = self.after(first);
        while let Some(index) = next.filter(|_| ends.len() < MAX_PARTS) {
            #[cfg(test)]
            self.visits.set(self.visits.get() + 1);
            let chunk = &self.chunks[index.chunk];
            if index.entry == 0 && !chunk.has_right {
                // After another instance came, this is most of the document.
                next = self.first_of(index.chunk + 1, index.start + chunk.bytes);
                continue;
            }
            if self.entry(index).is_right {
                ends.push(PartPlace {
                    offset: index.start,
                    state: self.state(index),
                });
            }
            next = self.after(index);
        }
        Some(Outline {
            start,
            bytes,
            lines,
            ends,
        })
    }

    fn state(&self, index: PartIndex) -> Option<String> {
        let state = self.entry(index).state.as_ref();
        state.map(ToString::to_string)
    }

    /// Takes the answer to the last [`question`](Self::question), whose text has not
    /// changed since. Returns the parts that stand in for older ones: the old number
    /// and the new one. What an old one shows can stay until the new one is drawn.
    ///
    /// # Panics
    ///
    /// The answer is not one to that question.
    pub fn answer(&mut self, parts: Vec<Part>) -> Vec<(u64, u64)> {
        let Some(first) = self.first_wrong() else {
            return Vec::new();
        };
        let end = first.start + parts.iter().map(|part| part.length).sum::<usize>();
        assert!(end <= self.length, "the parts are outside the text");
        let last = self.chunk_at(end).0.max(first.chunk);
        let places = self.places(first, end, &parts);
        let mut next_id = self.next_id;
        let mut values = std::mem::take(&mut self.values);
        let pairs = self.rebuild(first.chunk, last, |entries| {
            let rest = entries.split_off(first.entry);
            let range = first.start..end;
            let (new, pairs) = replaced(rest, parts, range, &mut next_id, places, &mut values);
            entries.extend(new);
            pairs
        });
        self.next_id = next_id;
        self.values = values;
        self.cut();
        if self.size() + self.values.old_size() > self.max_size {
            // The old values have only the room that the parts leave.
            self.values.forget_old();
        }
        self.refresh_values();
        pairs
    }

    /// Places for those of `parts` that define names, between the ones before `first` and
    /// the ones from `end` on.
    fn places(&mut self, first: PartIndex, end: usize, parts: &[Part]) -> Option<Places> {
        let count = parts.iter().filter(|part| !part.defines.is_empty()).count();
        if count == 0 {
            return None;
        }
        let (before, after) = self.places_around(first, end);
        Places::between(before, after, count).or_else(|| {
            let entries = self.chunks.iter_mut().flat_map(|chunk| &mut chunk.entries);
            let names = entries.filter_map(|entry| entry.names.as_mut());
            let defines = names.map(|names| &mut names.defines);
            self.values
                .place_anew(defines.filter(|defined| !defined.names.is_empty()));
            let (before, after) = self.places_around(first, end);
            Places::between(before, after, count)
        })
    }

    /// The places of the last part before `first` that defines names, and of the first one
    /// from `end` on.
    fn places_around(&self, first: PartIndex, end: usize) -> (u128, u128) {
        let place = |entry: &Entry| entry.defined().map(|defined| defined.place);
        let (before, rest) = self.chunks.split_at(first.chunk);
        let mut own = rest[0].entries[..first.entry].iter().rev();
        let mut others = before.iter().rev().filter(|chunk| chunk.has_defines);
        let before = own.find_map(place).or_else(|| {
            let mut entries = others.next()?.entries.iter().rev();
            entries.find_map(place)
        });
        let mut start = first.start
            - rest[0].entries[..first.entry]
                .iter()
                .map(|e| e.length)
                .sum::<usize>();
        let after = rest.iter().find_map(|chunk| {
            let begin = start;
            start += chunk.bytes;
            if !chunk.has_defines || start < end {
                return None;
            }
            let mut at = begin;
            chunk.entries.iter().find_map(|entry| {
                let is_after = at >= end;
                at += entry.length;
                place(entry).filter(|_| is_after)
            })
        });
        (before.unwrap_or(0), after.unwrap_or(u128::MAX))
    }

    /// Lets the definitions count as they are now, once the renderer has given all parts.
    fn refresh_values(&mut self) {
        // The old values stay until then, but not without a limit.
        let is_full = self.values.is_full(self.max_size / 64);
        if is_full || self.values.has_old() && self.wanted().is_none() {
            self.values.forget_old();
        }
    }

    /// Another number after each change of a value of a name.
    pub fn values_version(&mut self) -> u64 {
        self.refresh_values();
        self.values.version
    }

    /// What the renderer needs to draw a part: also the names that it uses and that
    /// have a value.
    pub fn render(&mut self, index: PartIndex) -> PartRender {
        self.refresh_values();
        let entry = self.entry(index);
        PartRender {
            start: PartPlace {
                offset: index.start,
                state: self.state(index),
            },
            length: entry.length,
            names: self.names(entry),
        }
    }

    /// The names that a part uses and that have a value.
    fn names(&self, entry: &Entry) -> Vec<(String, String)> {
        let mut names: Vec<(String, String)> = Vec::new();
        for name in entry.uses() {
            let is_new = names.iter().all(|(known, _)| **known != **name);
            if let Some(value) = is_new.then(|| self.values.get(name)).flatten() {
                names.push((name.to_string(), value.to_string()));
            }
        }
        names
    }

    /// What the parts count, with their states and names.
    fn size(&self) -> usize {
        self.chunks.iter().map(|chunk| chunk.size).sum()
    }

    /// Gives up the last parts if there are too many.
    fn cut(&mut self) {
        let mut count: usize = self.chunks.iter().map(|chunk| chunk.entries.len()).sum();
        let mut size = self.size();
        if count <= self.max_count && size <= self.max_size {
            return;
        }
        let mut length = 0;
        let mut state = None;
        // One more takes the place of those that go, and the first one stays.
        while count >= self.max_count || size + PART_SIZE > self.max_size {
            let Some(chunk) = self.chunks.last_mut() else {
                break;
            };
            let Some(entry) = chunk.entries.pop() else {
                self.chunks.pop();
                continue;
            };
            count -= 1;
            size -= entry.size();
            length += entry.length;
            if let Some(defined) = entry.defined() {
                self.values.remove(defined);
            }
            state = entry.state;
        }
        let tail = Entry::unknown(self.next_id, length, state);
        self.full_from = Some(tail.id);
        self.next_id += 1;
        if let Some(chunk) = self.chunks.last_mut() {
            chunk.entries.push(tail);
            chunk.count();
        } else {
            self.chunks.push(Chunk::of(vec![tail]));
        }
    }
}

/// A number for these names. Two lists have the same one only by a rare chance.
#[must_use]
pub fn sum_of_names(names: &[(String, String)]) -> u64 {
    let mut hasher = DefaultHasher::new();
    names.hash(&mut hasher);
    hasher.finish()
}

/// The entries `old`, the first of which begins at `range.start`, with `parts` in
/// place of those in `range`. Returns also the pairs of [`Parts::answer`].
fn replaced(
    old: Vec<Entry>,
    parts: Vec<Part>,
    range: Range<usize>,
    next_id: &mut u64,
    mut places: Option<Places>,
    values: &mut Values,
) -> (Vec<Entry>, Vec<(u64, u64)>) {
    let mut old = old.into_iter().peekable();
    let mut at = range.start;
    // What is in the range, each with its beginning.
    let mut covered = Vec::new();
    while let Some(entry) =
        old.next_if(|entry| at + entry.length <= range.end && (at < range.end || entry.length == 0))
    {
        let start = at;
        at += entry.length;
        if let Some(defined) = entry.defined() {
            values.remove(defined);
        }
        covered.push((start, entry));
    }
    // The beginning of the next one can be in the new parts. What it defines goes before they
    // take its place.
    if let Some(defined) = old
        .peek()
        .and_then(Entry::defined)
        .filter(|_| at < range.end)
    {
        values.remove(defined);
    }
    let mut state = match (covered.first(), old.peek()) {
        (Some((_, entry)), _) | (None, Some(entry)) => entry.state.clone(),
        (None, None) => None,
    };
    let mut covered = covered.into_iter().peekable();
    let mut start = range.start;
    let mut entries = Vec::with_capacity(parts.len() + old.len());
    // The numbers and heights of old parts that are gone, and the places of new ones.
    let (mut gone, mut new) = (Vec::new(), Vec::new());
    for part in parts {
        while let Some((_, entry)) = covered.next_if(|(before, _)| *before < start) {
            gone.push((entry.id, entry.height));
        }
        let same = covered.next_if(|(before, entry)| {
            *before == start
                && !entry.is_changed
                && entry.length == part.length
                && entry.state == state
        });
        let (id, height, empty) = same.map_or_else(
            || {
                new.push(entries.len());
                *next_id += 1;
                (*next_id - 1, None, None)
            },
            |(_, entry)| (entry.id, entry.height, entry.empty),
        );
        start += part.length;
        let next = part.state.map(String::into_boxed_str);
        let defines = part.defines.into_iter();
        let defines = defines.map(|(name, value)| (name.into(), value.into()));
        let mut defines = Defined {
            place: 0,
            names: defines.collect(),
        };
        if let Some(places) = places.as_mut().filter(|_| !defines.names.is_empty()) {
            defines.place = places.next();
            values.add(&defines);
        }
        let names = Names {
            defines,
            uses: part.uses.into_iter().map(String::into_boxed_str).collect(),
        };
        let has_names = !names.defines.names.is_empty() || !names.uses.is_empty();
        entries.push(Entry {
            id,
            length: part.length,
            seen: part.seen,
            state: std::mem::replace(&mut state, next),
            names: has_names.then(|| Box::new(names)),
            height,
            empty,
            is_right: true,
            is_changed: false,
        });
    }
    gone.extend(covered.map(|(_, entry)| (entry.id, entry.height)));
    if let Some(mut entry) = old.next() {
        if at < range.end {
            // The beginning of this one is in the new parts, and what it shows too.
            gone.push((entry.id, entry.height));
            entry = Entry::unknown(*next_id, entry.length - (range.end - at), None);
            *next_id += 1;
        }
        entry.begin_with(state);
        entries.push(entry);
    }
    entries.extend(old);
    let pairs = gone.into_iter().zip(new).map(|((id, height), place)| {
        // It will have about the same one, unless it shows something now.
        entries[place].height = height.filter(|height| *height > 0.);
        (id, entries[place].id)
    });
    let pairs = pairs.collect();
    (entries, pairs)
}

#[cfg(test)]
mod tests;
