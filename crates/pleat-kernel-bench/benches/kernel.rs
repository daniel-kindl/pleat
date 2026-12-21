//! Instruction counts of the editing kernel (spec R-042, plan increment 7d).
//!
//! CI runs these benchmarks under Callgrind for the base branch and for the
//! pull request, and `scripts/instruction-gate.sh` fails a pull request that
//! makes one more than 5 % worse. The text comes from the 10,000-line
//! benchmark fixture. Building the input is part of the `#[bench]` argument,
//! so it is not counted; only the benchmark function is.

#![allow(
    missing_docs,
    reason = "the iai-callgrind macros generate undocumented modules and functions"
)]

use std::hint::black_box;

use iai_callgrind::{
    Callgrind, LibraryBenchmarkConfig, library_benchmark, library_benchmark_group, main,
};
use pleat_kernel::{Buffer, Selection};

/// The 10,000-line fixture of the benchmark protocol as a buffer, with the
/// caret at `caret` bytes.
fn fixture_buffer(caret: usize) -> Buffer {
    let spec = pleat_fixtures::PROTOCOL_FIXTURES
        .iter()
        .find(|spec| spec.lines == 10_000)
        .unwrap_or_else(|| panic!("no 10,000-line fixture"));
    let mut bytes = Vec::new();
    pleat_fixtures::write_fixture(spec, pleat_fixtures::DEFAULT_SEED, &mut bytes)
        .unwrap_or_else(|error| panic!("{}: {error}", spec.name));
    let text = String::from_utf8(bytes).unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = Buffer::from_text(&text);
    buffer
        .set_selection(Selection::caret(caret))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
}

/// The fixture after 1,000 typed characters in the middle, ready to undo.
fn edited_buffer() -> Buffer {
    let mut buffer = fixture_buffer(500_000);
    for _ in 0..1_000 {
        buffer.insert("x");
    }
    buffer
}

#[library_benchmark]
#[bench::middle(fixture_buffer(500_000))]
fn type_and_delete(mut buffer: Buffer) -> Buffer {
    for _ in 0..100 {
        buffer.insert(black_box("a"));
    }
    for _ in 0..100 {
        buffer.delete_backward();
    }
    buffer
}

#[library_benchmark]
#[bench::start(fixture_buffer(0))]
fn move_by_grapheme(mut buffer: Buffer) -> Buffer {
    for _ in 0..10_000 {
        buffer.move_right(false);
    }
    buffer
}

#[library_benchmark]
#[bench::start(fixture_buffer(0))]
fn move_by_word(mut buffer: Buffer) -> Buffer {
    for _ in 0..2_000 {
        buffer.move_word_right(false);
    }
    buffer
}

#[library_benchmark]
#[bench::start(fixture_buffer(0))]
fn move_by_line(mut buffer: Buffer) -> Buffer {
    for _ in 0..2_000 {
        buffer.move_vertical(1, false);
    }
    buffer
}

#[library_benchmark]
#[bench::thousand_edits(edited_buffer())]
fn undo_all(mut buffer: Buffer) -> Buffer {
    while buffer.undo() {}
    buffer
}

library_benchmark_group!(
    name = kernel;
    benchmarks = type_and_delete, move_by_grapheme, move_by_word, move_by_line, undo_all
);

// rustc emits v0-mangled symbols, and Valgrind before 3.19 cannot demangle
// them, so the default `*::__iai_callgrind_wrapper_mod::*` toggle never
// matches on Ubuntu 22.04 and every count reads 0. This pattern matches the
// mangled and the demangled name.
main!(
    config = LibraryBenchmarkConfig::default()
        .tool(Callgrind::with_args(["toggle-collect=*__iai_callgrind_wrapper_mod*"]));
    library_benchmark_groups = kernel
);
