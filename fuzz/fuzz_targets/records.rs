//! The readers of the binary records. What one takes reads back after it was
//! written, and has no more text than the host was told before.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pleat_plugin_api::{
    Command, Edit, EditResult, Highlight, HighlightRequest, Range, RenderTree, TextChunk,
    Transform, edit_text_size, read_items, tree_text_size,
};

macro_rules! check {
    ($($type:ident)*) => {
        fuzz_target!(|input: &[u8]| {
            let sizes = [edit_text_size(input), tree_text_size(input)];
            $(if let Ok(read) = read_items::<$type>(input) {
                for item in &read.items {
                    let written = item.write();
                    let again = read_items::<$type>(&written).map(|items| items.items);
                    assert_eq!(again.as_deref(), Ok(std::slice::from_ref(item)));
                }
            })*
            if let Ok(read) = read_items::<Edit>(input) {
                let texts = read.items.iter().flat_map(|edit| &edit.replacements);
                let size: usize = texts.map(|replacement| replacement.text.len()).sum();
                assert!(size as u64 <= sizes[0]);
            }
            if let Ok(read) = read_items::<RenderTree>(input) {
                let nodes = read.items.iter().flat_map(|tree| &tree.nodes);
                let size: usize = nodes.map(|node| node.text.len()).sum();
                assert!(size as u64 <= sizes[1]);
            }
        });
    };
}

check!(Range TextChunk Edit EditResult Highlight RenderTree Command HighlightRequest Transform);
