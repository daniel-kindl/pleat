use super::{
    Command, Edit, EditResult, Highlight, HighlightRequest, HighlightSpan, Items, Range, Record,
    Replacement, TextChunk, Transform,
};
use super::{edit_text_size, read_items, write_batch};
use crate::Status;

/// The document handle of the golden payloads.
const DOCUMENT: u64 = 0x0000_0001_0000_0002;

/// The bytes of a golden payload (section 14).
fn hex(text: &str) -> Vec<u8> {
    text.lines()
        .filter_map(|line| line.split('#').next())
        .flat_map(str::split_whitespace)
        .map(|byte| u8::from_str_radix(byte, 16).unwrap_or_else(|error| panic!("{error}")))
        .collect()
}

macro_rules! golden {
    ($name:literal) => {
        hex(include_str!(concat!(
            "../../../../docs/abi/golden/",
            $name,
            ".hex"
        )))
    };
}

fn status<T>(result: Result<T, crate::Refusal>) -> Option<Status> {
    result.err().map(|refusal| refusal.status())
}

/// `bytes` with `value` at `at`.
fn with(bytes: &[u8], at: usize, value: &[u8]) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    bytes[at..at + value.len()].copy_from_slice(value);
    bytes
}

#[test]
fn the_golden_records_read_back() {
    let range = Range {
        document: DOCUMENT,
        revision: 7,
        start: 4,
        end: 10,
    };
    assert_eq!(
        read_items(&golden!("range")),
        Ok(Items {
            items: vec![range],
            batch: false
        })
    );
    let edit = Edit {
        document: DOCUMENT,
        base_revision: 7,
        replacements: vec![
            Replacement {
                start: 4,
                end: 5,
                text: "H",
            },
            Replacement {
                start: 10,
                end: 10,
                text: "!",
            },
        ],
    };
    assert_eq!(Edit::read(&golden!("edit")), Ok(edit));
    let span = |start, end, style| HighlightSpan { start, end, style };
    let highlight = Highlight {
        document: DOCUMENT,
        revision: 7,
        spans: vec![span(0, 3, 0), span(4, 10, 1)],
    };
    assert_eq!(Highlight::read(&golden!("highlight")), Ok(highlight));
}

#[test]
fn the_written_records_are_the_golden_ones() {
    let hello = TextChunk {
        document: DOCUMENT,
        revision: 7,
        start: 4,
        length: 16,
        text: "h\u{e9}llo",
    };
    assert_eq!(hello.write(), golden!("text-chunk"));
    let say = TextChunk {
        start: 0,
        text: "say",
        ..hello
    };
    assert_eq!(
        write_batch(TextChunk::MAGIC, &[hello.write(), say.write()]),
        golden!("batch-text-chunks")
    );
    let result = EditResult {
        document: DOCUMENT,
        revision: 8,
    };
    assert_eq!(result.write(), golden!("edit-result"));
    let command = Command {
        document: DOCUMENT,
        revision: 7,
        anchor: 4,
        head: 10,
        command: "example.upper.run",
        arguments: r#"{"mode":"upper"}"#,
    };
    assert_eq!(command.write(), golden!("command"));
    let transform = Transform {
        document: DOCUMENT,
        revision: 7,
        start: 4,
        transform: "example.case.upper",
        text: "héllo",
    };
    assert_eq!(transform.write(), golden!("transform"));
    let request = HighlightRequest {
        document: DOCUMENT,
        revision: 7,
        start: 0,
        end: 15,
        highlighter: "example.syntax",
        language: "rust",
    };
    assert_eq!(request.write(), golden!("highlight-request"));
    // An empty span is (0, 0).
    let bare = Command {
        arguments: "",
        ..command
    };
    assert_eq!(bare.write()[56..64], [0; 8]);
}

#[test]
fn the_malformed_golden_records_are_refused() {
    let range = |bytes: &[u8]| status(read_items::<Range>(bytes));
    assert_eq!(range(&golden!("bad-magic")), Some(Status::BadMagic));
    assert_eq!(range(&golden!("bad-version")), Some(Status::BadVersion));
    assert_eq!(range(&golden!("bad-size")), Some(Status::BadSize));
    assert_eq!(
        range(&golden!("bad-batch-count")),
        Some(Status::LimitExceeded)
    );
    assert_eq!(
        status(Edit::read(&golden!("bad-edit-order"))),
        Some(Status::InvalidArgument)
    );
}

#[test]
fn a_range_that_breaks_a_rule_is_refused() {
    let range = golden!("range");
    let longer = [&with(&range, 8, &[56])[..], &[0; 8]].concat();
    for (bytes, expected) in [
        (Vec::new(), Status::BadSize),
        (range[..15].to_vec(), Status::BadSize),
        (golden!("edit"), Status::BadMagic),
        (with(&range, 6, &[1]), Status::InvalidArgument),
        (with(&range, 12, &[1]), Status::InvalidArgument),
        (with(&range, 8, &[47])[..47].to_vec(), Status::BadSize),
        (with(&range, 8, &[49]), Status::BadSize),
        (longer, Status::BadSize),
        // It starts after it ends.
        (with(&range, 32, &[11]), Status::InvalidArgument),
    ] {
        assert_eq!(status(Range::read(&bytes)), Some(expected), "{bytes:?}");
    }
}

#[test]
fn an_edit_that_breaks_a_rule_is_refused() {
    let edit = golden!("edit");
    for (bytes, expected) in [
        // The count: over the limit, past the record, none.
        (with(&edit, 32, &[1, 16]), Status::LimitExceeded),
        (with(&edit, 32, &[3]), Status::BadLength),
        (with(&edit, 32, &[0]), Status::InvalidArgument),
        (with(&edit, 36, &[1]), Status::InvalidArgument),
        // The base revision is never 0.
        (with(&edit, 24, &[0]), Status::InvalidArgument),
        // Spans: inside the entries, past the end, empty but not (0, 0),
        // an overflowing end.
        (with(&edit, 56, &[87]), Status::BadLength),
        (with(&edit, 80, &[90]), Status::BadLength),
        (with(&edit, 84, &[0]), Status::BadLength),
        (with(&edit, 80, &[255; 8]), Status::BadLength),
        (with(&edit, 89, &[0xff]), Status::InvalidUtf8),
        // A bad span is reported before bad text in an earlier entry.
        (with(&with(&edit, 88, &[0xff]), 84, &[2]), Status::BadLength),
        // The first entry starts after it ends.
        (with(&edit, 40, &[6]), Status::InvalidArgument),
    ] {
        assert_eq!(status(Edit::read(&bytes)), Some(expected), "{bytes:?}");
    }
    // An empty replacement text deletes.
    let deletion = with(&edit, 80, &[0; 8]);
    let deletion = Edit::read(&deletion).map(|edit| edit.replacements[1].text);
    assert_eq!(deletion, Ok(""));
}

#[test]
fn a_highlight_that_breaks_a_rule_is_refused() {
    let highlight = golden!("highlight");
    let size = |bytes: &[u8]| with(bytes, 8, &[u8::try_from(bytes.len()).unwrap_or(0)]);
    for (bytes, expected) in [
        (Vec::new(), Status::BadSize),
        (golden!("edit"), Status::BadMagic),
        (size(&highlight[..39]), Status::BadSize),
        (with(&highlight, 8, &[87]), Status::BadSize),
        // The spans do not fill the record: too many, too few, a part of
        // one, more bytes, and a count whose size overflows.
        (with(&highlight, 32, &[3]), Status::BadLength),
        (with(&highlight, 32, &[1]), Status::BadLength),
        (with(&highlight, 32, &[0]), Status::BadLength),
        (size(&highlight[..87]), Status::BadLength),
        (size(&[&highlight[..], &[0; 8]].concat()), Status::BadLength),
        (with(&highlight, 32, &[255; 4]), Status::BadLength),
        (with(&highlight, 36, &[1]), Status::InvalidArgument),
        (with(&highlight, 60, &[1]), Status::InvalidArgument),
        (with(&highlight, 84, &[1]), Status::InvalidArgument),
        // The revision is never 0.
        (with(&highlight, 24, &[0]), Status::InvalidArgument),
        // Empty, backwards, and before the end of the one before it.
        (with(&highlight, 48, &[0]), Status::InvalidArgument),
        (with(&highlight, 72, &[3]), Status::InvalidArgument),
        (with(&highlight, 64, &[2]), Status::InvalidArgument),
    ] {
        assert_eq!(status(Highlight::read(&bytes)), Some(expected), "{bytes:?}");
    }
    // Two may touch, and there may be none.
    let spans = |bytes: &[u8]| Highlight::read(bytes).map(|highlight| highlight.spans.len());
    assert_eq!(spans(&with(&highlight, 64, &[3])), Ok(2));
    assert_eq!(spans(&size(&with(&highlight[..40], 32, &[0]))), Ok(0));
}

#[test]
fn a_batch_is_read_whole_or_not_at_all() {
    let range = golden!("range");
    let edit = golden!("edit");
    let ranges = write_batch(Range::MAGIC, &[range.clone(), range.clone()]);
    let read = read_items::<Range>(&ranges);
    assert_eq!(
        read.map(|read| (read.items.len(), read.batch)),
        Ok((2, true))
    );
    // 90 bytes, so 6 bytes of padding follow each edit.
    let edits = write_batch(Edit::MAGIC, &[edit.clone(), edit]);
    assert!(read_items::<Edit>(&edits).is_ok());
    let cut = |bytes: &[u8], length: u8| with(bytes, 8, &[length])[..usize::from(length)].to_vec();
    for (bytes, expected) in [
        (write_batch(Range::MAGIC, &[]), Status::InvalidArgument),
        (
            write_batch(*b"PBAT", std::slice::from_ref(&ranges)),
            Status::InvalidArgument,
        ),
        (write_batch(*b"PEDT", &[range]), Status::InvalidArgument),
        // One item too few or too many for the size.
        (with(&ranges, 20, &[1]), Status::BadSize),
        (with(&ranges, 20, &[3]), Status::BadLength),
        // An item that ends past the batch, and one without a header.
        (with(&ranges, 24 + 48 + 8, &[49]), Status::BadLength),
        (with(&ranges, 24 + 8, &[0]), Status::BadLength),
        (cut(&ranges, 24 + 48 + 8), Status::BadLength),
    ] {
        assert_eq!(
            status(read_items::<Range>(&bytes)),
            Some(expected),
            "{bytes:?}"
        );
    }
    for (bytes, expected) in [
        (with(&edits, 24 + 90, &[1]), Status::InvalidArgument),
        (cut(&edits, 24 + 96 + 90), Status::BadSize),
    ] {
        assert_eq!(status(read_items::<Edit>(&bytes)), Some(expected));
    }
    // The reason names the item that fails.
    let reason = read_items::<Range>(&with(&ranges, 24 + 48, b"X"))
        .err()
        .map(|refusal| (refusal.status(), refusal.to_string()));
    assert_eq!(
        reason,
        Some((
            Status::BadMagic,
            "item 1: the range has a wrong magic number".to_owned()
        ))
    );
}

#[test]
fn damaged_records_never_panic() {
    fn damage<'a, T: Record<'a>>(bytes: &'a [u8]) {
        let _ = read_items::<T>(bytes);
    }
    let range = golden!("range");
    let edit = golden!("edit");
    let ranges = write_batch(Range::MAGIC, &[range.clone(), range.clone()]);
    let edits = write_batch(Edit::MAGIC, &[edit.clone(), edit.clone()]);
    for bytes in [range, edit, ranges, edits, golden!("highlight")] {
        for length in 0..=bytes.len() {
            damage::<Range>(&bytes[..length]);
            damage::<Edit>(&bytes[..length]);
            damage::<Highlight>(&bytes[..length]);
            // With a size that fits, so the checks after it run too.
            if let Ok(size) = u32::try_from(length)
                && length >= 12
            {
                let cut = with(&bytes[..length], 8, &size.to_le_bytes());
                damage::<Range>(&cut);
                damage::<Edit>(&cut);
                damage::<Highlight>(&cut);
            }
        }
        for at in 0..bytes.len() {
            for value in 0..=u8::MAX {
                let damaged = with(&bytes, at, &[value]);
                damage::<Range>(&damaged);
                damage::<Edit>(&damaged);
                damage::<Highlight>(&damaged);
            }
        }
    }
}

#[test]
fn the_text_size_of_an_edit_counts_each_entry() {
    let edit = golden!("edit");
    let size = |bytes: &[u8]| {
        let edit = Edit::read(bytes).unwrap_or_else(|refusal| panic!("{refusal}"));
        let texts = edit
            .replacements
            .iter()
            .map(|entry| entry.text.len() as u64);
        texts.sum::<u64>()
    };
    assert_eq!(size(&edit), 2);
    assert_eq!(edit_text_size(&edit), 2);
    let batch = write_batch(Edit::MAGIC, &[edit.clone(), edit.clone(), edit.clone()]);
    assert_eq!(edit_text_size(&batch), 6);
    // What is refused before its first text costs nothing: another magic
    // number, a wrong size, a span outside the record.
    let changed = |at: usize, value: u8| {
        let mut bytes = edit.clone();
        bytes[at] = value;
        edit_text_size(&bytes)
    };
    assert_eq!([changed(0, b'X'), changed(8, 1), changed(56, 0xff)], [0; 3]);
    let mut second = batch.clone();
    second[24 + edit.len().next_multiple_of(8)] = b'X';
    assert_eq!(edit_text_size(&second), 2);
    // It never panics, whatever the plugin sends.
    for bytes in [&edit, &batch] {
        for length in 0..bytes.len() {
            let _ = edit_text_size(&bytes[..length]);
            for value in [0, 1, 0x7f, 0xff] {
                let mut changed = bytes.clone();
                changed[length] = value;
                let _ = edit_text_size(&changed);
            }
        }
    }
}
