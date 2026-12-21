//! Headless editing kernel of Pleat (spec R-005, R-006, R-008).
//!
//! This is the minimal start of the kernel for the feasibility prototype
//! (plan increment 3): one text buffer with a document revision, one caret
//! with a selection, caret movement and deletion by grapheme cluster, and
//! undo and redo. It has no UI dependency.
//!
//! All offsets are UTF-8 byte offsets into the text. An offset must lie on a
//! character boundary; a public method rejects any other offset with an
//! [`EditError`] and never panics on it. The text lives in a [`TextStorage`]
//! backend: [`Buffer`] uses the rope, and another backend gives the same edit
//! semantics through [`TextBuffer`] (R-006).

mod chunked;
mod clipboard;
mod file;
mod grapheme;
mod navigation;
mod storage;

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;

pub use chunked::ChunkedStorage;
pub use clipboard::{Clipboard, MemoryClipboard};
pub use storage::{RopeStorage, TextStorage};

/// A selection: the anchor stays fixed while the head (the caret) moves.
///
/// When anchor and head are equal, the selection is empty and is just the
/// caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    anchor: usize,
    head: usize,
}

impl Selection {
    /// A selection from `anchor` to `head`, both byte offsets.
    #[must_use]
    pub const fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    /// An empty selection: the caret at `offset`.
    #[must_use]
    pub const fn caret(offset: usize) -> Self {
        Self::new(offset, offset)
    }

    /// The fixed end of the selection.
    #[must_use]
    pub const fn anchor(self) -> usize {
        self.anchor
    }

    /// The moving end of the selection: the caret.
    #[must_use]
    pub const fn head(self) -> usize {
        self.head
    }

    /// The lower offset of the two ends.
    #[must_use]
    pub const fn start(self) -> usize {
        if self.anchor < self.head {
            self.anchor
        } else {
            self.head
        }
    }

    /// The higher offset of the two ends.
    #[must_use]
    pub const fn end(self) -> usize {
        if self.anchor < self.head {
            self.head
        } else {
            self.anchor
        }
    }

    /// Whether the selection covers no text.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    /// The selected byte range, from [`start`](Self::start) to
    /// [`end`](Self::end).
    #[must_use]
    pub const fn range(self) -> Range<usize> {
        self.start()..self.end()
    }
}

/// A rejected offset or range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The offset is past the end of the text.
    OutOfBounds {
        /// The rejected offset.
        offset: usize,
        /// The text length in bytes.
        len: usize,
    },
    /// The offset is inside a multi-byte character.
    NotCharBoundary {
        /// The rejected offset.
        offset: usize,
    },
    /// The range starts after it ends.
    InvertedRange {
        /// The range start.
        start: usize,
        /// The range end.
        end: usize,
    },
}

impl fmt::Display for EditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds { offset, len } => {
                write!(
                    formatter,
                    "offset {offset} is past the end of the text ({len} bytes)"
                )
            }
            Self::NotCharBoundary { offset } => {
                write!(formatter, "offset {offset} is inside a character")
            }
            Self::InvertedRange { start, end } => {
                write!(formatter, "range {start}..{end} starts after it ends")
            }
        }
    }
}

impl std::error::Error for EditError {}

/// The default undo budget of a buffer: 64 MB (spec R-010a).
pub const DEFAULT_UNDO_BUDGET: usize = 64_000_000;

/// The bytes each undo transaction counts against the budget on top of its
/// removed and inserted text: an estimate of its bookkeeping, fixed so the
/// count is the same on every platform.
pub const UNDO_TRANSACTION_OVERHEAD: usize = 64;

/// One recorded change, a whole undo transaction: the text at `start` that
/// was `removed` became `inserted`, and the selection went from `before` to
/// `after`.
#[derive(Clone, Debug)]
struct Change {
    start: usize,
    removed: String,
    inserted: String,
    before: Selection,
    after: Selection,
}

impl Change {
    /// What the transaction counts against the undo budget.
    const fn cost(&self) -> usize {
        UNDO_TRANSACTION_OVERHEAD + self.removed.len() + self.inserted.len()
    }
}

/// A text buffer with one selection and undo history, over the storage
/// backend `S`.
///
/// Every change to the text, including undo and redo, raises the
/// [revision](Self::revision) by one. Moving the caret or the selection does
/// not change the text, so it keeps the revision and records no history.
///
/// The undo and redo history together stay within the
/// [undo budget](Self::undo_budget); over it, the oldest undo transactions
/// are dropped whole. That never changes the text (spec R-010a).
#[derive(Clone, Debug)]
pub struct TextBuffer<S> {
    storage: S,
    selection: Selection,
    revision: u64,
    undo: VecDeque<Change>,
    redo: Vec<Change>,
    /// The sum of [`Change::cost`] over `undo` and `redo`.
    history_bytes: usize,
    undo_budget: usize,
    /// The column, in grapheme clusters, that a run of vertical moves keeps.
    goal: Option<usize>,
}

impl<S: Default> Default for TextBuffer<S> {
    fn default() -> Self {
        Self {
            storage: S::default(),
            selection: Selection::default(),
            revision: 0,
            undo: VecDeque::new(),
            redo: Vec::new(),
            history_bytes: 0,
            undo_budget: DEFAULT_UNDO_BUDGET,
            goal: None,
        }
    }
}

impl Default for Selection {
    fn default() -> Self {
        Self::caret(0)
    }
}

/// The buffer the editor uses: a [`TextBuffer`] over the rope.
pub type Buffer = TextBuffer<RopeStorage>;

impl<S: TextStorage> TextBuffer<S> {
    /// An empty buffer at revision 0.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A buffer that holds `text`, with the caret at offset 0, at revision 0
    /// and with no history.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self {
            storage: S::from_text(text),
            ..Self::default()
        }
    }

    /// The whole text.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        self.storage.write_to(&mut text);
        text
    }

    /// The text in `range`.
    ///
    /// # Errors
    ///
    /// Returns an [`EditError`] if the range is inverted, past the end, or
    /// does not start and end on character boundaries.
    pub fn slice(&self, range: Range<usize>) -> Result<String, EditError> {
        self.check_range(&range)?;
        Ok(self.storage.slice(range))
    }

    /// The text length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.storage.len()
    }

    /// Whether the text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The number of lines. Lines end at LF, CRLF or CR (R-008). An empty
    /// text has one line, and a final line break starts an empty last line.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.storage.len_lines()
    }

    /// The byte range of line `line` without its line break, or `None` if
    /// there is no such line.
    #[must_use]
    pub fn line_range(&self, line: usize) -> Option<Range<usize>> {
        let lines = self.storage.len_lines();
        if line >= lines {
            return None;
        }
        let start = self.storage.line_to_byte(line);
        let mut end = if line + 1 == lines {
            self.storage.len()
        } else {
            self.storage.line_to_byte(line + 1)
        };
        let ends_with = |end: usize, byte: u8| end > start && self.storage.byte(end - 1) == byte;
        if ends_with(end, b'\n') {
            end -= 1;
            if ends_with(end, b'\r') {
                end -= 1;
            }
        } else if ends_with(end, b'\r') {
            end -= 1;
        }
        Some(start..end)
    }

    /// The line that holds `offset`. A line break belongs to the line it
    /// ends; the end of the text belongs to the last line.
    ///
    /// # Errors
    ///
    /// Returns an [`EditError`] if the offset is past the text or inside a
    /// character.
    pub fn line_of(&self, offset: usize) -> Result<usize, EditError> {
        self.check_offset(offset)?;
        Ok(self.storage.byte_to_line(offset))
    }

    /// The text length in UTF-16 code units, as platform text input counts
    /// it.
    #[must_use]
    pub fn len_utf16(&self) -> usize {
        self.storage.len_utf16()
    }

    /// The UTF-16 code unit offset of byte offset `offset`.
    ///
    /// # Errors
    ///
    /// Returns an [`EditError`] if the offset is past the text or inside a
    /// character.
    pub fn offset_to_utf16(&self, offset: usize) -> Result<usize, EditError> {
        self.check_offset(offset)?;
        Ok(self.storage.byte_to_utf16(offset))
    }

    /// The byte offset of UTF-16 code unit offset `utf16`. An offset past the
    /// text gives the text length; one between the two halves of a surrogate
    /// pair gives the start of that character.
    #[must_use]
    pub fn utf16_to_offset(&self, utf16: usize) -> usize {
        let utf16 = utf16.min(self.storage.len_utf16());
        self.storage.utf16_to_byte(utf16)
    }

    /// The document revision. It starts at 0 and rises by one with each
    /// change to the text.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// The current selection.
    #[must_use]
    pub const fn selection(&self) -> Selection {
        self.selection
    }

    /// The most bytes the undo and redo history may hold; see
    /// [`UNDO_TRANSACTION_OVERHEAD`] for how a transaction counts.
    #[must_use]
    pub const fn undo_budget(&self) -> usize {
        self.undo_budget
    }

    /// Sets the undo budget. A budget below the current history drops the
    /// oldest undo transactions at once, then, if that is not enough, the
    /// farthest redo transactions; the text stays as it is.
    pub fn set_undo_budget(&mut self, bytes: usize) {
        self.undo_budget = bytes;
        self.evict();
    }

    /// The bytes the undo and redo history counts against the budget.
    #[must_use]
    pub const fn history_bytes(&self) -> usize {
        self.history_bytes
    }

    /// Whether [`undo`](Self::undo) has a change to revert.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether [`redo`](Self::redo) has a change to apply again.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Sets the selection. Both ends may be anywhere on a character
    /// boundary, also inside a grapheme cluster.
    ///
    /// # Errors
    ///
    /// Returns an [`EditError`] if an end is past the text or inside a
    /// character. The selection then stays unchanged.
    pub fn set_selection(&mut self, selection: Selection) -> Result<(), EditError> {
        self.check_offset(selection.anchor)?;
        self.check_offset(selection.head)?;
        self.goal = None;
        self.selection = selection;
        Ok(())
    }

    /// Types `text`: it replaces the selection, and the caret goes to the
    /// end of the inserted text. If that leaves the text as it was, only the
    /// caret moves: no new revision and no history.
    pub fn insert(&mut self, text: &str) {
        let range = self.selection.range();
        self.apply(range, text);
    }

    /// Replaces the text in `range` with `text`. The caret goes to the end of
    /// the inserted text. If that leaves the text as it was, only the caret
    /// moves: no new revision and no history.
    ///
    /// # Errors
    ///
    /// Returns an [`EditError`] if the range is inverted, past the end, or
    /// does not start and end on character boundaries. The buffer then stays
    /// unchanged.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<(), EditError> {
        self.check_range(&range)?;
        self.apply(range, text);
        Ok(())
    }

    /// Backspace: deletes the selection, or the grapheme cluster before the
    /// caret if the selection is empty. A caret inside a cluster deletes that
    /// whole cluster, so no part of a cluster is left behind.
    pub fn delete_backward(&mut self) {
        let range = if self.selection.is_empty() {
            let head = self.selection.head;
            if head == 0 {
                return;
            }
            // The next boundary after the previous one is the caret itself,
            // or the end of the cluster that contains the caret.
            let start = grapheme::previous_boundary(&self.storage, head);
            start..grapheme::next_boundary(&self.storage, start)
        } else {
            self.selection.range()
        };
        self.apply(range, "");
    }

    /// Delete: deletes the selection, or the grapheme cluster after the
    /// caret if the selection is empty. A caret inside a cluster deletes that
    /// whole cluster, so no part of a cluster is left behind.
    pub fn delete_forward(&mut self) {
        let range = if self.selection.is_empty() {
            let head = self.selection.head;
            if head == self.len() {
                return;
            }
            // The previous boundary before the next one is the caret itself,
            // or the start of the cluster that contains the caret.
            let end = grapheme::next_boundary(&self.storage, head);
            grapheme::previous_boundary(&self.storage, end)..end
        } else {
            self.selection.range()
        };
        self.apply(range, "");
    }

    /// Moves the caret one grapheme cluster left. With `extend`, the anchor
    /// stays and the selection grows or shrinks. Without it, a non-empty
    /// selection collapses to its start, and an empty one moves.
    pub fn move_left(&mut self, extend: bool) {
        self.goal = None;
        self.selection = if extend {
            Selection::new(
                self.selection.anchor,
                grapheme::previous_boundary(&self.storage, self.selection.head),
            )
        } else if self.selection.is_empty() {
            Selection::caret(grapheme::previous_boundary(
                &self.storage,
                self.selection.head,
            ))
        } else {
            Selection::caret(self.selection.start())
        };
    }

    /// Moves the caret one grapheme cluster right. With `extend`, the anchor
    /// stays and the selection grows or shrinks. Without it, a non-empty
    /// selection collapses to its end, and an empty one moves.
    pub fn move_right(&mut self, extend: bool) {
        self.goal = None;
        self.selection = if extend {
            Selection::new(
                self.selection.anchor,
                grapheme::next_boundary(&self.storage, self.selection.head),
            )
        } else if self.selection.is_empty() {
            Selection::caret(grapheme::next_boundary(&self.storage, self.selection.head))
        } else {
            Selection::caret(self.selection.end())
        };
    }

    /// Reverts the latest change and restores the selection from before it.
    /// Returns `false`, and changes nothing, if there is no change to revert.
    pub fn undo(&mut self) -> bool {
        let Some(change) = self.undo.pop_back() else {
            return false;
        };
        let start = change.start;
        self.splice(start..start + change.inserted.len(), &change.removed);
        self.goal = None;
        self.selection = change.before;
        self.redo.push(change);
        true
    }

    /// Applies the latest reverted change again and restores the selection
    /// from after it. Returns `false`, and changes nothing, if there is no
    /// reverted change.
    pub fn redo(&mut self) -> bool {
        let Some(change) = self.redo.pop() else {
            return false;
        };
        let start = change.start;
        self.splice(start..start + change.removed.len(), &change.inserted);
        self.goal = None;
        self.selection = change.after;
        self.undo.push_back(change);
        true
    }

    /// Replaces a checked range, puts the caret after the new text, records
    /// the change and clears the redo history. An edit that leaves the text
    /// as it was only moves the caret: it keeps the revision and the history.
    fn apply(&mut self, range: Range<usize>, text: &str) {
        let after = Selection::caret(range.start + text.len());
        let removed = self.storage.slice(range.clone());
        if removed == text {
            self.goal = None;
            self.selection = after;
            return;
        }
        let before = self.selection;
        self.splice(range.clone(), text);
        self.goal = None;
        self.selection = after;
        let change = Change {
            start: range.start,
            removed,
            inserted: text.to_owned(),
            before,
            after,
        };
        let freed: usize = self.redo.drain(..).map(|change| change.cost()).sum();
        self.history_bytes = self.history_bytes - freed + change.cost();
        self.undo.push_back(change);
        self.evict();
    }

    /// Drops the oldest undo transactions while the history is over the
    /// budget. Only a lower budget can leave the redo history alone over it;
    /// then the redo farthest from the current text goes first (the bottom
    /// of the stack), so the rest can still be redone in order.
    fn evict(&mut self) {
        while self.history_bytes > self.undo_budget {
            let Some(change) = self.undo.pop_front() else {
                break;
            };
            self.history_bytes -= change.cost();
        }
        // Count the redo prefix to drop first, then drain it in one go, so a
        // long redo history is not shifted once per entry.
        let mut dropped = 0;
        let mut freed = 0;
        for change in &self.redo {
            if self.history_bytes - freed <= self.undo_budget {
                break;
            }
            freed += change.cost();
            dropped += 1;
        }
        self.redo.drain(..dropped);
        self.history_bytes -= freed;
    }

    /// Replaces a checked byte range in the storage and raises the revision.
    fn splice(&mut self, range: Range<usize>, text: &str) {
        self.storage.splice(range, text);
        self.revision += 1;
    }

    fn check_offset(&self, offset: usize) -> Result<(), EditError> {
        let len = self.len();
        if offset > len {
            return Err(EditError::OutOfBounds { offset, len });
        }
        if !self.storage.is_char_boundary(offset) {
            return Err(EditError::NotCharBoundary { offset });
        }
        Ok(())
    }

    fn check_range(&self, range: &Range<usize>) -> Result<(), EditError> {
        if range.start > range.end {
            return Err(EditError::InvertedRange {
                start: range.start,
                end: range.end,
            });
        }
        self.check_offset(range.start)?;
        self.check_offset(range.end)
    }
}

#[cfg(test)]
mod tests;
