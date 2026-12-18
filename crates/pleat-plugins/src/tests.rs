use pleat_kernel::{Buffer, Selection};

use crate::{PluginError, Runtime, WasmiRuntime, run_on_selection};

fn wasm(text: &str) -> Vec<u8> {
    wat::parse_str(text).unwrap_or_else(|error| panic!("{error}"))
}

fn sample() -> Vec<u8> {
    wasm(include_str!("../samples/uppercase.wat"))
}

/// A module with the prototype exports whose `run` body is `body`; `alloc`
/// returns 1024.
fn module(body: &str) -> Vec<u8> {
    wasm(&format!(
        r#"(module
             (memory (export "memory") 1)
             (func (export "alloc") (param i32) (result i32) i32.const 1024)
             (func (export "run") (param $ptr i32) (param $len i32) (result i64)
               {body}))"#
    ))
}

/// "abc" with the selection covering it.
fn abc() -> Buffer {
    let mut buffer = Buffer::from_text("abc");
    buffer
        .set_selection(Selection::new(0, 3))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
}

/// Runs `wasm` on "abc" and returns the error; the buffer must not change.
fn failure(wasm: &[u8]) -> PluginError {
    let mut runtime = WasmiRuntime::new();
    let mut buffer = abc();
    let result = runtime
        .load(wasm)
        .and_then(|plugin| run_on_selection(&mut buffer, &mut runtime, plugin));
    let Err(error) = result else {
        panic!("the plugin succeeded");
    };
    assert_eq!(buffer.text(), "abc");
    assert_eq!(buffer.selection(), Selection::new(0, 3));
    assert_eq!(buffer.revision(), 0);
    assert!(!buffer.can_undo());
    error
}

#[test]
fn sample_plugin_uppercases_the_selection_in_one_undo_step() {
    let mut runtime = WasmiRuntime::new();
    let plugin = runtime
        .load(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = abc();
    run_on_selection(&mut buffer, &mut runtime, plugin).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(buffer.text(), "ABC");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "abc");
    assert!(!buffer.can_undo());
}

#[test]
fn plugin_runs_only_on_the_selection_and_keeps_other_text() {
    let mut runtime = WasmiRuntime::new();
    let plugin = runtime
        .load(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = Buffer::from_text("x abc é");
    buffer
        .set_selection(Selection::new(5, 2))
        .unwrap_or_else(|error| panic!("{error}"));
    run_on_selection(&mut buffer, &mut runtime, plugin).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(buffer.text(), "x ABC é");
}

#[test]
fn trapping_plugin_leaves_the_buffer_unchanged() {
    // The plugin writes its output first, then traps: nothing may reach the
    // buffer.
    let error = failure(&module(
        "(i32.store8 (local.get $ptr) (i32.const 65)) unreachable",
    ));
    assert!(matches!(error, PluginError::Trap(_)), "{error}");
}

#[test]
fn engine_is_created_only_when_the_first_plugin_loads() {
    let mut runtime = WasmiRuntime::new();
    assert_eq!(runtime.engines_created(), 0);
    runtime
        .load(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    runtime
        .load(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(runtime.engines_created(), 1);
}

#[test]
fn invalid_module_is_rejected() {
    let error = failure(b"\0asm but not really");
    assert!(matches!(error, PluginError::Load(_)), "{error}");
}

#[test]
fn module_with_imports_is_rejected() {
    // Plugins get no host functions and no WASI in the prototype.
    let error = failure(&wasm(
        r#"(module (import "wasi_snapshot_preview1" "fd_write"
             (func (param i32 i32 i32 i32) (result i32))))"#,
    ));
    assert!(matches!(error, PluginError::Load(_)), "{error}");
}

#[test]
fn missing_exports_are_rejected() {
    let no_memory = wasm(
        r#"(module
             (func (export "alloc") (param i32) (result i32) i32.const 0)
             (func (export "run") (param i32 i32) (result i64) i64.const 0))"#,
    );
    assert_eq!(failure(&no_memory), PluginError::MissingExport("memory"));
    let no_run = wasm(
        r#"(module
             (memory (export "memory") 1)
             (func (export "alloc") (param i32) (result i32) i32.const 0))"#,
    );
    assert_eq!(failure(&no_run), PluginError::MissingExport("run"));
    let wrong_type = wasm(
        r#"(module
             (memory (export "memory") 1)
             (func (export "alloc") (param i32) (result i32) i32.const 0)
             (func (export "run") (param i32 i32) (result i32) i32.const 0))"#,
    );
    assert_eq!(failure(&wrong_type), PluginError::MissingExport("run"));
}

#[test]
fn input_outside_memory_is_rejected() {
    let error = failure(&wasm(
        r#"(module
             (memory (export "memory") 1)
             (func (export "alloc") (param i32) (result i32) i32.const 65534)
             (func (export "run") (param i32 i32) (result i64) i64.const 0))"#,
    ));
    assert_eq!(error, PluginError::OutOfBounds);
}

#[test]
fn output_outside_memory_is_rejected() {
    // Pointer 65,535 with length 2 ends one byte past the 64 KiB memory; a
    // huge length must fail before the host allocates anything.
    let past_end = failure(&module("i64.const 0x0000_FFFF_0000_0002"));
    assert_eq!(past_end, PluginError::OutOfBounds);
    let huge = failure(&module("i64.const 0x0000_0000_FFFF_FFFF"));
    assert_eq!(huge, PluginError::OutOfBounds);
}

#[test]
fn output_that_is_not_utf8_is_rejected() {
    let error = failure(&module(
        "(i32.store8 (local.get $ptr) (i32.const 0xFF))
         (i64.or (i64.shl (i64.extend_i32_u (local.get $ptr)) (i64.const 32))
                 (i64.const 1))",
    ));
    assert_eq!(error, PluginError::InvalidUtf8);
}

#[test]
fn unknown_plugin_is_rejected() {
    let mut first = WasmiRuntime::new();
    let plugin = first
        .load(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    // The second runtime has its own plugin at the same index, so only the
    // runtime identity can reject the first runtime's id.
    let mut second = WasmiRuntime::new();
    second
        .load(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = abc();
    let error = run_on_selection(&mut buffer, &mut second, plugin);
    assert_eq!(error, Err(PluginError::UnknownPlugin));
    assert_eq!(buffer.text(), "abc");
}
