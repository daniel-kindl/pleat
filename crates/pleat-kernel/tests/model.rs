//! Seeded property test (spec AC-006), a contract test for every storage
//! backend: random edits on a [`TextBuffer`] must keep its text, selection,
//! revision, undo and redo state, lines and UTF-16 length equal to a plain
//! `String` model after every operation.
//!
//! The model finds grapheme boundaries with `grapheme_indices` on the whole
//! string, independent of the kernel's chunk-by-chunk search on the storage.

use std::ops::Range;

use pleat_kernel::{ChunkedStorage, RopeStorage, Selection, TextBuffer, TextStorage};
use unicode_segmentation::UnicodeSegmentation;

const SEEDS: u64 = 100;
const OPERATIONS: usize = 1_000;

/// Text pieces that make the generator hit the hard cases: combining marks,
/// ZWJ sequences, lone joiners, regional indicators, CR, LF and CRLF, and
/// right-to-left Arabic (with a combining fatha) and Hebrew.
const PIECES: [&str; 19] = [
    "a",
    "b",
    " ",
    "\n",
    "\r",
    "\r\n",
    "e\u{301}",
    "\u{301}",
    "\u{200D}",
    "\u{1F469}\u{200D}\u{1F4BB}",
    "\u{1F1E8}",
    "\u{1F1E8}\u{1F1FF}",
    "\u{65E5}\u{672C}",
    "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
    "\u{1100}\u{1161}",
    "x\u{308}",
    "\u{645}\u{631}\u{62D}\u{628}\u{627}",
    "\u{628}\u{64E}",
    "\u{5E9}\u{5DC}\u{5D5}\u{5DD}",
];

/// `SplitMix64`: small, seeded and stable across platforms and versions.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    /// A value in `0..bound`; `bound` must not be 0.
    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound as u64).unwrap_or(0)
    }

    fn text(&mut self) -> String {
        // Mostly short inserts, sometimes a long one that spans rope chunks.
        let pieces = if self.below(10) == 0 {
            20 + self.below(60)
        } else {
            1 + self.below(4)
        };
        (0..pieces)
            .map(|_| PIECES[self.below(PIECES.len())])
            .collect()
    }

    /// A character boundary of `text`, also one inside a cluster.
    fn char_boundary(&mut self, text: &str) -> usize {
        let boundaries: Vec<usize> = text
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([text.len()])
            .collect();
        boundaries[self.below(boundaries.len())]
    }
}

#[derive(Clone, Debug)]
struct ModelChange {
    text_before: String,
    text_after: String,
    before: Selection,
    after: Selection,
}

/// The reference model: the obvious implementation on a `String`.
#[derive(Default)]
struct Model {
    text: String,
    selection: Selection,
    revision: u64,
    undo: Vec<ModelChange>,
    redo: Vec<ModelChange>,
}

impl Model {
    fn boundaries(&self) -> impl Iterator<Item = usize> + '_ {
        self.text
            .grapheme_indices(true)
            .map(|(offset, _)| offset)
            .chain([self.text.len()])
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.boundaries()
            .find(|&boundary| boundary > offset)
            .unwrap_or(self.text.len())
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.boundaries()
            .take_while(|&boundary| boundary < offset)
            .last()
            .unwrap_or(0)
    }

    /// The byte range of the cluster that `contains` accepts, if any.
    fn cluster(&self, contains: impl Fn(usize, usize) -> bool) -> Option<(usize, usize)> {
        self.text
            .grapheme_indices(true)
            .map(|(offset, cluster)| (offset, offset + cluster.len()))
            .find(|&(start, end)| contains(start, end))
    }

    fn edit(&mut self, start: usize, end: usize, inserted: &str) {
        let removed = self.text[start..end].to_owned();
        if removed == inserted {
            self.selection = Selection::caret(end);
            return;
        }
        let mut text = self.text.clone();
        text.replace_range(start..end, inserted);
        self.change(text, Selection::caret(start + inserted.len()));
    }

    /// Replacements that do not overlap, in text order, as one change: the
    /// new text is put together from left to right, and each end of the
    /// selection keeps its place.
    fn edit_all(&mut self, replacements: &[(Range<usize>, String)]) {
        let mut text = String::new();
        let mut copied = 0;
        for (range, inserted) in replacements {
            text.push_str(&self.text[copied..range.start]);
            text.push_str(inserted);
            copied = range.end;
        }
        text.push_str(&self.text[copied..]);
        let changes = |range: &Range<usize>, inserted: &str| self.text[range.clone()] != *inserted;
        let map = |offset: usize| {
            let mut mapped = offset;
            for (range, inserted) in replacements {
                if range.end <= offset {
                    mapped = mapped + inserted.len() - range.len();
                } else if range.start < offset && changes(range, inserted) {
                    mapped = mapped + inserted.len() - (offset - range.start);
                }
            }
            mapped
        };
        let selection = Selection::new(map(self.selection.anchor()), map(self.selection.head()));
        if replacements
            .iter()
            .any(|(range, inserted)| changes(range, inserted))
        {
            self.change(text, selection);
        }
    }

    fn change(&mut self, text: String, selection: Selection) {
        self.undo.push(ModelChange {
            text_before: std::mem::replace(&mut self.text, text.clone()),
            text_after: text,
            before: self.selection,
            after: selection,
        });
        self.selection = selection;
        self.revision += 1;
        self.redo.clear();
    }

    fn undo(&mut self) -> bool {
        let Some(change) = self.undo.pop() else {
            return false;
        };
        self.text.clone_from(&change.text_before);
        self.selection = change.before;
        self.revision += 1;
        self.redo.push(change);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(change) = self.redo.pop() else {
            return false;
        };
        self.text.clone_from(&change.text_after);
        self.selection = change.after;
        self.revision += 1;
        self.undo.push(change);
        true
    }

    /// The byte ranges of the lines without their breaks. Lines end at LF,
    /// CRLF or CR; a final break starts an empty last line.
    fn lines(&self) -> Vec<Range<usize>> {
        let bytes = self.text.as_bytes();
        let mut lines = Vec::new();
        let mut start = 0;
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\n' => {
                    lines.push(start..index);
                    start = index + 1;
                }
                b'\r' => {
                    lines.push(start..index);
                    if bytes.get(index + 1) == Some(&b'\n') {
                        index += 1;
                    }
                    start = index + 1;
                }
                _ => {}
            }
            index += 1;
        }
        lines.push(start..bytes.len());
        lines
    }

    fn move_head(&mut self, head: usize, extend: bool, collapse_to: usize) {
        self.selection = if extend {
            Selection::new(self.selection.anchor(), head)
        } else if self.selection.is_empty() {
            Selection::caret(head)
        } else {
            Selection::caret(collapse_to)
        };
    }
}

#[derive(Debug)]
enum Operation {
    Insert(String),
    Replace(usize, usize, String),
    ReplaceAll(Vec<(Range<usize>, String)>),
    DeleteBackward,
    DeleteForward,
    MoveLeft(bool),
    MoveRight(bool),
    Select(usize, usize),
    Undo,
    Redo,
}

fn operation(random: &mut Random, text: &str) -> Operation {
    match random.below(20) {
        0..=4 => Operation::Insert(random.text()),
        5 => {
            let first = random.char_boundary(text);
            let second = random.char_boundary(text);
            let (start, end) = (first.min(second), first.max(second));
            let text = match random.below(4) {
                0 => String::new(),
                // The same text again: the text stays as it was.
                1 => text[start..end].to_owned(),
                _ => random.text(),
            };
            Operation::Replace(start, end, text)
        }
        6 => {
            let mut ends: Vec<usize> = (0..2 * (1 + random.below(4)))
                .map(|_| random.char_boundary(text))
                .collect();
            ends.sort_unstable();
            let replacements = ends.as_chunks::<2>().0.iter().map(|ends| {
                let range = ends[0]..ends[1];
                let inserted = match random.below(4) {
                    0 => String::new(),
                    1 => text[range.clone()].to_owned(),
                    _ => random.text(),
                };
                (range, inserted)
            });
            Operation::ReplaceAll(replacements.collect())
        }
        7 => Operation::DeleteBackward,
        8 => Operation::DeleteForward,
        9 | 10 => Operation::MoveLeft(random.below(2) == 0),
        11 | 12 => Operation::MoveRight(random.below(2) == 0),
        13 | 14 => Operation::Select(random.char_boundary(text), random.char_boundary(text)),
        15..=17 => Operation::Undo,
        _ => Operation::Redo,
    }
}

fn run<S: TextStorage>(
    operation: &Operation,
    buffer: &mut TextBuffer<S>,
    model: &mut Model,
    context: &str,
) {
    match operation {
        Operation::Insert(text) => {
            buffer.insert(text);
            let range = model.selection.range();
            model.edit(range.start, range.end, text);
        }
        Operation::Replace(start, end, text) => {
            buffer
                .replace(*start..*end, text)
                .unwrap_or_else(|error| panic!("{context}: replace {start}..{end}: {error}"));
            model.edit(*start, *end, text);
        }
        Operation::ReplaceAll(replacements) => {
            // From the last to the first, so the ranges stay right.
            buffer
                .replace_all(replacements.iter().rev().cloned())
                .unwrap_or_else(|error| panic!("{context}: replace {replacements:?}: {error}"));
            model.edit_all(replacements);
        }
        Operation::DeleteBackward => {
            buffer.delete_backward();
            let selection = model.selection;
            if selection.is_empty() {
                // The cluster that ends at the caret or contains it.
                let head = selection.head();
                if let Some((start, end)) = model.cluster(|start, end| start < head && head <= end)
                {
                    model.edit(start, end, "");
                }
            } else {
                model.edit(selection.start(), selection.end(), "");
            }
        }
        Operation::DeleteForward => {
            buffer.delete_forward();
            let selection = model.selection;
            if selection.is_empty() {
                // The cluster that starts at the caret or contains it.
                let head = selection.head();
                if let Some((start, end)) = model.cluster(|start, end| start <= head && head < end)
                {
                    model.edit(start, end, "");
                }
            } else {
                model.edit(selection.start(), selection.end(), "");
            }
        }
        Operation::MoveLeft(extend) => {
            buffer.move_left(*extend);
            let head = model.previous_boundary(model.selection.head());
            model.move_head(head, *extend, model.selection.start());
        }
        Operation::MoveRight(extend) => {
            buffer.move_right(*extend);
            let head = model.next_boundary(model.selection.head());
            model.move_head(head, *extend, model.selection.end());
        }
        Operation::Select(anchor, head) => {
            buffer
                .set_selection(Selection::new(*anchor, *head))
                .unwrap_or_else(|error| panic!("{context}: select {anchor}..{head}: {error}"));
            model.selection = Selection::new(*anchor, *head);
        }
        Operation::Undo => assert_eq!(buffer.undo(), model.undo(), "{context}: undo result"),
        Operation::Redo => assert_eq!(buffer.redo(), model.redo(), "{context}: redo result"),
    }
}

fn assert_same<S: TextStorage>(buffer: &TextBuffer<S>, model: &Model, context: &str) {
    assert_eq!(buffer.text(), model.text, "text after {context}");
    let lines = model.lines();
    assert_eq!(buffer.line_count(), lines.len(), "lines after {context}");
    for (line, range) in lines.iter().enumerate() {
        assert_eq!(
            buffer.line_range(line).as_ref(),
            Some(range),
            "line {line} after {context}"
        );
        for offset in [range.start, range.end] {
            assert_eq!(
                buffer.line_of(offset),
                Ok(line),
                "line of {offset} after {context}"
            );
        }
    }
    for offset in [model.selection.anchor(), model.selection.head()] {
        let utf16 = model.text[..offset].encode_utf16().count();
        assert_eq!(
            buffer.offset_to_utf16(offset),
            Ok(utf16),
            "UTF-16 offset of {offset} after {context}"
        );
        assert_eq!(
            buffer.utf16_to_offset(utf16),
            offset,
            "offset of UTF-16 {utf16} after {context}"
        );
    }
    assert_eq!(
        buffer.len_utf16(),
        model.text.encode_utf16().count(),
        "UTF-16 length after {context}"
    );
    assert_eq!(buffer.len(), model.text.len(), "length after {context}");
    assert_eq!(
        buffer.selection(),
        model.selection,
        "selection after {context}"
    );
    assert_eq!(
        buffer.revision(),
        model.revision,
        "revision after {context}"
    );
    assert_eq!(
        buffer.can_undo(),
        !model.undo.is_empty(),
        "can_undo after {context}"
    );
    assert_eq!(
        buffer.can_redo(),
        !model.redo.is_empty(),
        "can_redo after {context}"
    );
}

#[test]
fn rope_storage_matches_the_string_model() {
    random_edits_match_the_string_model::<RopeStorage>();
}

#[test]
fn chunked_storage_matches_the_string_model() {
    // Tiny chunks put clusters, CRLF and edits across chunk edges; the
    // default size checks the normal case.
    random_edits_match_the_string_model::<ChunkedStorage<4>>();
    random_edits_match_the_string_model::<ChunkedStorage<64>>();
    random_edits_match_the_string_model::<ChunkedStorage>();
}

fn random_edits_match_the_string_model<S: TextStorage>() {
    for seed in 0..SEEDS {
        let mut random = Random(seed);
        let mut buffer = TextBuffer::<S>::new();
        let mut model = Model::default();
        for step in 0..OPERATIONS {
            let operation = operation(&mut random, &model.text);
            let context = format!("seed {seed}, step {step}: {operation:?}");
            run(&operation, &mut buffer, &mut model, &context);
            assert_same(&buffer, &model, &context);
        }

        // The whole history replays both ways. Redo entries left from undo
        // steps near the end stay below the replayed ones, as in the model.
        let final_text = model.text.clone();
        let mut undone = 0;
        while buffer.undo() {
            assert!(model.undo(), "seed {seed}: the kernel has more undo steps");
            undone += 1;
        }
        assert!(!model.undo(), "seed {seed}: the model has more undo steps");
        assert_same(&buffer, &model, &format!("seed {seed}: full undo"));
        assert_eq!(
            buffer.text(),
            "",
            "seed {seed}: full undo restores the start"
        );
        for _ in 0..undone {
            assert!(buffer.redo());
            assert!(model.redo());
        }
        assert_same(&buffer, &model, &format!("seed {seed}: full redo"));
        assert_eq!(
            buffer.text(),
            final_text,
            "seed {seed}: full redo restores the end"
        );
    }
}
