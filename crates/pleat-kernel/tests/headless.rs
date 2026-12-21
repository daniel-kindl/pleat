//! Headless editing without a UI (spec AC-005): character, word, line and
//! page movement, copy, cut and paste through an in-memory clipboard, and
//! byte-exact open and save.

use std::path::PathBuf;

use pleat_kernel::{Buffer, MemoryClipboard, Selection};

fn buffer_at(text: &str, caret: usize) -> Buffer {
    let mut buffer = Buffer::from_text(text);
    buffer
        .set_selection(Selection::caret(caret))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
}

fn head(buffer: &Buffer) -> usize {
    buffer.selection().head()
}

#[test]
fn character_movement_stops_inside_a_cluster_and_grapheme_movement_does_not() {
    // `e` with a combining acute accent, then `x`.
    let mut by_char = buffer_at("e\u{301}x", 0);
    by_char.move_char_right(false);
    assert_eq!(head(&by_char), 1, "between e and its accent");
    by_char.move_char_right(false);
    assert_eq!(head(&by_char), 3);
    by_char.move_char_left(false);
    assert_eq!(head(&by_char), 1);

    let mut by_grapheme = buffer_at("e\u{301}x", 0);
    by_grapheme.move_right(false);
    assert_eq!(head(&by_grapheme), 3, "over the whole cluster");

    // A four-byte character is one step.
    let mut emoji = buffer_at("\u{1F469}x", 0);
    emoji.move_char_right(true);
    assert_eq!(emoji.selection(), Selection::new(0, 4));
    emoji.move_char_left(false);
    assert_eq!(emoji.selection(), Selection::caret(0));
}

#[test]
fn word_movement_goes_to_word_ends_then_over_line_breaks() {
    let text = "hello, world  foo\r\nbar";
    let mut buffer = buffer_at(text, 0);
    let mut rights = Vec::new();
    for _ in 0..5 {
        buffer.move_word_right(false);
        rights.push(head(&buffer));
    }
    // Ends of hello, world and foo; the next line's start; the end of bar.
    assert_eq!(rights, [5, 12, 17, 19, 22]);

    let mut lefts = Vec::new();
    for _ in 0..5 {
        buffer.move_word_left(false);
        lefts.push(head(&buffer));
    }
    // Start of bar; the previous line's end; starts of foo, world and hello.
    assert_eq!(lefts, [19, 17, 14, 7, 0]);
}

#[test]
fn word_movement_treats_arabic_and_hebrew_words_as_words() {
    let text = "abc \u{645}\u{631}\u{62D}\u{628}\u{627} \u{5E9}\u{5DC}\u{5D5}\u{5DD}";
    let arabic_end = 4 + 10;
    let mut buffer = buffer_at(text, 3);
    buffer.move_word_right(true);
    assert_eq!(buffer.selection(), Selection::new(3, arabic_end));
    buffer.move_word_right(false);
    assert_eq!(head(&buffer), text.len());
    buffer.move_word_left(false);
    assert_eq!(head(&buffer), arabic_end + 1);
}

#[test]
fn line_start_and_end_skip_the_line_break() {
    let mut buffer = buffer_at("ab\r\ncd\rxy", 5);
    buffer.move_line_end(false);
    assert_eq!(head(&buffer), 6, "before the CR");
    buffer.move_line_start(true);
    assert_eq!(buffer.selection(), Selection::new(6, 4));
    // A caret between CR and LF belongs to the first line.
    let mut inside = buffer_at("ab\r\ncd", 3);
    inside.move_line_end(false);
    assert_eq!(head(&inside), 2);
    inside.move_word_right(false);
    assert_eq!(head(&inside), 4, "from the line end to the next line");
}

#[test]
fn vertical_movement_keeps_the_column_through_short_lines() {
    let text = "abcdef\nab\n\u{1F469}\u{200D}\u{1F4BB}bcdef\nxyz";
    let mut buffer = buffer_at(text, 4);
    buffer.move_vertical(1, false);
    assert_eq!(head(&buffer), 9, "end of the short line");
    buffer.move_vertical(1, false);
    // Column 4 in clusters: the emoji is one cluster of 11 bytes.
    assert_eq!(head(&buffer), 10 + 11 + 3);
    buffer.move_vertical(-2, true);
    assert_eq!(buffer.selection(), Selection::new(24, 4));
    // Past the first line: the start of the text; past the last: the end.
    buffer.move_vertical(-1, false);
    assert_eq!(head(&buffer), 0);
    buffer.move_vertical(10, false);
    assert_eq!(head(&buffer), text.len());
}

#[test]
fn a_horizontal_move_resets_the_column() {
    let mut buffer = buffer_at("abcdef\nab\nabcdef", 5);
    buffer.move_vertical(1, false);
    assert_eq!(head(&buffer), 9);
    buffer.move_left(false);
    buffer.move_vertical(1, false);
    // The column is now 1, from the new caret, not 5.
    assert_eq!(head(&buffer), 11);
}

#[test]
fn a_page_moves_by_the_given_rows() {
    let text = "line 0\n".repeat(10);
    let mut buffer = buffer_at(&text, 2);
    buffer.move_vertical(4, false);
    assert_eq!(buffer.line_of(head(&buffer)), Ok(4));
    assert_eq!(head(&buffer), 4 * 7 + 2);
    buffer.move_vertical(-4, false);
    assert_eq!(head(&buffer), 2);
}

#[test]
fn copy_cut_and_paste_go_through_the_clipboard_port() {
    let mut clipboard = MemoryClipboard::new();
    let mut buffer = Buffer::from_text("hello world");
    assert!(
        !buffer.copy(&mut clipboard),
        "an empty selection copies nothing"
    );
    assert_eq!(clipboard.text(), None);

    buffer
        .set_selection(Selection::new(0, 5))
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(buffer.copy(&mut clipboard));
    assert_eq!(clipboard.text(), Some("hello"));
    assert_eq!(buffer.text(), "hello world", "copy leaves the text");

    assert!(buffer.cut(&mut clipboard));
    assert_eq!(buffer.text(), " world");
    assert_eq!(buffer.selection(), Selection::caret(0));

    buffer.move_line_end(false);
    assert!(buffer.paste(&mut clipboard));
    assert_eq!(buffer.text(), " worldhello");
    assert_eq!(buffer.selection(), Selection::caret(11));

    // Paste and cut are one undo step each.
    assert!(buffer.undo());
    assert_eq!(buffer.text(), " world");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "hello world");
    assert_eq!(buffer.selection(), Selection::new(0, 5));
    assert!(buffer.redo());
    assert_eq!(buffer.text(), " world");

    let mut empty = MemoryClipboard::new();
    assert!(!buffer.paste(&mut empty), "nothing to paste");
    assert_eq!(buffer.text(), " world");
}

fn temp_path(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pleat-kernel-headless");
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
    dir.join(name)
}

fn round_trip(name: &str, bytes: &[u8]) {
    let source = temp_path(name);
    let copy = temp_path(&format!("{name}.saved"));
    std::fs::write(&source, bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
    // Other bytes at the target first, so a save that writes nothing fails.
    std::fs::write(&copy, b"stale").unwrap_or_else(|error| panic!("{name}: {error}"));
    let buffer = Buffer::open(&source).unwrap_or_else(|error| panic!("open {name}: {error}"));
    assert_eq!(buffer.len(), bytes.len(), "{name}: length");
    buffer
        .save(&copy)
        .unwrap_or_else(|error| panic!("save {name}: {error}"));
    let saved = std::fs::read(&copy).unwrap_or_else(|error| panic!("{name}: {error}"));
    assert!(saved == bytes, "{name}: the saved bytes differ");
}

#[test]
fn open_and_save_keep_every_byte() {
    round_trip("empty.txt", b"");
    round_trip("lf.txt", b"one\ntwo\n");
    round_trip("crlf.txt", b"one\r\ntwo\r\n");
    round_trip("cr.txt", b"one\rtwo");
    round_trip("mixed.txt", b"a\nb\r\nc\rd");
    round_trip("bom.txt", "\u{FEFF}text\n".as_bytes());
    round_trip(
        "unicode.txt",
        "e\u{301}x\n\u{1F469}\u{200D}\u{1F4BB}x\nabc \u{645}\u{631}\u{62D}\u{628}\u{627} def\n"
            .as_bytes(),
    );
    for spec in &pleat_fixtures::PROTOCOL_FIXTURES {
        let mut bytes = Vec::new();
        pleat_fixtures::write_fixture(spec, pleat_fixtures::DEFAULT_SEED, &mut bytes)
            .unwrap_or_else(|error| panic!("{}: {error}", spec.name));
        round_trip(spec.name, &bytes);
    }
}

#[test]
fn open_refuses_a_file_that_is_not_utf8() {
    let path = temp_path("latin1.txt");
    std::fs::write(&path, b"caf\xE9").unwrap_or_else(|error| panic!("{error}"));
    let kind = |path: &std::path::Path| Buffer::open(path).err().map(|error| error.kind());
    assert_eq!(kind(&path), Some(std::io::ErrorKind::InvalidData));
    assert_eq!(
        kind(&temp_path("missing.txt")),
        Some(std::io::ErrorKind::NotFound)
    );
}
