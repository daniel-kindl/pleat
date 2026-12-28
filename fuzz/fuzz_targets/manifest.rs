//! The reader of a plugin's file: a WASM module, a library, and the manifest in
//! a module, which the fuzzer would hardly find a way around.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pleat_plugins::Manifest;

#[path = "../../crates/pleat-plugins/samples/manifest_section.rs"]
mod manifest_section;

fuzz_target!(|input: &[u8]| {
    drop(Manifest::from_file(input));
    let module =
        |content: &[u8]| manifest_section::with_section(b"\0asm\x01\0\0\0".to_vec(), content);
    drop(Manifest::from_file(&module(input)));
    if let Ok(json) = std::str::from_utf8(input) {
        drop(Manifest::from_file(&module(&manifest_section::blob(json))));
    }
});
