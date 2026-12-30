//! The reader of a plugin's file: a library for Linux, or a module. It refuses one
//! for Windows early, so `section/library/tests.rs` damages those.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pleat_plugins::Manifest;

fuzz_target!(|input: &[u8]| drop(Manifest::from_file(input)));
