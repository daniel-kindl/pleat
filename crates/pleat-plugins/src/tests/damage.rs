//! AC-044: what reads the payloads of a plugin and the files that Pleat keeps
//! about one, with damaged copies. The tests of the manifest are
//! beside it, in `manifest/tests.rs`.

use pleat_fixtures::Damage;
use pleat_plugin_api::{
    Command, Edit, EditResult, Highlight, HighlightRequest, Range, RenderTree, TextChunk,
    Transform, edit_text_size, read_items, tree_text_size, write_batch,
};

use crate::json;
use crate::quarantine::Quarantine;
use crate::storage::StoredValues;

const SEEDS: u64 = 20_000;

/// The bytes of a golden payload (`docs/abi/v1.md`, section 14).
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

/// Reads damaged copies of a payload, alone and in a batch. What the reader
/// takes, it takes again after it was written, with the same content. `$more`
/// checks the bytes and what was read from them.
macro_rules! check {
    ($type:ident, $payload:expr, $more:expr) => {{
        let payload: Vec<u8> = $payload;
        let batch = write_batch(
            <$type as pleat_plugin_api::Record>::MAGIC,
            &[payload.clone(), payload.clone()],
        );
        let mut taken = 0;
        for seed in 0..SEEDS {
            let source = if seed % 2 == 0 { &payload } else { &batch };
            let bytes = Damage::new(seed, &["\0", "\0\0\0\0", "\u{e9}"]).bytes(source);
            // The host asks for these before it reads.
            let _ = (edit_text_size(&bytes), tree_text_size(&bytes));
            let Ok(read) = read_items::<$type>(&bytes) else {
                continue;
            };
            taken += 1;
            $more(&bytes, &read.items);
            for item in &read.items {
                let written = item.write();
                let again = read_items::<$type>(&written);
                let again = again.unwrap_or_else(|error| panic!("seed {seed}: {error:?}"));
                assert_eq!(again.items, std::slice::from_ref(item), "seed {seed}");
            }
        }
        assert!(taken > SEEDS / 100, "{}: {taken} taken", stringify!($type));
    }};
    ($type:ident, $payload:expr) => {
        check!($type, $payload, |_: &[u8], _: &[$type<'_>]| ())
    };
}

#[test]
fn a_damaged_record_is_refused_or_reads_back() {
    check!(Range, golden!("range"), |_: &[u8], _: &[Range]| ());
    check!(
        EditResult,
        golden!("edit-result"),
        |_: &[u8], _: &[EditResult]| ()
    );
    check!(
        Highlight,
        golden!("highlight"),
        |_: &[u8], _: &[Highlight]| ()
    );
    check!(TextChunk, golden!("text-chunk"));
    check!(Command, golden!("command"));
    check!(Transform, golden!("transform"));
    check!(HighlightRequest, golden!("highlight-request"));
}

/// The host asks for the size of the texts before it reads them, so there may
/// not be more.
#[test]
fn a_damaged_record_has_no_more_text_than_its_size_says() {
    let edits = |bytes: &[u8], items: &[Edit<'_>]| {
        let texts = items.iter().flat_map(|edit| &edit.replacements);
        let size: usize = texts.map(|replacement| replacement.text.len()).sum();
        assert!(size as u64 <= edit_text_size(bytes), "{size}");
    };
    check!(Edit, golden!("edit"), edits);
    let trees = |bytes: &[u8], items: &[RenderTree<'_>]| {
        let nodes = items.iter().flat_map(|tree| &tree.nodes);
        let size: usize = nodes.map(|node| node.text.len()).sum();
        assert!(size as u64 <= tree_text_size(bytes), "{size}");
    };
    check!(RenderTree, golden!("render-tree"), trees);
    check!(RenderTree, golden!("render-text"), trees);
    check!(RenderTree, golden!("render-buttons"), trees);
    check!(RenderTree, golden!("render-input"), trees);
}

/// Damaged copies of a text.
fn damaged(source: &str) -> impl Iterator<Item = String> {
    const PARTS: [&str; 20] = [
        "{", "}", "[", "]", "\"", ":", ",", "\\", "\\u0000", "\\ud800", "null", "-0", "1e999", ".",
        "=", "\n", "\0", " ", "\u{e9}", "'",
    ];
    (0..SEEDS).map(move |seed| Damage::new(seed, &PARTS).text(source))
}

#[test]
fn damaged_values_of_a_plugin_are_refused_or_read_back() {
    let source = r#"{"a":1,"b c":[-0,1.5,{"d":"\u00e9\n"}],"e":{"f":null,"g":true}}"#;
    let mut taken = 0;
    for text in damaged(source) {
        // Each message is read this way first.
        let object = json::parse(&text);
        let Ok(values) = StoredValues::parse(&text) else {
            continue;
        };
        assert!(object.is_ok(), "{text}");
        taken += 1;
        let written = values.to_string();
        assert_eq!(values.size(), written.len(), "{text}");
        assert_eq!(StoredValues::parse(&written), Ok(values), "{text}");
    }
    assert!(taken > SEEDS / 100, "{taken} taken");
}

#[test]
fn a_damaged_quarantine_is_refused_or_has_its_plugins() {
    let source = "# Kept by Pleat.\nplugins = [\"example.upper\", \"example.lines\"]\n";
    let mut taken = 0;
    for text in damaged(source) {
        match Quarantine::parse(&text) {
            Ok(quarantine) => {
                taken += 1;
                assert_eq!(quarantine.unsaved(), None, "{text}");
                let table: toml::Table = text.parse().unwrap_or_default();
                let listed = table.get("plugins").and_then(toml::Value::as_array);
                let listed = listed.into_iter().flatten().filter_map(toml::Value::as_str);
                let listed: Vec<_> = listed.collect();
                for id in listed
                    .iter()
                    .copied()
                    .chain(["example.upper", "example.lines"])
                {
                    assert_eq!(quarantine.contains(id), listed.contains(&id), "{text}");
                }
            }
            Err(reason) => assert!(!reason.is_empty(), "{text}"),
        }
    }
    assert!(taken > SEEDS / 100, "{taken} taken");
}
