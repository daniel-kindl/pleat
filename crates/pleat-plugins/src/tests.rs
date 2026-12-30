use std::path::PathBuf;

use pleat_kernel::{Buffer, Selection};

use crate::manifest_section::{blob, with_section};
use crate::{
    Command, Digest, Grants, Limit, Limits, Mode, PluginError, PluginFile, PluginHost, Policy,
    Problem, Quarantine, Settings, Status,
};

/// The golden manifest of the ABI document, which the sample carries.
pub const MANIFEST: &str = include_str!("../../../docs/abi/golden/manifest.json");
/// The sample's command.
pub const RUN: &str = "example.upper.run";

/// The compiled module, with the sample's manifest.
fn wasm(text: &str) -> Vec<u8> {
    wasm_with(text, MANIFEST)
}

/// The compiled module, with `manifest`.
fn wasm_with(text: &str, manifest: &str) -> Vec<u8> {
    let wasm = wat::parse_str(text).unwrap_or_else(|error| panic!("{error}"));
    with_section(wasm, &blob(manifest))
}

pub fn sample() -> Vec<u8> {
    wasm(include_str!("../samples/uppercase.wat"))
}

/// Registers the command `example.upper.run`.
pub const ACTIVATE: &str = "(call $request (local.get $call) (i32.const 0x0201)
    (i32.const 0) (i32.const 60) (i32.const 1000))";

/// A module with every import and export of the ABI. The input of
/// `register` is at 0, and an edit that puts `x` for the first byte of the
/// document at 128, whose handle `invoke` fills in first.
fn module(activate: &str, invoke: &str) -> Vec<u8> {
    wasm(&module_text(activate, "(i32.const 0)", invoke))
}

pub fn module_text(activate: &str, deactivate: &str, invoke: &str) -> String {
    let register = format!(r#"{{"point":"command","id":"{RUN}","title":"Upper"}}"#);
    assert_eq!(register.len(), 60);
    let register = register.replace('"', "\\\"");
    format!(
        r#"(module
             (import "pleat_v1" "input_read"
               (func $input_read (param i64 i32 i32 i32 i32) (result i32)))
             (import "pleat_v1" "output_write"
               (func $output_write (param i64 i32 i32) (result i32)))
             (import "pleat_v1" "error_set"
               (func $error_set (param i64 i32 i32) (result i32)))
             (import "pleat_v1" "error_get"
               (func $error_get (param i64 i32 i32 i32) (result i32)))
             (import "pleat_v1" "is_cancelled"
               (func $is_cancelled (param i64) (result i32)))
             (import "pleat_v1" "log"
               (func $log (param i64 i32 i32 i32) (result i32)))
             (import "pleat_v1" "request"
               (func $request (param i64 i32 i32 i32 i32) (result i32)))
             (import "pleat_v1" "result_read"
               (func $result_read (param i64 i32 i32 i32 i32) (result i32)))
             (memory (export "memory") 1 20)
             (data (i32.const 0) "{register}")
             (data (i32.const 128)
               "PEDT\01\00\00\00\41\00\00\00\00\00\00\00"
               "\00\00\00\00\00\00\00\00\01\00\00\00\00\00\00\00"
               "\01\00\00\00\00\00\00\00"
               "\00\00\00\00\00\00\00\00\01\00\00\00\00\00\00\00"
               "\40\00\00\00\01\00\00\00x")
             (global $kept (mut i64) (i64.const 0))
             (func $edit (param $call i64) (result i32)
               (drop (call $input_read (local.get $call) (i32.const 16)
                 (i32.const 144) (i32.const 8) (i32.const 1000)))
               (call $request (local.get $call) (i32.const 0x0102)
                 (i32.const 128) (i32.const 65) (i32.const 1000)))
             (func (export "pleat_activate") (param $call i64) (result i32)
               {activate})
             (func (export "pleat_deactivate") (param $call i64) (result i32)
               {deactivate})
             (func (export "pleat_invoke")
               (param $call i64) (param $kind i32) (param $length i32) (result i32)
               {invoke}))"#
    )
}

/// `file` with another plugin identifier of the same length in its manifest
/// and its data.
pub fn named(file: &[u8], id: &str) -> Vec<u8> {
    let old = b"example.upper";
    assert_eq!(id.len(), old.len());
    let mut file = file.to_vec();
    for at in 0..file.len() - old.len() {
        if file[at..].starts_with(old) {
            file[at..at + old.len()].copy_from_slice(id.as_bytes());
        }
    }
    file
}

/// "abc" with the selection covering it.
pub fn abc() -> Buffer {
    let mut buffer = Buffer::from_text("abc");
    buffer
        .set_selection(Selection::new(0, 3))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
}

/// A host with these plugins, all lazy, none started.
fn host(files: &[Vec<u8>]) -> PluginHost {
    host_with(files, |_| Mode::Lazy)
}

fn host_with(files: &[Vec<u8>], mode: impl Fn(&str) -> Mode) -> PluginHost {
    let settings = trusted(files, mode);
    PluginHost::new(
        named_files(files),
        &Policy::Digest,
        &Quarantine::default(),
        settings,
    )
}

/// The files with the names `0.wasm`, `1.wasm` and so on.
pub fn named_files(files: &[Vec<u8>]) -> Vec<PluginFile> {
    let files = files.iter().enumerate().map(|(index, bytes)| PluginFile {
        name: format!("{index}.wasm"),
        path: PathBuf::new(),
        bytes: bytes.clone(),
        signature: None,
    });
    files.collect()
}

/// What the sample needs.
pub fn sample_grants() -> Grants {
    let names = ["document.read", "document.edit", "commands.register"];
    Grants::new(names).unwrap_or_else(|error| panic!("{error}"))
}

/// Settings with the right digest for each file.
pub fn trusted(files: &[Vec<u8>], mode: impl Fn(&str) -> Mode) -> impl Fn(&str) -> Settings {
    move |id| {
        // How a manifest begins; a dependency has its identifier elsewhere.
        // A plugin in C has it on one line.
        let quoted = ["\n ", ""].map(|line| format!("{{{line} \"id\": \"{id}\","));
        let has_id = |file: &&Vec<u8>| {
            quoted.iter().any(|quoted| {
                let mut parts = file.windows(quoted.len());
                parts.any(|part| part == quoted.as_bytes())
            })
        };
        Settings {
            mode: mode(id),
            digest: files.iter().find(has_id).map(|file| Digest::of(file)),
            native_trusted: false,
            limits: Limits::default(),
            grants: sample_grants(),
        }
    }
}

/// Runs the command of `file` on "abc" and returns the error; the buffer
/// must not change.
fn failure(file: &[u8]) -> PluginError {
    let mut host = host(&[file.to_vec()]);
    let mut buffer = abc();
    let Err(error) = host.run_command(RUN, &mut buffer) else {
        panic!("the plugin succeeded");
    };
    assert_eq!(buffer.text(), "abc");
    assert_eq!(buffer.selection(), Selection::new(0, 3));
    assert_eq!(buffer.revision(), 0);
    assert!(!buffer.can_undo());
    error
}

/// The status that `invoke` returns.
fn returned(invoke: &str) -> Option<i32> {
    match host(&[module(ACTIVATE, invoke)]).run_command(RUN, &mut abc()) {
        Ok(()) => Some(0),
        Err(PluginError::Failed { status, .. }) => Some(status),
        Err(_) => None,
    }
}

#[test]
fn a_plugin_that_configuration_does_not_name_does_not_run() {
    let files = [sample(), named(&sample(), "example.other")];
    let settings = trusted(&files, |_| Mode::Eager);
    let named = |id: &str| (id != "example.upper").then(|| settings(id));
    let quarantine = Quarantine::default();
    let mut host = PluginHost::new(named_files(&files), &Policy::Digest, &quarantine, named);
    host.start(&mut abc());
    let [diagnostic] = host.diagnostics() else {
        panic!("{host:?}");
    };
    assert_eq!(diagnostic.plugin, "example.upper");
    assert_eq!(
        diagnostic.problem,
        Problem::NotConfigured(Digest::of(&files[0]))
    );
    assert_eq!(host.stores_created(), 1);
}

#[test]
fn the_sample_uppercases_the_selection_in_one_undo_step() {
    let mut host = host(&[sample()]);
    let command = Command {
        id: RUN.to_owned(),
        title: "Upper case selection".to_owned(),
        shortcut: Some("ctrl+shift+u".to_owned()),
    };
    // The manifest names no shortcut.
    let listed = Command {
        shortcut: None,
        ..command.clone()
    };
    let mut buffer = Buffer::from_text("x abc \u{e9}\0 abc");
    // Backward, so the anchor is the end.
    let selection = Selection::new(9, 2);
    buffer
        .set_selection(selection)
        .unwrap_or_else(|error| panic!("{error}"));
    // Listed from the manifest first, and then as registered.
    for listed in [&listed, &command] {
        let (text, revision) = ("x ABC \u{e9}\0 abc", 1);
        assert_eq!(host.commands(), [listed]);
        assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
        assert_eq!(buffer.text(), text);
        assert_eq!(buffer.selection(), selection);
        // The second run finds nothing to change.
        assert_eq!(buffer.revision(), revision);
    }
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "x abc \u{e9}\0 abc");
    assert!(!buffer.can_undo());
}

#[test]
fn the_sample_uppercases_more_than_one_message_in_one_undo_step() {
    let text = "ab\u{65e5}".repeat(500_000);
    let mut buffer = Buffer::from_text(&text);
    buffer
        .set_selection(Selection::new(0, text.len()))
        .unwrap_or_else(|error| panic!("{error}"));
    // More than the default budget: the limits have their own tests.
    let mut host = limits::with_fuel(&[sample()], 1_000_000_000);
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "AB\u{65e5}".repeat(500_000));
    assert_eq!(buffer.revision(), 1);
    assert!(buffer.undo());
    assert_eq!(buffer.text(), text);
    assert!(!buffer.can_undo());
}

#[test]
fn a_call_that_fails_after_an_edit_leaves_the_buffer_unchanged() {
    // The same edit is made if the call succeeds.
    assert_eq!(returned("(call $edit (local.get $call))"), Some(0));
    let trap = failure(&module(
        ACTIVATE,
        "(drop (call $edit (local.get $call))) unreachable",
    ));
    assert!(matches!(trap, PluginError::Trap(_)), "{trap}");
    for status in [-19, 1] {
        let error = failure(&module(
            ACTIVATE,
            &format!(
                "(drop (call $edit (local.get $call)))
                 (drop (call $error_set (local.get $call) (i32.const 2) (i32.const 5)))
                 (i32.const {status})"
            ),
        ));
        let message = "point".to_owned();
        assert_eq!(error, PluginError::Failed { status, message });
    }
    // An input over the message limit traps, whatever the plugin does next.
    let limit = failure(&module(
        ACTIVATE,
        "(drop (call $edit (local.get $call)))
         (drop (memory.grow (i32.const 16)))
         (drop (call $request (local.get $call) (i32.const 0x0101) (i32.const 0)
           (i32.const 1000001) (i32.const 1000)))
         (i32.const 0)",
    ));
    assert_eq!(limit, PluginError::Limit(Limit::Message(1_000_000)));
}

#[test]
fn a_plugin_whose_activation_fails_has_not_started() {
    for (activate, expected) in [
        ("unreachable", None),
        // It registers its command first.
        ("(drop CALL) (i32.const -19)", Some(-19)),
    ] {
        let mut host = host(&[module(&activate.replace("CALL", ACTIVATE), "(i32.const 0)")]);
        // Each try gets a new instance.
        for stores in 1..3 {
            match (host.run_command(RUN, &mut abc()), expected) {
                (Err(PluginError::Trap(_)), None) => {}
                (Err(PluginError::Failed { status, .. }), Some(expected)) => {
                    assert_eq!(status, expected);
                }
                (other, _) => panic!("{other:?}"),
            }
            assert_eq!(host.stores_created(), stores);
            assert_eq!(host.registered(), Vec::<String>::new());
            assert_eq!(host.diagnostics().len(), stores);
        }
    }
}

#[test]
fn places_outside_the_memory_are_refused() {
    let bad = Status::BadLength.code();
    // The last byte of the memory is at 65,535.
    for (call, expected) in [
        (
            "(call $input_read (local.get $call) (i32.const 0) (i32.const 65528) (i32.const 8) (i32.const 1000))",
            0,
        ),
        (
            "(call $input_read (local.get $call) (i32.const 0) (i32.const 65529) (i32.const 8) (i32.const 1000))",
            bad,
        ),
        (
            "(call $input_read (local.get $call) (i32.const 0) (i32.const 0) (i32.const -1) (i32.const 1000))",
            bad,
        ),
        (
            "(call $input_read (local.get $call) (i32.const 0) (i32.const 0) (i32.const 8) (i32.const 65532))",
            0,
        ),
        (
            "(call $input_read (local.get $call) (i32.const 0) (i32.const 0) (i32.const 8) (i32.const 65533))",
            bad,
        ),
        (
            "(call $input_read (local.get $call) (i32.const 0) (i32.const 0) (i32.const 8) (i32.const -1))",
            bad,
        ),
        (
            "(call $output_write (local.get $call) (i32.const -1) (i32.const 2))",
            bad,
        ),
        (
            "(call $error_set (local.get $call) (i32.const 65536) (i32.const 1))",
            bad,
        ),
        (
            "(call $error_set (local.get $call) (i32.const 65536) (i32.const 0))",
            0,
        ),
        (
            "(call $error_get (local.get $call) (i32.const 65530) (i32.const 7) (i32.const 1000))",
            bad,
        ),
        (
            "(call $log (local.get $call) (i32.const 1) (i32.const 65535) (i32.const 2))",
            bad,
        ),
        (
            "(call $request (local.get $call) (i32.const 0x0101) (i32.const 65535) (i32.const 2) (i32.const 1000))",
            bad,
        ),
        (
            "(call $result_read (local.get $call) (i32.const 0) (i32.const 65535) (i32.const 2) (i32.const 1000))",
            bad,
        ),
    ] {
        assert_eq!(returned(call), Some(expected), "{call}");
    }
    // A request whose length has no place is not made.
    let edit = "(drop (call $input_read (local.get $call) (i32.const 16)
           (i32.const 144) (i32.const 8) (i32.const 1000)))
         (drop (call $request (local.get $call) (i32.const 0x0102)
           (i32.const 128) (i32.const 65) (i32.const 65533)))
         (i32.const 0)";
    let mut host = host(&[module(ACTIVATE, edit)]);
    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "abc");
}

#[test]
fn host_functions_report_lengths_and_statuses() {
    // The command record is 81 bytes: 64 and the identifier.
    let input = "(drop (call $input_read (local.get $call) (i32.const 0)
           (i32.const 2000) (i32.const 200) (i32.const 1000)))
         (i32.sub (local.get $length) (i32.load (i32.const 1000)))";
    assert_eq!(returned(input), Some(0));
    assert_eq!(returned("(local.get $length)"), Some(81));
    assert_eq!(returned("(call $is_cancelled (local.get $call))"), Some(0));
    // A message that does not fit gives its length: "the range has a bad
    // size".
    let fail = "(drop (call $request (local.get $call) (i32.const 0x0101)
        (i32.const 0) (i32.const 0) (i32.const 1000)))";
    let get = "(call $error_get (local.get $call) (i32.const 2000) (i32.const 3)
        (i32.const 1000))";
    assert_eq!(
        returned(&format!("{fail} {get}")),
        Some(Status::BufferTooSmall.code())
    );
    assert_eq!(
        returned(&format!("{fail} (drop {get}) (i32.load (i32.const 1000))")),
        Some(24)
    );
    let exact = get.replace("(i32.const 3)", "(i32.const 24)");
    assert_eq!(returned(&format!("{fail} {exact}")), Some(0));
    // Nothing of it is there.
    assert_eq!(
        returned(&format!("{fail} (drop {get}) (i32.load (i32.const 2000))")),
        Some(0)
    );
    // A buffer that is too small for the input gets what fits: "PC" of the
    // command record's "PCMD", and nothing after it.
    let part = "(drop (call $input_read (local.get $call) (i32.const 0)
        (i32.const 2000) (i32.const 2) (i32.const 1000)))";
    assert_eq!(
        returned(&format!("{part} (i32.load (i32.const 1000))")),
        Some(2)
    );
    assert_eq!(
        returned(&format!("{part} (i32.load (i32.const 2000))")),
        Some(i32::from_le_bytes(*b"PC\0\0"))
    );
}

#[test]
fn a_request_outside_the_memory_is_a_failed_request() {
    // It forgets the result of the request before it and has a message.
    let good = "(drop (call $edit (local.get $call)))";
    let result = "(call $result_read (local.get $call) (i32.const 0)
        (i32.const 2000) (i32.const 32) (i32.const 1000))";
    assert_eq!(returned(&format!("{good} {result}")), Some(0));
    for (at, out, length) in [
        // "2 bytes at 65535 are outside the memory"
        (65_535, 1_000, 39),
        // "4 bytes at 65533 are outside the memory"
        (0, 65_533, 39),
    ] {
        let bad = format!(
            "{good} (drop (call $request (local.get $call) (i32.const 0x0101)
               (i32.const {at}) (i32.const 2) (i32.const {out})))"
        );
        assert_eq!(
            returned(&format!("{bad} {result}")),
            Some(Status::NotFound.code())
        );
        let message = "(drop (call $error_get (local.get $call) (i32.const 2000)
            (i32.const 100) (i32.const 1000))) (i32.load (i32.const 1000))";
        assert_eq!(returned(&format!("{bad} {message}")), Some(length));
    }
}

#[test]
fn a_kept_handle_is_stale_in_the_next_call() {
    let stale = Status::StaleHandle.code();
    let keep = format!("(global.set $kept (local.get $call)) {ACTIVATE}");
    let mut host = host(&[module(&keep, "(call $is_cancelled (global.get $kept))")]);
    match host.run_command(RUN, &mut abc()) {
        Err(PluginError::Failed { status, .. }) => assert_eq!(status, stale),
        other => panic!("{other:?}"),
    }
}

/// Edits the document of the first call: later calls keep its handle.
const EDIT_FIRST_DOCUMENT: &str = "
    (if (i64.eqz (global.get $kept))
      (then
        (drop (call $input_read (local.get $call) (i32.const 16)
          (i32.const 144) (i32.const 8) (i32.const 1000)))
        (global.set $kept (i64.load (i32.const 144)))))
    (call $request (local.get $call) (i32.const 0x0102)
      (i32.const 128) (i32.const 65) (i32.const 1000))";

#[test]
fn a_document_handle_lasts_until_the_document_closes() {
    let mut host = host(&[module(ACTIVATE, EDIT_FIRST_DOCUMENT)]);
    // Both buffers are at revision 0 when they are edited, so only the
    // handle can tell the documents apart.
    for _ in 0..2 {
        let mut buffer = abc();
        assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
        assert_eq!(buffer.text(), "xbc");
    }
    host.close_document();
    let mut buffer = abc();
    match host.run_command(RUN, &mut buffer) {
        Err(PluginError::Failed { status, .. }) => {
            assert_eq!(status, Status::StaleHandle.code());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(buffer.text(), "abc");
}

#[test]
fn each_plugin_gets_its_own_handle_of_the_document() {
    let edit = module(ACTIVATE, "(call $edit (local.get $call))");
    // Two plugins with one identifier would block each other.
    let mut host = host(&[edit.clone(), named(&edit, "example.lower")]);
    for command in [RUN, "example.lower.run"] {
        assert_eq!(host.run_command(command, &mut abc()), Ok(()));
    }
    let active = host.plugins.iter().filter_map(crate::Plugin::active);
    let handles: Vec<_> = active.map(|active| active.document).collect();
    assert!(handles[0].is_some() && handles[1].is_some());
    assert_ne!(handles[0], handles[1]);
    // Both run in one engine, each in its own store.
    assert_eq!((host.engines_created(), host.stores_created()), (1, 2));
}

#[test]
fn a_refused_plugin_loads_nothing() {
    // The module itself is good: only its manifest is for another version.
    let sample = wat::parse_str(include_str!("../samples/uppercase.wat"))
        .unwrap_or_else(|error| panic!("{error}"));
    let other_api = MANIFEST.replace(r#""api": "0.4""#, r#""api": "0.1""#);
    for (file, status) in [
        (sample.clone(), Status::InvalidArgument),
        (
            with_section(sample, &blob(&other_api)),
            Status::Incompatible,
        ),
    ] {
        let mut host = host(&[file]);
        match host.diagnostics() {
            [diagnostic] => {
                assert_eq!(diagnostic.plugin, "0.wasm");
                match &diagnostic.problem {
                    Problem::Refused(refusal) => assert_eq!(refusal.status(), status),
                    other => panic!("{other:?}"),
                }
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            host.run_command(RUN, &mut abc()),
            Err(PluginError::UnknownCommand(RUN.to_owned()))
        );
        assert_eq!((host.engines_created(), host.stores_created()), (0, 0));
    }
}

#[test]
fn an_invalid_module_does_not_load() {
    // A good manifest, but a type section that is cut off inside.
    let cut = with_section(b"\0asm\x01\0\0\0\x01\x01\x05".to_vec(), &blob(MANIFEST));
    let good = "(memory (export \"memory\") 1)";
    for file in [
        cut,
        // Code that would run before `activate`, and a second memory.
        wasm(&format!("(module {good} (func $start) (start $start))")),
        wasm(&format!("(module {good} (memory 1))")),
    ] {
        let error = failure(&file);
        assert!(matches!(error, PluginError::Load(_)), "{error}");
    }
}

#[test]
fn an_import_that_the_abi_does_not_name_is_refused() {
    for import in [
        r#""wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32))"#,
        r#""pleat_v1" "document_read" (func (param i64) (result i32))"#,
        r#""env" "is_cancelled" (func (param i64) (result i32))"#,
        // The right name with another type.
        r#""pleat_v1" "is_cancelled" (func (param i32) (result i32))"#,
        r#""pleat_v1" "is_cancelled" (func (param i64) (result i64))"#,
        r#""pleat_v1" "is_cancelled" (memory 1)"#,
    ] {
        let name = import.split('"').nth(3).unwrap_or_default();
        match failure(&wasm(&format!("(module (import {import}))"))) {
            PluginError::Refused(refusal) => {
                assert_eq!(refusal.status(), Status::Incompatible);
                assert!(refusal.to_string().contains(name), "{refusal}");
            }
            other => panic!("{other}"),
        }
    }
}

#[test]
fn every_export_of_the_abi_is_required() {
    let exports = [
        ("memory", r#"(memory (export "memory") 1)"#),
        (
            "pleat_activate",
            r#"(func (export "pleat_activate") (param i64) (result i32) i32.const 0)"#,
        ),
        (
            "pleat_deactivate",
            r#"(func (export "pleat_deactivate") (param i64) (result i32) i32.const 0)"#,
        ),
        (
            "pleat_invoke",
            r#"(func (export "pleat_invoke") (param i64 i32 i32) (result i32) i32.const 0)"#,
        ),
    ];
    for (missing, _) in exports {
        let others = |replacement: &str| {
            let kept = exports.iter().filter(|(name, _)| *name != missing);
            let kept: String = kept.map(|(_, text)| *text).collect();
            wasm(&format!("(module {kept} {replacement})"))
        };
        assert_eq!(failure(&others("")), PluginError::MissingExport(missing));
        let wrong = format!(r#"(func (export "{missing}") (param i32) (result i32) i32.const 0)"#);
        assert_eq!(
            failure(&others(&wrong)),
            PluginError::MissingExport(missing)
        );
    }
}

#[test]
fn an_unknown_command_is_rejected() {
    let mut host = host(&[sample()]);
    let mut buffer = abc();
    let unknown = "example.upper.stop";
    assert_eq!(
        host.run_command(unknown, &mut buffer),
        Err(PluginError::UnknownCommand(unknown.to_owned()))
    );
    assert_eq!(buffer.text(), "abc");
    assert_eq!(host.plugin_of(unknown), Some("example.upper"));
    assert_eq!(host.plugin_of("example.uppercase.run"), None);
}

mod capabilities;
mod damage;
mod errors;
pub mod events;
mod file_types;
pub mod folders;
mod highlighters;
mod jobs;
pub mod lifecycle;
mod limits;
mod lines;
mod metrics;
mod parts;
mod quarantine;
mod renderers;
mod restart;
pub mod services;
mod settings;
mod storage;
pub mod surfaces;
mod themes;
mod transforms;
mod workspaces;
