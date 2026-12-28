//! The functions of the host, called by a native plugin with buffers that are
//! exactly as large as it says. A library stays loaded, so all inputs have one
//! plugin.
#![no_main]

use std::cell::RefCell;

use libfuzzer_sys::fuzz_target;
use pleat_fuzz::Fuzzed;
use pleat_plugins::PluginHost;

thread_local! {
    static PLUGIN: RefCell<(Fuzzed, PluginHost)> = RefCell::new({
        let plugin = Fuzzed::new(true);
        let host = plugin.host();
        (plugin, host)
    });
}

fuzz_target!(|input: &[u8]| PLUGIN.with_borrow_mut(|(plugin, host)| plugin.run(host, input)));
