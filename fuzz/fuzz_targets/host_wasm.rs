//! The functions of the host, called by a WASM plugin with any place in its
//! memory. Each input has a plugin of its own.
#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use pleat_fuzz::Fuzzed;

static PLUGIN: LazyLock<Fuzzed> = LazyLock::new(|| Fuzzed::new(false));

fuzz_target!(|input: &[u8]| PLUGIN.run(&mut PLUGIN.host(), input));
