use super::{
    Command, Edit, EditResult, Highlight, HighlightRequest, HighlightSpan, ImageFolder, Items,
    NodeKind, Range, Record, RenderNode, RenderTree, Replacement, TextChunk, TextStyle, Transform,
};
use super::{edit_text_size, read_items, tree_text_size, write_batch};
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
    let node = |kind, parent, style, text| RenderNode {
        kind,
        parent,
        style,
        text,
    };
    let tree = RenderTree {
        surface: 0x0000_0001_0000_0005,
        document: DOCUMENT,
        revision: 7,
        nodes: vec![
            node(NodeKind::Column, None, 0, ""),
            node(NodeKind::Text(TextStyle::PLAIN), Some(0), 1, "Hello"),
            node(NodeKind::Table(1), Some(0), 0, ""),
            node(NodeKind::TableRow, Some(2), 0, ""),
            node(NodeKind::TableCell, Some(3), 0, ""),
            node(NodeKind::Text(TextStyle::PLAIN), Some(4), 1, "cell"),
        ],
    };
    assert_eq!(RenderTree::read(&golden!("render-tree")), Ok(tree));
    let every = [
        TextStyle::ITALIC,
        TextStyle::STRUCK,
        TextStyle::UNDERLINED,
        TextStyle::MONOSPACED,
    ];
    let every = every.into_iter().fold(TextStyle::BOLD, TextStyle::and);
    let tree = RenderTree {
        surface: 0x0000_0001_0000_0005,
        document: DOCUMENT,
        revision: 7,
        nodes: vec![
            node(NodeKind::LeftBorder(3), None, 0, ""),
            node(NodeKind::Paragraph, Some(0), 0, ""),
            node(NodeKind::Text(TextStyle::heading(2)), Some(1), 0, "a "),
            node(NodeKind::Text(every), Some(1), 1, "b"),
        ],
    };
    assert_eq!(tree.write(), golden!("render-text"));
    assert_eq!(RenderTree::read(&golden!("render-text")), Ok(tree));
    let tree = RenderTree {
        surface: 0x0000_0001_0000_0005,
        document: DOCUMENT,
        revision: 7,
        nodes: vec![
            node(NodeKind::Column, None, 0, ""),
            node(NodeKind::Button(1), Some(0), 0, ""),
            node(NodeKind::Text(TextStyle::PLAIN), Some(1), 0, "a"),
            node(NodeKind::Button(u16::MAX), Some(0), 0, ""),
            node(NodeKind::Row, Some(3), 0, ""),
            node(NodeKind::Text(TextStyle::PLAIN), Some(4), 1, "b"),
        ],
    };
    assert_eq!(tree.write(), golden!("render-buttons"));
    assert_eq!(RenderTree::read(&golden!("render-buttons")), Ok(tree));
}

#[test]
fn the_golden_input_lines_read_back() {
    let node = |kind, parent, style, text| RenderNode {
        kind,
        parent,
        style,
        text,
    };
    let tree = RenderTree {
        surface: 0x0000_0001_0000_0005,
        document: 0,
        revision: 0,
        nodes: vec![
            node(NodeKind::Row, None, 0, ""),
            node(NodeKind::Input(1), Some(0), 0, "n\u{e9}edle"),
            node(NodeKind::Input(u16::MAX), Some(0), 1, ""),
        ],
    };
    assert_eq!(tree.write(), golden!("render-input"));
    assert_eq!(RenderTree::read(&golden!("render-input")), Ok(tree));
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

/// What the host reads is what a plugin writes, and the other way around.
#[test]
fn both_sides_read_what_the_other_writes() {
    let range = golden!("range");
    assert_eq!(Range::read(&range).map(|range| range.write()), Ok(range));
    let edit = golden!("edit");
    assert_eq!(Edit::read(&edit).map(|edit| edit.write()), Ok(edit));
    let deletion = Edit {
        document: DOCUMENT,
        base_revision: 7,
        replacements: vec![Replacement {
            start: 1,
            end: 2,
            text: "",
        }],
    };
    assert_eq!(Edit::read(&deletion.write()), Ok(deletion));
    let chunk = golden!("text-chunk");
    assert_eq!(
        TextChunk::read(&chunk).map(|chunk| chunk.write()),
        Ok(chunk)
    );
    let result = golden!("edit-result");
    assert_eq!(
        EditResult::read(&result).map(|result| result.write()),
        Ok(result)
    );
    let command = golden!("command");
    let read = Command::read(&command).map(|command| command.write());
    assert_eq!(read, Ok(command));
    let request = golden!("highlight-request");
    let read = HighlightRequest::read(&request).map(|request| request.write());
    assert_eq!(read, Ok(request));
    let highlight = golden!("highlight");
    let read = Highlight::read(&highlight).map(|highlight| highlight.write());
    assert_eq!(read, Ok(highlight));
    let transform = golden!("transform");
    let read = Transform::read(&transform).map(|transform| transform.write());
    assert_eq!(read, Ok(transform));
    let tree = golden!("render-tree");
    let read = RenderTree::read(&tree).map(|tree| tree.write());
    assert_eq!(read, Ok(tree));
    let chunks = golden!("batch-text-chunks");
    let texts = read_items::<TextChunk>(&chunks)
        .map(|chunks| chunks.items.iter().map(|chunk| chunk.text).collect());
    assert_eq!(texts, Ok(vec!["h\u{e9}llo", "say"]));
}

#[test]
fn a_record_of_the_host_that_breaks_a_rule_is_refused() {
    let chunk = golden!("text-chunk");
    for (bytes, expected) in [
        (golden!("bad-span"), Status::BadLength),
        (golden!("bad-utf8"), Status::InvalidUtf8),
        (golden!("edit"), Status::BadMagic),
        (with(&chunk[..63], 8, &[63]), Status::BadSize),
        // Revision 0, an end that does not fit the text, and a document that
        // ends before the text does.
        (with(&chunk, 24, &[0]), Status::InvalidArgument),
        (with(&chunk, 40, &[9]), Status::InvalidArgument),
        (with(&chunk, 32, &[0xff; 8]), Status::InvalidArgument),
        (with(&chunk, 48, &[9]), Status::InvalidArgument),
    ] {
        assert_eq!(status(TextChunk::read(&bytes)), Some(expected), "{bytes:?}");
    }
    let result = golden!("edit-result");
    let longer = [&with(&result, 8, &[40])[..], &[0; 8]].concat();
    for (bytes, expected) in [
        (golden!("range"), Status::BadMagic),
        (with(&result[..31], 8, &[31]), Status::BadSize),
        (longer, Status::BadSize),
        (with(&result, 24, &[0]), Status::InvalidArgument),
    ] {
        assert_eq!(status(EditResult::read(&bytes)), Some(expected));
    }
    let command = golden!("command");
    for (bytes, expected) in [
        (golden!("bad-empty-span"), Status::BadLength),
        (golden!("range"), Status::BadMagic),
        // The spans come before the texts.
        (
            with(&with(&command, 64, &[0xff]), 60, &[0xff]),
            Status::BadLength,
        ),
        (with(&command, 64, &[0xff]), Status::InvalidUtf8),
        // No identifier, a document without a revision, and a revision or a
        // selection without a document.
        (with(&command, 48, &[0; 8]), Status::InvalidArgument),
        (with(&command, 24, &[0]), Status::InvalidArgument),
        (with(&command, 16, &[0; 8]), Status::InvalidArgument),
        (with(&command, 16, &[0; 16]), Status::InvalidArgument),
    ] {
        assert_eq!(status(Command::read(&bytes)), Some(expected), "{bytes:?}");
    }
    let nothing = Command {
        document: 0,
        revision: 0,
        anchor: 0,
        head: 0,
        command: "example.upper.run",
        arguments: "",
    };
    assert_eq!(Command::read(&nothing.write()), Ok(nothing));
    for text in ["\u{feff}a", "a\0"] {
        let command = Command {
            command: text,
            ..nothing
        };
        let arguments = Command {
            arguments: text,
            ..nothing
        };
        for command in [command, arguments] {
            let read = status(Command::read(&command.write()));
            assert_eq!(read, Some(Status::InvalidArgument), "{text:?}");
        }
    }
}

#[test]
fn a_highlight_request_or_a_transform_that_breaks_a_rule_is_refused() {
    let request = golden!("highlight-request");
    let transform = golden!("transform");
    for bytes in [&request, &transform] {
        let read = |bytes: &[u8]| match bytes[..4] {
            [b'P', b'H', ..] => status(HighlightRequest::read(bytes)),
            _ => status(Transform::read(bytes)),
        };
        assert_eq!(read(bytes), None);
        for (bytes, expected) in [
            (with(&bytes[..63], 8, &[63]), Status::BadSize),
            // A span past the end comes before a text that is not UTF-8.
            (
                with(&with(bytes, 64, &[0xff]), 60, &[0xff]),
                Status::BadLength,
            ),
            (with(bytes, 64, &[0xff]), Status::InvalidUtf8),
            // Revision 0, an end before the start, no identifier, and one
            // with a U+0000 in it.
            (with(bytes, 24, &[0]), Status::InvalidArgument),
            (with(bytes, 32, &[99]), Status::InvalidArgument),
            (with(bytes, 48, &[0; 8]), Status::InvalidArgument),
            (with(bytes, 64, &[0]), Status::InvalidArgument),
        ] {
            assert_eq!(read(&bytes), Some(expected), "{bytes:?}");
        }
    }
    // No language, and one with a U+0000 in it.
    for bytes in [with(&request, 56, &[0; 8]), with(&request, 78, &[0])] {
        let read = status(HighlightRequest::read(&bytes));
        assert_eq!(read, Some(Status::InvalidArgument), "{bytes:?}");
    }
    // A range that is not as long as the text, whose U+0000 is content.
    let bytes = with(&transform, 40, &[11]);
    assert_eq!(
        status(Transform::read(&bytes)),
        Some(Status::InvalidArgument)
    );
    let bytes = with(&transform, 82, &[0]);
    assert_eq!(
        Transform::read(&bytes).map(|transform| transform.text),
        Ok("\0\u{e9}llo")
    );
}

/// Every kind of node, and a tree without a document.
#[test]
fn a_written_tree_keeps_the_values_of_its_nodes() {
    let node = |kind, parent, text| RenderNode {
        kind,
        parent,
        style: 3,
        text,
    };
    let every = [
        TextStyle::ITALIC,
        TextStyle::STRUCK,
        TextStyle::UNDERLINED,
        TextStyle::MONOSPACED,
        TextStyle::heading(1),
    ];
    let every = every.into_iter().fold(TextStyle::BOLD, TextStyle::and);
    let mut tree = RenderTree {
        surface: 5,
        document: DOCUMENT,
        revision: 7,
        nodes: vec![
            node(NodeKind::Border(16), None, ""),
            node(NodeKind::Row, Some(0), ""),
            node(NodeKind::Image(ImageFolder::Plugin), Some(1), "a/b.png"),
            node(NodeKind::LeftBorder(3), Some(0), ""),
            node(NodeKind::Paragraph, Some(3), ""),
            node(NodeKind::Text(every), Some(4), "a"),
            node(NodeKind::Text(TextStyle::heading(6)), Some(4), "b"),
            node(NodeKind::Image(ImageFolder::Document), Some(1), "c.svg"),
        ],
    };
    assert_eq!(RenderTree::read(&tree.write()), Ok(tree.clone()));
    tree.nodes.pop();
    (tree.document, tree.revision) = (0, 0);
    assert_eq!(RenderTree::read(&tree.write()), Ok(tree));
}

#[test]
fn each_error_status_has_one_code() {
    let known: Vec<i32> = (-50..50)
        .filter(|&code| Status::from_code(code).is_some())
        .collect();
    assert_eq!(known, (-19..=-1).collect::<Vec<i32>>());
    for code in known {
        assert_eq!(Status::from_code(code).map(Status::code), Some(code));
    }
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
fn a_tree_that_breaks_a_rule_is_refused() {
    for bytes in [
        golden!("bad-render-parent"),
        golden!("bad-root-row"),
        golden!("bad-render-flag"),
        golden!("bad-empty-paragraph"),
        golden!("bad-nested-button"),
        golden!("bad-input-text"),
    ] {
        let expected = Some(Status::InvalidArgument);
        assert_eq!(status(RenderTree::read(&bytes)), expected);
    }
    let tree = golden!("render-tree");
    let node = |index: usize, at: usize| 48 + index * 24 + at;
    for (bytes, expected) in [
        (golden!("edit"), Status::BadMagic),
        (with(&tree[..47], 8, &[47]), Status::BadSize),
        // The count: none, past the record, over the limit.
        (with(&tree, 40, &[0]), Status::InvalidArgument),
        (with(&tree, 40, &[7]), Status::BadLength),
        (with(&tree, 40, &[0, 0, 1]), Status::BadLength),
        (with(&tree, 40, &[1, 0, 1]), Status::LimitExceeded),
        (with(&tree, 44, &[1]), Status::InvalidArgument),
        // A document without a revision, and the other way around.
        (with(&tree, 32, &[0]), Status::InvalidArgument),
        (with(&tree, 24, &[0; 8]), Status::InvalidArgument),
        // Every span comes before every text, and those before the nodes.
        (with(&tree, node(5, 20), &[5]), Status::BadLength),
        (with(&tree, node(0, 16), &[1]), Status::BadLength),
        (
            with(&with(&tree, 192, &[0xff]), node(5, 20), &[5]),
            Status::BadLength,
        ),
        (
            with(&with(&tree, 197, &[0xff]), node(0, 0), &[9]),
            Status::InvalidUtf8,
        ),
    ] {
        assert_eq!(status(RenderTree::read(&bytes)), Some(expected));
    }
}

/// A tree of these nodes: kind, parent, value and text.
fn tree(document: u64, nodes: &[(u32, u32, u32, &str)]) -> Vec<u8> {
    let mut bytes = b"PRND\x01\0\0\0\0\0\0\0\0\0\0\0".to_vec();
    let int = |value: usize| u32::try_from(value).unwrap_or(0).to_le_bytes();
    for long in [5, document, document] {
        bytes.extend(long.to_le_bytes());
    }
    bytes.extend(int(nodes.len()));
    bytes.extend([0; 4]);
    let mut at = 48 + nodes.len() * 24;
    for (kind, parent, value, text) in nodes {
        for int in [*kind, *parent, 0, *value] {
            bytes.extend(int.to_le_bytes());
        }
        bytes.extend(int(if text.is_empty() { 0 } else { at }));
        bytes.extend(int(text.len()));
        at += text.len();
    }
    for (.., text) in nodes {
        bytes.extend(text.as_bytes());
    }
    let size = int(bytes.len());
    with(&bytes, 8, &size)
}

/// Whether a tree of these nodes can be read.
fn reads(nodes: &[(u32, u32, u32, &str)]) -> bool {
    let bytes = tree(0, nodes);
    let result = RenderTree::read(&bytes);
    if let Err(refusal) = &result {
        assert_eq!(refusal.status(), Status::InvalidArgument, "{nodes:?}");
    }
    result.is_ok()
}

#[test]
fn a_button_has_its_own_action_number_and_something_to_show() {
    const ROOT: u32 = u32::MAX;
    for (value, good) in [(0, false), (1, true), (65_535, true), (65_536, false)] {
        assert_eq!(
            reads(&[(9, ROOT, value, ""), (3, 0, 0, "a")]),
            good,
            "{value}"
        );
        assert!(!reads(&[(9, ROOT, value, "")]));
        assert!(!reads(&[(9, ROOT, value, "a"), (3, 0, 0, "a")]));
    }
    for (second, good) in [(2, true), (1, false)] {
        let nodes = [
            (1, ROOT, 0, ""),
            (9, 0, 1, ""),
            (3, 1, 0, "a"),
            (9, 0, second, ""),
            (8, 3, 0, "a.png"),
        ];
        assert_eq!(reads(&nodes), good);
    }
    assert!(!reads(&[(9, ROOT, 1, ""), (9, 0, 2, ""), (3, 1, 0, "a")]));
}

#[test]
fn each_node_of_a_tree_is_checked() {
    const ROOT: u32 = u32::MAX;
    // Every kind that can be alone, and the ones that cannot.
    for (kind, value, text, good) in [
        (0, 0, "", false),
        (1, 0, "", true),
        (1, 1, "", false),
        (1, 0, "a", false),
        (2, 0, "", true),
        (2, 1, "", false),
        (3, 0, "", true),
        (3, 0, "\u{feff}a\0", true),
        (3, 1, "a", false),
        (4, 0, "", true),
        (4, 16, "", true),
        (4, 17, "", false),
        (4, 1, "a", false),
        (5, 1, "", true),
        (5, 64, "", true),
        (5, 0, "", false),
        (5, 65, "", false),
        (5, 1, "a", false),
        (6, 0, "", false),
        (7, 0, "", false),
        (8, 0, "a.png", true),
        (8, 1, "a.png", false),
        (8, 2, "a.png", false),
        (9, 0, "", false),
        // A paragraph needs a text.
        (11, 0, "", false),
        // Flags of a text and of a border.
        (0x001f_0003, 0, "a", true),
        (0x0600_0003, 0, "a", true),
        (0x0700_0003, 0, "a", false),
        (0x0020_0003, 0, "a", false),
        (0x0800_0003, 0, "a", false),
        (0x0001_0004, 16, "", true),
        (0x0001_0004, 17, "", false),
        (0x0002_0004, 1, "", false),
        // A flag.
        (0x0001_0001, 0, "", false),
    ] {
        let result = reads(&[(kind, ROOT, value, text)]);
        assert_eq!(result, good, "{kind} {value} {text:?}");
    }
    // The root and the order.
    assert!(!reads(&[(1, 0, 0, "")]));
    assert!(!reads(&[(1, ROOT, 0, ""), (1, ROOT, 0, "")]));
    assert!(!reads(&[(1, ROOT, 0, ""), (1, 2, 0, ""), (1, 0, 0, "")]));
    assert!(reads(&[(1, ROOT, 0, ""), (1, 0, 0, ""), (1, 0, 0, "")]));
    // What may be in what: only these.
    let texts = ["", "", "", "", "", "", "", "", "a.svg"];
    let values = [0, 0, 0, 0, 0, 1, 0, 0, 0];
    // The nodes that `parent` needs above it.
    let above: [&[u32]; 9] = [&[], &[], &[], &[], &[], &[], &[5], &[5, 6], &[]];
    for parent in 1..=8_usize {
        for child in 1..=8_usize {
            let kinds = above[parent].iter().map(|&kind| kind as usize);
            let kinds = kinds.chain([parent, child]).enumerate();
            let nodes: Vec<_> = kinds
                .map(|(index, kind)| {
                    let number = |n: usize| u32::try_from(n).unwrap_or(0);
                    let above = index.checked_sub(1).map_or(ROOT, number);
                    (number(kind), above, values[kind], texts[kind])
                })
                .collect();
            let good = match (parent, child) {
                (5, child) => child == 6,
                (6, child) => child == 7,
                (3 | 8, _) | (_, 6 | 7) => false,
                _ => true,
            };
            assert_eq!(reads(&nodes), good, "{child} in {parent}");
        }
    }
    assert!(reads(&[(11, ROOT, 0, ""), (3, 0, 0, ""), (3, 0, 0, "a")]));
    for child in [1, 2, 4, 5, 6, 7, 8, 9, 11] {
        let value = values.get(child).copied().unwrap_or(u32::from(child == 9));
        let text = texts.get(child).copied().unwrap_or_default();
        let child = u32::try_from(child).unwrap_or(0);
        assert!(!reads(&[
            (11, ROOT, 0, ""),
            (3, 0, 0, ""),
            (child, 0, value, text)
        ]));
    }
    // Two columns: two cells in each row, not three.
    let mut nodes = vec![
        (5, ROOT, 2, ""),
        (6, 0, 0, ""),
        (7, 1, 0, ""),
        (7, 1, 0, ""),
    ];
    nodes.extend([(6, 0, 0, ""), (7, 4, 0, ""), (7, 4, 0, "")]);
    assert!(reads(&nodes));
    nodes.push((7, 1, 0, ""));
    assert!(!reads(&nodes));
}

#[test]
fn a_text_has_one_size() {
    let style = TextStyle::BOLD.and(TextStyle::heading(2));
    assert_eq!((style.level(), TextStyle::BOLD.level()), (Some(2), None));
    assert!(style.has(TextStyle::BOLD) && !style.has(TextStyle::ITALIC));
    let has = |level| TextStyle::heading(3).has(TextStyle::heading(level));
    assert_eq!([1, 2, 3].map(has), [false, false, true]);
    let other = style.and(TextStyle::heading(5));
    assert_eq!((other.level(), other.has(TextStyle::BOLD)), (Some(5), true));
    assert_eq!(other.and(TextStyle::ITALIC).level(), Some(5));
    let levels = [0, 1, 6, 7].map(|level| TextStyle::heading(level).level());
    assert_eq!(levels, [Some(1), Some(1), Some(6), Some(6)]);
}

#[test]
fn an_image_stays_in_its_folder() {
    let image = |document, folder, path| {
        let bytes = tree(document, &[(8, u32::MAX, folder, path)]);
        RenderTree::read(&bytes).map(|tree| tree.nodes[0].kind)
    };
    let kind = NodeKind::Image(ImageFolder::Document);
    assert_eq!(image(7, 1, "a.png"), Ok(kind));
    let kind = NodeKind::Image(ImageFolder::Plugin);
    for path in ["a.png", "b/a..b/c d.SVG", "...png", "\u{e9}.svg"] {
        assert_eq!(image(7, 0, path), Ok(kind), "{path}");
    }
    for path in [
        "",
        "a",
        "png",
        "a.jpg",
        "a.png/b",
        "/a.png",
        "../a.png",
        "a/../b.png",
        "a\\b.png",
        "..\\a.png",
        "C:a.png",
        "\u{feff}a.png",
        "a\0.png",
    ] {
        assert_eq!(status(image(7, 0, path)), Some(Status::InvalidArgument));
    }
}

#[test]
fn the_text_size_of_a_tree_counts_each_node() {
    let tree = golden!("render-tree");
    assert_eq!(tree_text_size(&tree), 9);
    let batch = write_batch(RenderTree::MAGIC, &[tree.clone(), tree]);
    assert_eq!(tree_text_size(&batch), 18);
    assert_eq!(tree_text_size(&golden!("edit")), 0);
    assert_eq!(edit_text_size(&batch), 0);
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
    let highlight = golden!("highlight");
    let tree = golden!("render-tree");
    let chunk = golden!("text-chunk");
    let result = golden!("edit-result");
    let command = golden!("command");
    for bytes in [
        range, edit, ranges, edits, highlight, tree, chunk, result, command,
    ] {
        for length in 0..=bytes.len() {
            damage::<Range>(&bytes[..length]);
            damage::<Edit>(&bytes[..length]);
            damage::<Highlight>(&bytes[..length]);
            damage::<RenderTree>(&bytes[..length]);
            damage::<TextChunk>(&bytes[..length]);
            damage::<EditResult>(&bytes[..length]);
            damage::<Command>(&bytes[..length]);
            // With a size that fits, so the checks after it run too.
            if let Ok(size) = u32::try_from(length)
                && length >= 12
            {
                let cut = with(&bytes[..length], 8, &size.to_le_bytes());
                damage::<Range>(&cut);
                damage::<Edit>(&cut);
                damage::<Highlight>(&cut);
                damage::<RenderTree>(&cut);
                damage::<TextChunk>(&cut);
                damage::<EditResult>(&cut);
                damage::<Command>(&cut);
            }
        }
        for at in 0..bytes.len() {
            for value in 0..=u8::MAX {
                let damaged = with(&bytes, at, &[value]);
                damage::<Range>(&damaged);
                damage::<Edit>(&damaged);
                damage::<Highlight>(&damaged);
                damage::<RenderTree>(&damaged);
                damage::<TextChunk>(&damaged);
                damage::<EditResult>(&damaged);
                damage::<Command>(&damaged);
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
