//! The limits of a WASM plugin (R-014): each one fails the call, not Pleat,
//! and leaves the document as it was.

use pleat_kernel::{Buffer, Selection};
use pleat_plugin_api::write_batch;

use super::{ACTIVATE, RUN, abc, failure, host, module, named, named_files, sample, trusted, wasm};
use crate::{
    Limit, Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine, Settings, Status,
};

const FUEL: PluginError = PluginError::Limit(Limit::Fuel(10_000_000));
const MEMORY: PluginError = PluginError::Limit(Limit::Memory(64_000_000));
const TABLES: PluginError = PluginError::Limit(Limit::TableElements(4_096));

/// A host with these plugins, all lazy, within `limits`.
fn limited(files: &[Vec<u8>], limits: Limits) -> PluginHost {
    let settings = trusted(files, |_| Mode::Lazy);
    let settings = |id: &str| Settings {
        limits,
        ..settings(id)
    };
    PluginHost::new(
        named_files(files),
        &Policy::Digest,
        &Quarantine::default(),
        settings,
    )
}

/// The same with only the fuel of a call changed.
pub fn with_fuel(files: &[Vec<u8>], fuel: u64) -> PluginHost {
    let limits = Limits {
        fuel,
        ..Limits::default()
    };
    limited(files, limits)
}

/// A module whose memory and tables are `items`, and whose command runs
/// `invoke`.
fn small(items: &str, invoke: &str) -> Vec<u8> {
    wasm(&format!(
        r#"(module {items}
             (func (export "pleat_activate") (param i64) (result i32) (i32.const 0))
             (func (export "pleat_deactivate") (param i64) (result i32) (i32.const 0))
             (func (export "pleat_invoke") (param i64 i32 i32) (result i32) {invoke}))"#
    ))
}

/// Starts `file` and returns why it did not start, if so.
fn start(file: Vec<u8>) -> Option<PluginError> {
    let files = [file];
    let mut host = PluginHost::new(
        named_files(&files),
        &Policy::Digest,
        &Quarantine::default(),
        trusted(&files, |_| Mode::Eager),
    );
    host.start(&mut Buffer::default());
    host.diagnostics().first().map(|d| match &d.problem {
        Problem::Start(error) => error.clone(),
        other => panic!("{other:?}"),
    })
}

#[test]
fn an_endless_loop_fails_and_the_other_plugins_still_run() {
    let endless = module(
        ACTIVATE,
        "(drop (call $edit (local.get $call))) (loop $l (br $l)) (i32.const 0)",
    );
    assert_eq!(failure(&endless), FUEL);
    let edit = module(ACTIVATE, "(call $edit (local.get $call))");
    let mut host = host(&[endless, named(&edit, "example.lower")]);
    let mut buffer = abc();
    for _ in 0..2 {
        assert_eq!(host.run_command(RUN, &mut buffer), Err(FUEL));
    }
    assert_eq!(host.run_command("example.lower.run", &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "xbc");
}

#[test]
fn activate_and_deactivate_get_a_budget_too() {
    let endless = "(loop $l (br $l)) (i32.const 0)";
    assert_eq!(failure(&module(endless, "(i32.const 0)")), FUEL);
    let text = super::module_text(ACTIVATE, endless, "(i32.const 0)");
    let mut host = host(&[wasm(&text)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    host.stop();
    let problems: Vec<_> = host.diagnostics().iter().map(|d| &d.problem).collect();
    assert_eq!(problems, [&Problem::Stop(FUEL)]);
    assert_eq!(host.commands().len(), 0);
}

#[test]
fn each_call_gets_the_whole_budget() {
    // More than half a budget and less than a whole one, so two calls need
    // more than one budget together.
    let long = "(local $i i32)
        (loop $l
          (local.set $i (i32.add (local.get $i) (i32.const 1)))
          (br_if $l (i32.lt_u (local.get $i) (i32.const 1000000))))
        (i32.const 0)";
    let file = [module(ACTIVATE, long)];
    let half = PluginError::Limit(Limit::Fuel(5_000_000));
    let mut less = with_fuel(&file, 5_000_000);
    assert_eq!(less.run_command(RUN, &mut abc()), Err(half));
    let mut enough = with_fuel(&file, 10_000_000);
    for _ in 0..3 {
        assert_eq!(enough.run_command(RUN, &mut abc()), Ok(()));
    }
}

#[test]
fn memory_has_a_limit() {
    let grow = |pages| format!("(i32.sub (memory.grow (i32.const {pages})) (i32.const 1))");
    let run = |memory: &str, invoke: &str| {
        let text = super::module_text(ACTIVATE, "(i32.const 0)", invoke);
        let text = text.replace("(memory (export \"memory\") 1 20)", memory);
        host(&[wasm(&text)]).run_command(RUN, &mut abc())
    };
    let open = "(memory (export \"memory\") 1)";
    assert_eq!(run(open, &grow(975)), Ok(()));
    assert_eq!(run(open, &grow(976)), Err(MEMORY));
    assert_eq!(run(open, &grow(65_535)), Err(MEMORY));
    // The module's own maximum is no limit of Pleat: `memory.grow` says -1.
    let own = "(memory (export \"memory\") 1 2)";
    assert_eq!(
        run(own, "(i32.add (memory.grow (i32.const 2)) (i32.const 1))"),
        Ok(())
    );
    // What the module asks for at the start.
    let first = |pages| {
        start(small(
            &format!("(memory (export \"memory\") {pages})"),
            "(i32.const 0)",
        ))
    };
    assert_eq!(first(976), None);
    assert_eq!(first(977), Some(MEMORY));
}

#[test]
fn all_tables_together_have_a_limit() {
    let first = |tables: &str| {
        start(small(
            &format!("(memory (export \"memory\") 1) {tables}"),
            "(i32.const 0)",
        ))
    };
    assert_eq!(first("(table 4096 funcref)"), None);
    assert_eq!(first("(table 4097 funcref)"), Some(TABLES));
    assert_eq!(first(&"(table 41 funcref)".repeat(100)), Some(TABLES));
    assert_eq!(first("(table 4000 funcref) (table 96 funcref)"), None);
    assert_eq!(
        first("(table 4000 funcref) (table 97 funcref)"),
        Some(TABLES)
    );
    let run = |count: u32| {
        let text = super::module_text(
            ACTIVATE,
            "(i32.const 0)",
            &format!("(i32.sub (table.grow $t (ref.null func) (i32.const {count})) (i32.const 1))"),
        );
        let text = text.replace("(global $kept", "(table $t 1 funcref) (global $kept");
        host(&[wasm(&text)]).run_command(RUN, &mut abc())
    };
    assert_eq!(run(4_095), Ok(()));
    assert_eq!(run(4_096), Err(TABLES));
}

#[test]
fn endless_recursion_traps() {
    let text = super::module_text(ACTIVATE, "(i32.const 0)", "(call $deep)");
    let text = text.replace(
        "(global $kept",
        "(func $deep (result i32) (i32.add (call $deep) (i32.const 1))) (global $kept",
    );
    let error = failure(&wasm(&text));
    assert!(matches!(error, PluginError::Trap(_)), "{error}");
}

/// Runs `work` as often as `rounds` says. The loop itself needs fewer than
/// 20 units each time.
fn repeated(data: &str, work: &str, rounds: u32) -> Result<(), PluginError> {
    let invoke = format!(
        "(local $i i32)
         (drop (memory.grow (i32.const 19)))
         (loop $l
           {work}
           (local.set $i (i32.add (local.get $i) (i32.const 1)))
           (br_if $l (i32.lt_u (local.get $i) (i32.const {rounds}))))
         (i32.const 0)"
    );
    let text = super::module_text(ACTIVATE, "(i32.const 0)", &invoke);
    let text = text
        .replace(
            "(memory (export \"memory\") 1 20)",
            "(memory (export \"memory\") 20)",
        )
        .replace("(global $kept", &format!("{data} (global $kept"));
    host(&[wasm(&text)]).run_command(RUN, &mut abc())
}

/// A plugin has a stack of its own, so the one of the thread stays small. Only an
/// optimized build can fail here: `cargo test --release -p pleat-plugins limits`.
#[test]
fn many_indirect_calls_need_no_stack_of_the_host() {
    let one = "(table funcref (elem $one)) (func $one (result i32) (i32.const 1))";
    let call = "(drop (call_indirect (result i32) (i32.const 0)))";
    assert_eq!(repeated(one, call, 200_000), Ok(()));
    let branch = "(block $b (result i32 i32)
        (br_table $b $b $b (i32.const 1) (i32.const 2) (local.get $i))) (drop) (drop)";
    assert_eq!(repeated("", branch, 200_000), Ok(()));
}

/// Otherwise a plugin could keep the host busy, or fill its memory with
/// staged edits, within a budget that counts only its own instructions.
#[test]
fn work_of_the_host_uses_fuel() {
    // Each host function costs 100 units.
    let ask = "(drop (call $is_cancelled (local.get $call)))";
    assert_eq!(repeated("", ask, 50_000), Ok(()));
    assert_eq!(repeated("", ask, 100_000), Err(FUEL));
    // A message of 1,000,000 bytes costs 125,000 units, also a refused one.
    let send = "(drop (call $request (local.get $call) (i32.const 0x0201) (i32.const 2000)
        (i32.const 1000000) (i32.const 1000)))";
    assert_eq!(repeated("", send, 79), Ok(()));
    assert_eq!(repeated("", send, 80), Err(FUEL));
    // A batch of 4,096 ranges and its result cost 139,000 units, of which
    // 82,000 are for the ranges.
    let mut range = b"PRNG\x01\0\0\0\x30\0\0\0\0\0\0\0".to_vec();
    for field in [2_u64, 0, 0, 0] {
        range.extend(field.to_le_bytes());
    }
    let batch = write_batch(*b"PRNG", &vec![range; 4_096]);
    let data = format!("(data (i32.const 65536) \"{}\")", quoted(&batch));
    let read = format!(
        "(if (call $request (local.get $call) (i32.const 0x0101) (i32.const 65536)
           (i32.const {}) (i32.const 1000)) (then unreachable))",
        batch.len()
    );
    assert_eq!(repeated(&data, &read, 70), Ok(()));
    assert_eq!(repeated(&data, &read, 73), Err(FUEL));
}

/// The bytes as a string of the WASM text format.
fn quoted(bytes: &[u8]) -> String {
    let bytes: Vec<_> = bytes.iter().map(|byte| format!("\\{byte:02x}")).collect();
    bytes.concat()
}

/// Spans may overlap, so 4,096 entries that share one text of 900,000 bytes
/// would make 3.7 GB of edits out of one message.
#[test]
fn an_edit_pays_for_the_text_of_each_entry() {
    let edit = |entries: u32| {
        let mut bytes = b"PEDT\x01\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        for field in [2_u64, 1, entries.into()] {
            bytes.extend(field.to_le_bytes());
        }
        let text = 40 + 24 * entries;
        for _ in 0..entries {
            bytes.extend([0; 16]);
            bytes.extend(text.to_le_bytes());
            bytes.extend(900_000_u32.to_le_bytes());
        }
        let size = text + 900_000;
        bytes[8..12].copy_from_slice(&size.to_le_bytes());
        // The text is the memory after them, which holds zeros.
        let data = format!("(data (i32.const 65536) \"{}\")", quoted(&bytes));
        let send = format!(
            "(if (call $request (local.get $call) (i32.const 0x0102) (i32.const 65536)
               (i32.const {size}) (i32.const 1000)) (then unreachable))"
        );
        repeated(&data, &send, 1)
    };
    // 112,500 units for each text.
    assert_eq!(edit(80), Ok(()));
    assert_eq!(edit(90), Err(FUEL));
    assert_eq!(edit(4_096), Err(FUEL));
}

/// The host reads 4,096 bytes of a log message and cuts the rest.
#[test]
fn a_long_log_message_costs_what_the_host_reads() {
    let log = "(drop (call $log (local.get $call) (i32.const 1) (i32.const 2000)
        (i32.const 1200000)))";
    assert_eq!(repeated("", log, 10_000), Ok(()));
    assert_eq!(repeated("", log, 17_000), Err(FUEL));
}

/// A table that did not grow for lack of fuel does not count.
#[test]
fn a_failed_growth_does_not_use_up_the_limit() {
    // The first call grows the table and never returns. A later one finds it
    // grown, or grows it now.
    let grow = "(table.grow $t (ref.null func) (i32.const 4000))";
    let invoke = format!(
        "(if (i64.eqz (global.get $kept))
           (then
             (global.set $kept (i64.const 1))
             (drop {grow})
             (loop $l (br $l))))
         (if (result i32) (table.size $t) (then (i32.const 0)) (else {grow}))"
    );
    let text = super::module_text(ACTIVATE, "(i32.const 0)", &invoke);
    let text = text.replace("(global $kept", "(table $t 0 funcref) (global $kept");
    let file = [wasm(&text)];
    // Some of these budgets end inside the first growth. The second call
    // needs less than the first one had, or runs out of fuel too.
    for fuel in (100..1_000).step_by(5) {
        let mut host = with_fuel(&file, fuel);
        for _ in 0..3 {
            let result = host.run_command(RUN, &mut abc());
            let expected = Err(PluginError::Limit(Limit::Fuel(fuel)));
            assert!(result == Ok(()) || result == expected, "{fuel}: {result:?}");
        }
    }
}

/// The message is refused unread, so the fuel that is left does not matter.
#[test]
fn too_long_a_message_is_that_limit_with_little_fuel_too() {
    let send = "(drop (memory.grow (i32.const 19)))
        (drop (call $request (local.get $call) (i32.const 0x0101) (i32.const 0)
          (i32.const 1000001) (i32.const 1000)))
        (i32.const 0)";
    let mut host = with_fuel(&[module(ACTIVATE, send)], 50_000);
    let limit = PluginError::Limit(Limit::Message(1_000_000));
    assert_eq!(host.run_command(RUN, &mut abc()), Err(limit));
}

/// What a plugin registers stays after the call, so it has a limit over all
/// calls.
#[test]
fn the_commands_of_a_plugin_together_have_a_limit() {
    // Its title has 400,000 letters, and each call changes the last letter
    // of the identifier.
    let start = r#"{"point":"command","id":"example.upper.a","title":""#;
    let input = format!("{start}{}\"}}", "x".repeat(400_000));
    let register = format!(
        "(i32.store8 (i32.const {}) (i32.add (i32.const 97) (global.get $calls)))
         (global.set $calls (i32.add (global.get $calls) (i32.const 1)))
         (call $request (local.get $call) (i32.const 0x0201) (i32.const 65536)
           (i32.const {}) (i32.const 1000))",
        65_536 + start.find(".a\"").unwrap_or_default() + 1,
        input.len()
    );
    let text = super::module_text(ACTIVATE, "(i32.const 0)", &register);
    let data = format!(
        "(data (i32.const 65536) \"{}\") (global $calls (mut i32) (i32.const 0)) (global $kept",
        quoted(input.as_bytes())
    );
    let text = text.replace("(global $kept", &data).replace(
        "(memory (export \"memory\") 1 20)",
        "(memory (export \"memory\") 20)",
    );
    let mut host = host(&[wasm(&text)]);
    for commands in [2, 3] {
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        assert_eq!(host.commands().len(), commands);
    }
    match host.run_command(RUN, &mut abc()) {
        Err(PluginError::Failed { status, .. }) => {
            assert_eq!(status, Status::LimitExceeded.code());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(host.commands().len(), 3);
}

#[test]
fn a_plugin_ends_at_the_message_that_is_too_long() {
    let send = "(drop (memory.grow (i32.const 19)))
        (drop (call $request (local.get $call) (i32.const 0x0101) (i32.const 0)
          (i32.const 1000001) (i32.const 1000)))
        (loop $on (br $on))
        (i32.const 0)";
    let mut host = with_fuel(&[module(ACTIVATE, send)], 50_000);
    let limit = PluginError::Limit(Limit::Message(1_000_000));
    assert_eq!(host.run_command(RUN, &mut abc()), Err(limit));
}

#[test]
fn a_smaller_message_limit_holds() {
    let limits = Limits {
        message: 64,
        ..Limits::default()
    };
    // The edit has 65 bytes.
    let edit = module(ACTIVATE, "(call $edit (local.get $call))");
    let mut host = limited(&[edit], limits);
    assert_eq!(
        host.run_command(RUN, &mut abc()),
        Err(PluginError::Limit(Limit::Message(64)))
    );
}

#[test]
fn the_sample_stops_at_the_budget_in_a_long_selection() {
    let text = "abcd".repeat(500_000);
    let run = |fuel| {
        let mut buffer = Buffer::from_text(&text);
        buffer
            .set_selection(Selection::new(0, text.len()))
            .unwrap_or_else(|error| panic!("{error}"));
        let result = with_fuel(&[sample()], fuel).run_command(RUN, &mut buffer);
        (result, buffer.text())
    };
    assert_eq!(run(10_000_000), (Err(FUEL), text.clone()));
    assert_eq!(run(100_000_000), (Ok(()), text.to_uppercase()));
}
