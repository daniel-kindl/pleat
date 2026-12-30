use super::{Buffer, EditError, RopeStorage, Selection, TextBuffer, TextStorage};

/// Moves right from offset 0 to the end and returns each caret offset.
fn carets_right(text: &str) -> Vec<usize> {
    let mut buffer = Buffer::from_text(text);
    let mut carets = vec![0];
    while buffer.selection().head() < buffer.len() {
        buffer.move_right(false);
        carets.push(buffer.selection().head());
    }
    carets
}

/// Moves left from the end to offset 0 and returns each caret offset.
fn carets_left(text: &str) -> Vec<usize> {
    let mut buffer = Buffer::from_text(text);
    let mut caret = Selection::caret(buffer.len());
    buffer
        .set_selection(caret)
        .unwrap_or_else(|error| panic!("{error}"));
    let mut carets = vec![caret.head()];
    while caret.head() > 0 {
        buffer.move_left(false);
        caret = buffer.selection();
        carets.push(caret.head());
    }
    carets
}

fn ok<T>(result: Result<T, EditError>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn caret_moves_over_whole_grapheme_clusters() {
    // e + combining acute, woman technologist (ZWJ sequence), flag of
    // Czechia (two regional indicators), CRLF, rainbow flag (variation
    // selector and ZWJ), Hangul syllable as jamo.
    let text = "e\u{301}\u{1F469}\u{200D}\u{1F4BB}\u{1F1E8}\u{1F1FF}\r\n\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}\u{1100}\u{1161}x";
    let mut expected = vec![0];
    for cluster in [
        "e\u{301}",
        "\u{1F469}\u{200D}\u{1F4BB}",
        "\u{1F1E8}\u{1F1FF}",
        "\r\n",
        "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
        "\u{1100}\u{1161}",
        "x",
    ] {
        let last = *expected.last().unwrap_or(&0);
        expected.push(last + cluster.len());
    }
    assert_eq!(carets_right(text), expected);
    expected.reverse();
    assert_eq!(carets_left(text), expected);
}

#[test]
fn grapheme_movement_crosses_rope_chunks() {
    // Test builds use tiny rope chunks, so in a long text many clusters
    // straddle a chunk boundary.
    let unit = "ab\u{1F469}\u{200D}\u{1F4BB}c\u{301}\u{1F1E8}\u{1F1FF}\r\n";
    let text = unit.repeat(200);
    let carets = carets_right(&text);
    assert_eq!(carets.len(), 200 * 6 + 1);
    let mut reversed = carets_left(&text);
    reversed.reverse();
    assert_eq!(carets, reversed);
    // Every caret is a cluster boundary of the plain string.
    let expected: Vec<usize> =
        unicode_segmentation::UnicodeSegmentation::grapheme_indices(text.as_str(), true)
            .map(|(offset, _)| offset)
            .chain([text.len()])
            .collect();
    assert_eq!(carets, expected);
}

#[test]
fn backspace_and_delete_remove_one_cluster() {
    let mut buffer = Buffer::from_text("a\u{1F1E8}\u{1F1FF}e\u{301}b");
    ok(buffer.set_selection(Selection::caret(1 + 8)));
    buffer.delete_backward();
    assert_eq!(buffer.text(), "ae\u{301}b");
    assert_eq!(buffer.selection(), Selection::caret(1));
    buffer.delete_forward();
    assert_eq!(buffer.text(), "ab");
    assert_eq!(buffer.selection(), Selection::caret(1));
}

#[test]
fn backspace_at_start_and_delete_at_end_change_nothing() {
    let mut buffer = Buffer::from_text("ab");
    buffer.delete_backward();
    ok(buffer.set_selection(Selection::caret(2)));
    buffer.delete_forward();
    assert_eq!(buffer.text(), "ab");
    assert_eq!(buffer.revision(), 0);
    assert!(!buffer.can_undo());
}

#[test]
fn typing_replaces_the_selection() {
    let mut buffer = Buffer::from_text("hello world");
    ok(buffer.set_selection(Selection::new(11, 6)));
    buffer.insert("there");
    assert_eq!(buffer.text(), "hello there");
    assert_eq!(buffer.selection(), Selection::caret(11));
    buffer.insert("!");
    assert_eq!(buffer.text(), "hello there!");
}

#[test]
fn delete_removes_a_selection_in_either_direction() {
    let mut buffer = Buffer::from_text("abcdef");
    ok(buffer.set_selection(Selection::new(4, 1)));
    buffer.delete_forward();
    assert_eq!(buffer.text(), "aef");
    assert_eq!(buffer.selection(), Selection::caret(1));
    ok(buffer.set_selection(Selection::new(1, 3)));
    buffer.delete_backward();
    assert_eq!(buffer.text(), "a");
}

#[test]
fn replace_sets_the_caret_after_the_new_text() {
    let mut buffer = Buffer::from_text("one two three");
    ok(buffer.replace(4..7, "2"));
    assert_eq!(buffer.text(), "one 2 three");
    assert_eq!(buffer.selection(), Selection::caret(5));
}

#[test]
fn shift_movement_extends_and_plain_movement_collapses() {
    let mut buffer = Buffer::from_text("abcd");
    ok(buffer.set_selection(Selection::caret(1)));
    buffer.move_right(true);
    buffer.move_right(true);
    assert_eq!(buffer.selection(), Selection::new(1, 3));
    buffer.move_left(true);
    assert_eq!(buffer.selection(), Selection::new(1, 2));
    buffer.move_left(true);
    buffer.move_left(true);
    assert_eq!(buffer.selection(), Selection::new(1, 0));
    buffer.move_right(false);
    assert_eq!(buffer.selection(), Selection::caret(1));
    ok(buffer.set_selection(Selection::new(3, 1)));
    buffer.move_left(false);
    assert_eq!(buffer.selection(), Selection::caret(1));
    ok(buffer.set_selection(Selection::new(1, 3)));
    buffer.move_left(false);
    assert_eq!(buffer.selection(), Selection::caret(1));
    ok(buffer.set_selection(Selection::new(3, 1)));
    buffer.move_right(false);
    assert_eq!(buffer.selection(), Selection::caret(3));
}

#[test]
fn movement_stops_at_the_ends() {
    let mut buffer = Buffer::from_text("a");
    buffer.move_left(false);
    assert_eq!(buffer.selection(), Selection::caret(0));
    buffer.move_right(false);
    buffer.move_right(false);
    assert_eq!(buffer.selection(), Selection::caret(1));
    let mut empty = Buffer::new();
    empty.move_left(true);
    empty.move_right(true);
    assert_eq!(empty.selection(), Selection::caret(0));
}

#[test]
fn caret_inside_a_cluster_moves_to_the_cluster_edges() {
    // The caret may be set between e and the combining accent.
    let mut buffer = Buffer::from_text("e\u{301}x");
    ok(buffer.set_selection(Selection::caret(1)));
    buffer.move_right(false);
    assert_eq!(buffer.selection(), Selection::caret(3));
    ok(buffer.set_selection(Selection::caret(1)));
    buffer.move_left(false);
    assert_eq!(buffer.selection(), Selection::caret(0));
}

#[test]
fn undo_and_redo_restore_text_and_selection() {
    let mut buffer = Buffer::from_text("abc");
    ok(buffer.set_selection(Selection::new(1, 3)));
    buffer.insert("XY");
    assert_eq!(buffer.text(), "aXY");
    buffer.move_left(false);
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "abc");
    assert_eq!(buffer.selection(), Selection::new(1, 3));
    assert!(buffer.redo());
    assert_eq!(buffer.text(), "aXY");
    assert_eq!(buffer.selection(), Selection::caret(3));
    assert!(!buffer.redo());
}

#[test]
fn full_undo_restores_the_original_and_full_redo_the_final_text() {
    let mut buffer = Buffer::from_text("start");
    ok(buffer.set_selection(Selection::caret(5)));
    for word in [" one", " two", " three"] {
        buffer.insert(word);
    }
    buffer.delete_backward();
    ok(buffer.replace(0..5, "begin"));
    let final_text = buffer.text();
    while buffer.undo() {}
    assert_eq!(buffer.text(), "start");
    assert_eq!(buffer.selection(), Selection::caret(5));
    while buffer.redo() {}
    assert_eq!(buffer.text(), final_text);
}

#[test]
fn a_new_edit_after_undo_clears_redo() {
    let mut buffer = Buffer::new();
    buffer.insert("a");
    buffer.insert("b");
    assert!(buffer.undo());
    assert!(buffer.can_redo());
    buffer.insert("c");
    assert!(!buffer.can_redo());
    assert!(!buffer.redo());
    assert_eq!(buffer.text(), "ac");
}

#[test]
fn undo_and_redo_with_no_history_change_nothing() {
    let mut buffer = Buffer::from_text("x");
    assert!(!buffer.undo());
    assert!(!buffer.redo());
    assert_eq!(buffer.revision(), 0);
    assert_eq!(buffer.text(), "x");
}

#[test]
fn revision_rises_with_every_text_change_and_never_falls() {
    let mut buffer = Buffer::from_text("ab");
    assert_eq!(buffer.revision(), 0);
    buffer.insert("x");
    assert_eq!(buffer.revision(), 1);
    buffer.move_right(true);
    ok(buffer.set_selection(Selection::caret(0)));
    assert_eq!(buffer.revision(), 1, "moving the caret keeps the revision");
    buffer.insert("");
    assert_eq!(
        buffer.revision(),
        1,
        "an edit that changes nothing keeps it"
    );
    assert!(buffer.undo());
    assert_eq!(buffer.revision(), 2, "undo is a new revision");
    assert!(buffer.redo());
    assert_eq!(buffer.revision(), 3, "redo is a new revision");
    ok(buffer.replace(0..1, "y"));
    assert_eq!(buffer.revision(), 4);
}

#[test]
fn bad_offsets_are_rejected_and_change_nothing() {
    // "é" is two bytes, so offset 1 is inside it.
    let mut buffer = Buffer::from_text("\u{E9}a");
    ok(buffer.set_selection(Selection::caret(2)));
    assert_eq!(
        buffer.set_selection(Selection::new(0, 1)),
        Err(EditError::NotCharBoundary { offset: 1 })
    );
    assert_eq!(
        buffer.set_selection(Selection::caret(4)),
        Err(EditError::OutOfBounds { offset: 4, len: 3 })
    );
    assert_eq!(
        buffer.replace(1..3, "x"),
        Err(EditError::NotCharBoundary { offset: 1 })
    );
    assert_eq!(
        buffer.replace(0..9, "x"),
        Err(EditError::OutOfBounds { offset: 9, len: 3 })
    );
    #[expect(
        clippy::reversed_empty_ranges,
        reason = "the test passes an inverted range on purpose"
    )]
    let inverted = buffer.replace(3..2, "x");
    assert_eq!(inverted, Err(EditError::InvertedRange { start: 3, end: 2 }));
    assert_eq!(
        buffer.slice(0..1),
        Err(EditError::NotCharBoundary { offset: 1 })
    );
    assert_eq!(buffer.text(), "\u{E9}a");
    assert_eq!(buffer.selection(), Selection::caret(2));
    assert_eq!(buffer.revision(), 0);
    assert!(!buffer.can_undo());
}

#[test]
fn slice_returns_the_text_in_a_range() {
    let buffer = Buffer::from_text("hello world");
    assert_eq!(ok(buffer.slice(6..11)), "world");
    assert_eq!(ok(buffer.slice(3..3)), "");
}

#[test]
fn selection_reports_its_range_in_either_direction() {
    let backward = Selection::new(5, 2);
    assert_eq!((backward.start(), backward.end()), (2, 5));
    assert_eq!(backward.range(), 2..5);
    assert!(!backward.is_empty());
    assert_eq!(Selection::new(2, 5).range(), 2..5);
    assert!(Selection::caret(3).is_empty());
}

#[test]
fn line_endings_are_stored_unchanged() {
    let text = "a\r\nb\rc\nd";
    let mut buffer = Buffer::from_text(text);
    assert_eq!(buffer.text(), text);
    ok(buffer.set_selection(Selection::caret(3)));
    buffer.delete_backward();
    assert_eq!(
        buffer.text(),
        "ab\rc\nd",
        "backspace removes CRLF as one cluster"
    );
}

#[test]
fn deletion_from_inside_a_cluster_removes_the_whole_cluster() {
    // The caret sits between e and its combining accent.
    let mut buffer = Buffer::from_text("ae\u{301}b");
    ok(buffer.set_selection(Selection::caret(2)));
    buffer.delete_backward();
    assert_eq!(buffer.text(), "ab");
    assert_eq!(buffer.selection(), Selection::caret(1));

    let mut buffer = Buffer::from_text("ae\u{301}b");
    ok(buffer.set_selection(Selection::caret(2)));
    buffer.delete_forward();
    assert_eq!(buffer.text(), "ab");
    assert_eq!(buffer.selection(), Selection::caret(1));
}

#[test]
fn deletion_at_the_ends_of_a_single_cluster_text_changes_nothing() {
    let mut buffer = Buffer::from_text("e\u{301}");
    buffer.delete_backward();
    ok(buffer.set_selection(Selection::caret(3)));
    buffer.delete_forward();
    assert_eq!(buffer.text(), "e\u{301}");
    assert_eq!(buffer.revision(), 0);
}

#[test]
fn an_edit_that_keeps_the_text_records_nothing_but_moves_the_caret() {
    let mut buffer = Buffer::from_text("abc");
    buffer.insert("x");
    assert!(buffer.undo());
    let revision = buffer.revision();
    ok(buffer.replace(0..1, "a"));
    assert_eq!(buffer.text(), "abc");
    assert_eq!(buffer.revision(), revision);
    assert!(buffer.can_redo(), "the redo history stays");
    assert!(!buffer.can_undo());
    assert_eq!(buffer.selection(), Selection::caret(1));

    ok(buffer.set_selection(Selection::new(1, 3)));
    buffer.insert("bc");
    assert_eq!(buffer.revision(), revision);
    assert_eq!(buffer.selection(), Selection::caret(3));
    assert!(buffer.can_redo());
}

#[test]
fn lines_split_at_lf_crlf_and_cr() {
    let buffer = Buffer::from_text("ab\ncd\r\nef\rgh");
    assert_eq!(buffer.line_count(), 4);
    assert_eq!(buffer.line_range(0), Some(0..2));
    assert_eq!(buffer.line_range(1), Some(3..5));
    assert_eq!(buffer.line_range(2), Some(7..9));
    assert_eq!(buffer.line_range(3), Some(10..12));
    assert_eq!(buffer.line_range(4), None);
}

#[test]
fn a_final_line_break_starts_an_empty_last_line() {
    let buffer = Buffer::from_text("ab\r\n");
    assert_eq!(buffer.line_count(), 2);
    assert_eq!(buffer.line_range(0), Some(0..2));
    assert_eq!(buffer.line_range(1), Some(4..4));
    let empty = Buffer::new();
    assert_eq!(empty.line_count(), 1);
    assert_eq!(empty.line_range(0), Some(0..0));
}

#[test]
fn line_of_finds_the_line_that_holds_an_offset() {
    let buffer = Buffer::from_text("ab\r\ncd\n");
    let lines: Vec<usize> = (0..=buffer.len())
        .map(|offset| ok(buffer.line_of(offset)))
        .collect();
    // The line break belongs to the line it ends.
    assert_eq!(lines, [0, 0, 0, 0, 1, 1, 1, 2]);
    assert_eq!(
        buffer.line_of(8),
        Err(EditError::OutOfBounds { offset: 8, len: 7 })
    );
}

#[test]
fn utf16_offsets_convert_both_ways() {
    // e + combining acute (3 bytes, 2 units), a CJK character (3 bytes,
    // 1 unit), an emoji outside the BMP (4 bytes, 2 units).
    let buffer = Buffer::from_text("e\u{301}\u{6F22}\u{1F600}z");
    let pairs = [(0, 0), (1, 1), (3, 2), (6, 3), (10, 5), (11, 6)];
    for (offset, utf16) in pairs {
        assert_eq!(ok(buffer.offset_to_utf16(offset)), utf16);
        assert_eq!(buffer.utf16_to_offset(utf16), offset);
    }
    assert_eq!(
        buffer.offset_to_utf16(7),
        Err(EditError::NotCharBoundary { offset: 7 })
    );
}

#[test]
fn utf16_to_offset_clamps_and_rounds_down_inside_a_pair() {
    let buffer = Buffer::from_text("a\u{1F600}");
    // Unit 2 is the low surrogate: the offset of the emoji's start.
    assert_eq!(buffer.utf16_to_offset(2), 1);
    assert_eq!(buffer.utf16_to_offset(99), buffer.len());
    assert_eq!(buffer.len_utf16(), 3);
}

#[test]
fn several_replacements_are_one_change() {
    let mut buffer = Buffer::from_text("one two three");
    ok(buffer.set_selection(Selection::new(4, 7)));
    ok(buffer.replace_all([
        (8..13, "3".to_owned()),
        (4..7, "2".to_owned()),
        (0..3, "first".to_owned()),
        // In the text after the ones above.
        (5..6, "-".to_owned()),
    ]));
    assert_eq!(buffer.text(), "first-2 3");
    assert_eq!(buffer.revision(), 1);
    assert_eq!(buffer.selection(), Selection::new(6, 7));
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "one two three");
    assert_eq!(buffer.selection(), Selection::new(4, 7));
    assert_eq!(buffer.revision(), 2);
    assert!(!buffer.can_undo());
    assert!(buffer.redo());
    assert_eq!(buffer.text(), "first-2 3");
    assert_eq!(buffer.selection(), Selection::new(6, 7));
}

#[test]
fn one_bad_range_changes_nothing() {
    let mut buffer = Buffer::from_text("a\u{e9}b");
    ok(buffer.set_selection(Selection::new(1, 3)));
    for (range, error) in [
        (5..5, EditError::OutOfBounds { offset: 5, len: 4 }),
        (2..3, EditError::NotCharBoundary { offset: 2 }),
    ] {
        let result = buffer.replace_all([(3..4, "x".to_owned()), (range, String::new())]);
        assert_eq!(result, Err(error));
        assert_eq!(buffer.text(), "a\u{e9}b");
        assert_eq!(buffer.selection(), Selection::new(1, 3));
        assert_eq!(buffer.revision(), 0);
        assert!(!buffer.can_undo());
    }
}

#[test]
fn replacements_that_keep_the_text_record_nothing() {
    let mut buffer = Buffer::from_text("abc");
    buffer.insert("x");
    assert!(buffer.undo());
    let revision = buffer.revision();
    ok(buffer.set_selection(Selection::new(1, 2)));
    ok(buffer.replace_all([(0..3, "abc".to_owned()), (1..1, String::new())]));
    ok(buffer.replace_all([]));
    assert_eq!(buffer.revision(), revision);
    assert_eq!(buffer.selection(), Selection::new(1, 2));
    assert!(buffer.can_redo());
}

#[test]
fn each_replacement_counts_against_the_undo_budget() {
    let mut buffer = Buffer::from_text("abcd");
    ok(buffer.replace_all([(3..4, "xy".to_owned()), (0..1, String::new())]));
    assert_eq!(
        buffer.history_bytes(),
        2 * crate::UNDO_TRANSACTION_OVERHEAD + 3 + 1
    );
    buffer.set_undo_budget(buffer.history_bytes() - 1);
    assert!(!buffer.can_undo());
    assert_eq!(buffer.text(), "bcxy");
}

#[test]
fn the_first_change_is_known_once() {
    let mut buffer = Buffer::from_text("abcdef");
    assert_eq!(buffer.take_first_change(), Some(0));
    assert_eq!(buffer.take_first_change(), None);
    ok(buffer.replace(4..5, "xy"));
    ok(buffer.replace(3..3, "z"));
    ok(buffer.replace(6..6, "z"));
    assert_eq!(buffer.take_first_change(), Some(3));
    // Nothing changes with these.
    ok(buffer.replace(1..2, "b"));
    ok(buffer.set_selection(Selection::caret(1)));
    assert_eq!(buffer.take_first_change(), None);
    // From the last to the first, and the other way.
    ok(buffer.replace_all([(5..6, String::new()), (2..3, "cc".to_owned())]));
    assert_eq!(buffer.take_first_change(), Some(2));
    assert!(buffer.undo());
    assert_eq!(buffer.take_first_change(), Some(2));
    assert!(buffer.redo());
    assert_eq!(buffer.take_first_change(), Some(2));
    ok(buffer.replace_all([(1..1, "q".to_owned()), (4..5, String::new())]));
    assert_eq!(buffer.take_first_change(), Some(1));
}

/// The changes applied to the lengths of the pieces give the same text.
#[test]
fn each_change_is_known_once() {
    let change = |start, removed, inserted| crate::TextChange {
        start,
        removed,
        inserted,
    };
    let mut buffer = Buffer::from_text("abcdef");
    ok(buffer.replace(0..1, "A"));
    // Nobody had asked before.
    assert_eq!(buffer.take_changes(), None);
    assert_eq!(buffer.take_changes(), Some(Vec::new()));
    ok(buffer.replace(4..5, "xy"));
    ok(buffer.replace(1..2, "b"));
    let typed = [change(4, 1, 2)];
    assert_eq!(buffer.take_changes().as_deref(), Some(&typed[..]));
    ok(buffer.replace_all([(5..6, String::new()), (2..3, "cc".to_owned())]));
    let both = [change(5, 1, 0), change(2, 1, 2)];
    assert_eq!(buffer.take_changes().as_deref(), Some(&both[..]));
    assert!(buffer.undo());
    let back = [change(2, 2, 1), change(5, 0, 1)];
    assert_eq!(buffer.take_changes().as_deref(), Some(&back[..]));
    assert!(buffer.redo());
    assert_eq!(buffer.take_changes().as_deref(), Some(&both[..]));

    for _ in 0..crate::MAX_CHANGES {
        ok(buffer.replace(0..0, "a"));
    }
    let kept = buffer.take_changes().map(|changes| changes.len());
    assert_eq!(kept, Some(crate::MAX_CHANGES));
    for _ in 0..=crate::MAX_CHANGES {
        ok(buffer.replace(0..0, "a"));
    }
    assert_eq!(buffer.take_changes(), None);
}

/// A rope that refuses a line past the last one, as the contract of
/// [`TextStorage::line_to_byte`] allows a backend to do.
#[derive(Clone, Debug, Default)]
struct Strict(RopeStorage);

impl TextStorage for Strict {
    fn from_text(text: &str) -> Self {
        Self(RopeStorage::from_text(text))
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.0.is_char_boundary(offset)
    }

    fn byte(&self, offset: usize) -> u8 {
        self.0.byte(offset)
    }

    fn slice(&self, range: std::ops::Range<usize>) -> String {
        self.0.slice(range)
    }

    fn write_to(&self, out: &mut String) {
        self.0.write_to(out);
    }

    fn splice(&mut self, range: std::ops::Range<usize>, text: &str) {
        self.0.splice(range, text);
    }

    fn len_lines(&self) -> usize {
        self.0.len_lines()
    }

    fn line_to_byte(&self, line: usize) -> usize {
        assert!(line < self.len_lines(), "there is no line {line}");
        self.0.line_to_byte(line)
    }

    fn byte_to_line(&self, offset: usize) -> usize {
        self.0.byte_to_line(offset)
    }

    fn len_utf16(&self) -> usize {
        self.0.len_utf16()
    }

    fn byte_to_utf16(&self, offset: usize) -> usize {
        self.0.byte_to_utf16(offset)
    }

    fn utf16_to_byte(&self, utf16: usize) -> usize {
        self.0.utf16_to_byte(utf16)
    }

    fn chunk_at(&self, offset: usize) -> (&str, usize) {
        self.0.chunk_at(offset)
    }
}

#[test]
fn the_last_line_is_read_without_asking_for_a_line_after_it() {
    let mut buffer = TextBuffer::<Strict>::from_text("ab\ncd");
    assert_eq!(buffer.line_range(1), Some(3..5));
    ok(buffer.set_selection(Selection::caret(5)));
    buffer.move_word_right(false);
    assert_eq!(buffer.selection(), Selection::caret(5));
}

#[test]
fn a_word_move_right_counts_its_column_from_the_line_start() {
    let mut buffer = Buffer::from_text("ab\ncd ef");
    ok(buffer.set_selection(Selection::caret(3)));
    buffer.move_word_right(false);
    assert_eq!(buffer.selection(), Selection::caret(5));
}

#[test]
fn a_vertical_move_keeps_the_column_of_a_later_line() {
    let mut buffer = Buffer::from_text("abc\ndefgh\nijklm");
    ok(buffer.set_selection(Selection::caret(6)));
    buffer.move_vertical(1, false);
    assert_eq!(buffer.selection(), Selection::caret(12));
}

#[test]
fn a_move_to_the_line_after_the_last_one_goes_to_the_end() {
    for text in ["ab\ncd", "ab\ncd\n"] {
        let mut buffer = Buffer::from_text(text);
        ok(buffer.set_selection(Selection::caret(1)));
        let lines = text.matches('\n').count() + 1;
        buffer.move_vertical(isize::try_from(lines).unwrap_or(0), false);
        assert_eq!(buffer.selection(), Selection::caret(text.len()), "{text:?}");
    }
}

#[test]
fn only_a_text_of_no_bytes_is_empty() {
    assert!(Buffer::new().is_empty());
    assert!(!Buffer::from_text("a").is_empty());
    assert!(RopeStorage::from_text("").is_empty());
    assert!(!RopeStorage::from_text("a").is_empty());
}

#[test]
fn a_refused_edit_says_what_is_wrong_with_it() {
    let messages = [
        EditError::OutOfBounds { offset: 8, len: 7 },
        EditError::NotCharBoundary { offset: 2 },
        EditError::InvertedRange { start: 4, end: 3 },
    ]
    .map(|error| error.to_string());
    assert_eq!(
        messages,
        [
            "offset 8 is past the end of the text (7 bytes)",
            "offset 2 is inside a character",
            "range 4..3 starts after it ends",
        ]
    );
}
