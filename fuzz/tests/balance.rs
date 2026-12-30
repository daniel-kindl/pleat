//! What the host allocates for a plugin, it releases (AC-021): after each run of
//! the same payloads, valid and malformed, as many blocks and bytes are in use.
//! `scripts/fuzz.sh balance` writes the payloads.

use std::path::PathBuf;

use pleat_fuzz::Fuzzed;

#[global_allocator]
static COUNTED: dhat::Alloc = dhat::Alloc;

/// What a process keeps once, such as a loaded library, is there after so many runs.
const FIRST: usize = 2;
const RUNS: usize = 5;

/// The blocks and bytes in use after each of the last runs of `inputs`.
fn in_use(plugin: &Fuzzed, inputs: &[Vec<u8>]) -> Vec<(usize, usize)> {
    let mut found = Vec::with_capacity(RUNS);
    for run in 0..RUNS {
        let mut host = plugin.host();
        for input in inputs {
            plugin.run(&mut host, input);
        }
        drop(host);
        if run >= FIRST {
            let now = dhat::HeapStats::get();
            found.push((now.curr_blocks, now.curr_bytes));
        }
    }
    found
}

#[test]
fn what_is_allocated_is_released() {
    let folder = std::env::var_os("PLEAT_FUZZ_CORPUS").map(PathBuf::from);
    let folder = folder.unwrap_or_else(|| panic!("run scripts/fuzz.sh balance"));
    let files = std::fs::read_dir(&folder).unwrap_or_else(|error| panic!("{error}"));
    let mut paths: Vec<_> = files.flatten().map(|file| file.path()).collect();
    paths.sort();
    let inputs: Vec<_> = paths.iter().flat_map(std::fs::read).collect();
    assert!(inputs.len() > 100, "{} payloads", inputs.len());
    let _profiler = dhat::Profiler::builder().testing().build();
    for is_native in [false, true] {
        let plugin = Fuzzed::new(is_native);
        let found = in_use(&plugin, &inputs);
        assert!(
            found.windows(2).all(|pair| pair[0] == pair[1]),
            "native: {is_native}, blocks and bytes after each run: {found:?}"
        );
        // One block that stays is found.
        let mut before = in_use(&plugin, &inputs[..1]);
        std::mem::forget(Box::new(0_u8));
        before.truncate(1);
        assert_ne!(before, in_use(&plugin, &inputs[..1])[..1]);
    }
}
