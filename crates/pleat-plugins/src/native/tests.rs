use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::OnceLock;

use pleat_kernel::{Buffer, Selection};

use crate::tests::{MANIFEST, RUN, abc, events, named, sample, sample_grants, services, trusted};
use crate::{
    Digest, Distrust, Kind, Limit, Limits, Manifest, Mode, PluginError, PluginFile, PluginHost,
    Policy, Problem, Quarantine, Settings, Status,
};

#[path = "../../samples/compile.rs"]
mod compile;

/// Next to the test program, so `cargo clean` removes it.
fn folder() -> PathBuf {
    let program = std::env::current_exe().unwrap_or_else(|error| panic!("{error}"));
    let folder = program.with_file_name("pleat-native-tests");
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    folder
}

fn library_path(name: &str) -> PathBuf {
    folder().join(format!("{name}{}", std::env::consts::DLL_SUFFIX))
}

/// The library that `build` writes, built once in this process.
fn built(
    cell: &'static OnceLock<Vec<u8>>,
    name: &str,
    build: impl FnOnce(&Path) -> Result<(), String>,
) -> Vec<u8> {
    let library = cell.get_or_init(|| {
        let path = library_path(name);
        build(&path).unwrap_or_else(|error| panic!("{error}"));
        std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"))
    });
    library.clone()
}

fn source(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn c_sample() -> Vec<u8> {
    static LIBRARY: OnceLock<Vec<u8>> = OnceLock::new();
    built(&LIBRARY, "uppercase-c", |out| {
        compile::c_library(&source("samples/uppercase.c"), out)
    })
}

fn rust_sample() -> Vec<u8> {
    static LIBRARY: OnceLock<Vec<u8>> = OnceLock::new();
    built(&LIBRARY, "uppercase-rust", |out| {
        let output = Process::new("rustc")
            .args([
                "--edition=2024",
                "--crate-type=cdylib",
                "--crate-name=uppercase",
            ])
            .args(["-Cpanic=abort", "-Copt-level=2", "-Cstrip=symbols"])
            .arg(source("samples/uppercase.rs"))
            .arg("-o")
            .arg(out)
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).into_owned())
        }
    })
}

/// `file` with `new` over the bytes after the first `marker`.
fn marked(mut file: Vec<u8>, marker: &str, new: &[u8]) -> Vec<u8> {
    let mut parts = file.windows(marker.len());
    let Some(at) = parts.position(|part| part == marker.as_bytes()) else {
        panic!("no {marker}");
    };
    let at = at + marker.len();
    file[at..at + new.len()].copy_from_slice(new);
    file
}

/// The fixture in one of its modes.
fn fixture(mode: u32) -> Vec<u8> {
    static LIBRARY: OnceLock<Vec<u8>> = OnceLock::new();
    let library = built(&LIBRARY, "fixture", |out| {
        compile::c_library(&source("src/native/fixture.c"), out)
    });
    marked(library, "PLEAT-TEST-MODE=", format!("{mode:02}").as_bytes())
}

/// The plugin's file, written to disk. `name` must be the test's own:
/// Windows knows a loaded library by its path.
fn written(name: &str, bytes: Vec<u8>) -> PluginFile {
    let path = library_path(name);
    std::fs::write(&path, &bytes).unwrap_or_else(|error| panic!("{error}"));
    PluginFile {
        name: name.to_owned(),
        path,
        bytes,
        signature: None,
    }
}

/// A host with one lazy plugin that is trusted as native code.
fn host(file: PluginFile) -> PluginHost {
    let digest = Some(Digest::of(&file.bytes));
    PluginHost::new(vec![file], &Policy::Digest, &Quarantine::default(), |_| {
        Settings {
            mode: Mode::Lazy,
            digest,
            native_trusted: true,
            // Enough for the long case of the WASM sample.
            limits: Limits {
                fuel: 1_000_000_000,
                ..Limits::default()
            },
            grants: sample_grants(),
        }
    })
}

/// The message limit holds for a native plugin too: the edit of mode 41 has
/// 65 bytes.
#[test]
fn a_smaller_message_limit_holds_for_native_code() {
    let run = |message: usize| {
        let file = written(&format!("message-{message}"), fixture(41));
        let digest = Some(Digest::of(&file.bytes));
        let mut host = PluginHost::new(vec![file], &Policy::Digest, &Quarantine::default(), |_| {
            Settings {
                mode: Mode::Lazy,
                digest,
                native_trusted: true,
                limits: Limits {
                    message,
                    ..Limits::default()
                },
                grants: sample_grants(),
            }
        });
        let mut buffer = abc();
        (host.run_command(RUN, &mut buffer), buffer.text())
    };
    assert_eq!(run(75), (Ok(()), "xbc".to_owned()));
    let limit = PluginError::Limit(Limit::Message(64));
    assert_eq!(run(64), (Err(limit), "abc".to_owned()));
}

/// What the command of the fixture in `mode` ends with, and the text of
/// "abc" after it.
fn run_fixture(mode: u32) -> (Result<(), PluginError>, String) {
    let mut host = host(written(&format!("fixture-{mode}"), fixture(mode)));
    assert_eq!(host.diagnostics(), []);
    let mut buffer = abc();
    let result = host.run_command(RUN, &mut buffer);
    assert_eq!(host.engines_created(), 0);
    (result, buffer.text())
}

#[test]
fn the_samples_differ_only_in_their_kind() {
    let wasm = Manifest::from_file(&sample());
    let native = wasm.map(|manifest| Manifest {
        kind: Kind::Native,
        ..manifest
    });
    assert!(native.is_ok());
    assert_eq!(Manifest::from_file(&c_sample()), native);
    assert_eq!(Manifest::from_file(&rust_sample()), native);
}

/// All that a user can see of a run of the sample.
type Seen = (Vec<String>, Result<(), PluginError>, String, Selection, u64);

fn see(file: PluginFile, text: &str, selection: Selection) -> [Seen; 2] {
    let mut buffer = Buffer::from_text(text);
    buffer
        .set_selection(selection)
        .unwrap_or_else(|error| panic!("{error}"));
    let mut host = host(file);
    [0, 1].map(|_| {
        let result = host.run_command(RUN, &mut buffer);
        let commands = host.commands().iter().map(|c| format!("{c:?}")).collect();
        let seen = (
            commands,
            result,
            buffer.text(),
            buffer.selection(),
            buffer.revision(),
        );
        assert_eq!(buffer.undo(), seen.4 != 0 && seen.1.is_ok());
        assert_eq!(buffer.text(), text);
        seen
    })
}

/// AC-012: the same command, with identical observable results.
#[test]
fn the_samples_in_wasm_c_and_rust_do_the_same() {
    let long = "añb".repeat(600_000);
    let end = long.len();
    // A plugin that may not edit fails with the host's own message.
    let denied = |file: Vec<u8>| {
        let old = "\"document.read\", ";
        let parts = file
            .windows(old.len())
            .filter(|part| *part == old.as_bytes());
        assert_eq!(parts.count(), 1);
        marked(file, old, b"\"services.call\"")
    };
    let cases = [
        ("long", long.as_str(), Selection::new(0, end), false),
        ("backwards", "abc مرحبا def", Selection::new(18, 1), false),
        ("nothing", "abc", Selection::new(1, 1), false),
        ("denied", "abc", Selection::new(0, 3), true),
    ];
    for (name, text, selection, deny) in cases {
        let [wasm, c, rust] = [
            ("wasm", sample()),
            ("c", c_sample()),
            ("rust", rust_sample()),
        ]
        .map(|(language, file)| {
            let file = if deny { denied(file) } else { file };
            see(
                written(&format!("same-{name}-{language}"), file),
                text,
                selection,
            )
        });
        assert_eq!(wasm[0].1.is_err(), deny, "{name}");
        assert_eq!(
            wasm[0].2 != text,
            matches!(name, "long" | "backwards"),
            "{name}"
        );
        assert!(wasm == c, "{name}: C differs");
        assert!(wasm == rust, "{name}: Rust differs");
    }
}

/// R-013: a native plugin needs no WASM engine.
#[test]
fn a_native_plugin_creates_no_engine() {
    let mut host = host(written("no-engine", c_sample()));
    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "ABC");
    assert_eq!((host.engines_created(), host.stores_created()), (0, 0));
}

#[test]
fn an_entry_that_breaks_the_abi_does_not_start() {
    let refused = |mode| match run_fixture(mode) {
        (Err(PluginError::Refused(refusal)), _) => Some(refusal.status()),
        _ => None,
    };
    assert_eq!(refused(2), Some(Status::InvalidArgument));
    assert_eq!(refused(3), Some(Status::BadMagic));
    assert_eq!(refused(4), Some(Status::BadVersion));
    assert_eq!(refused(5), Some(Status::BadSize));
    assert_eq!(refused(6), Some(Status::InvalidArgument));
    assert_eq!(refused(9), Some(Status::InvalidArgument));
    let entry = |status| {
        let message = format!("`pleat_plugin_v1_entry` returned error {status}");
        (Err(PluginError::Load(message)), "abc".to_owned())
    };
    assert_eq!(run_fixture(1), entry(-19));
    // It calls a host function before any call exists.
    assert_eq!(run_fixture(7), entry(-7));
    // A table with functions of a later API version is good.
    assert_eq!(run_fixture(8), (Ok(()), "ABC".to_owned()));
}

#[test]
fn a_library_without_the_entry_does_not_start() {
    let name = b"pleat_plugin_v1_entry";
    let mut library = c_sample();
    let count = library
        .windows(name.len())
        .filter(|part| part == name)
        .count();
    assert_ne!(count, 0);
    for at in 0..library.len() - name.len() {
        if library[at..].starts_with(name) {
            library[at] = b'P';
        }
    }
    let result = host(written("no-entry", library)).run_command(RUN, &mut abc());
    assert_eq!(
        result,
        Err(PluginError::MissingExport("pleat_plugin_v1_entry"))
    );
}

/// The edge cases of section 8.4, and the rules of 8.1, 8.2 and 8.8.
#[test]
fn host_functions_check_what_a_library_passes() {
    let invalid = Status::InvalidArgument;
    for (mode, status) in [
        (20, invalid),
        (21, invalid),
        (23, Status::NotFound),
        (24, invalid),
        (26, invalid),
        (27, Status::StaleHandle),
        (28, Status::StaleHandle),
        // On a thread of the plugin's own, with the right handle.
        (29, Status::StaleHandle),
        (30, invalid),
        (34, Status::BufferTooSmall),
        (36, Status::BadLength),
        (38, invalid),
        (39, invalid),
    ] {
        let (result, text) = run_fixture(mode);
        let Err(PluginError::Failed { status: got, .. }) = result else {
            panic!("{mode}: {result:?}");
        };
        assert_eq!((got, text.as_str()), (status.code(), "abc"), "{mode}");
    }
    for mode in [22, 25, 35, 37, 40] {
        assert_eq!(run_fixture(mode), (Ok(()), "abc".to_owned()), "{mode}");
    }
}

#[test]
fn a_native_call_that_fails_changes_nothing() {
    let failed = |status, message: &str| PluginError::Failed {
        status,
        message: message.to_owned(),
    };
    // The control: this edit works.
    assert_eq!(run_fixture(41), (Ok(()), "xbc".to_owned()));
    // The edit had no place for the length of its result.
    assert_eq!(run_fixture(31), (Ok(()), "abc".to_owned()));
    // The plugin returned an error after the edit.
    assert_eq!(run_fixture(32), (Err(failed(-19, "")), "abc".to_owned()));
    // It exhausted the message limit and returned success (section 8.8).
    assert_eq!(
        run_fixture(33),
        (
            Err(PluginError::Limit(Limit::Message(1_000_000))),
            "abc".to_owned()
        )
    );
}

/// Its library stays loaded until Pleat ends, and `activate` runs once. That
/// is one failure, so it does not go into quarantine.
#[test]
fn a_native_plugin_that_fails_to_start_gets_no_second_try() {
    let sentinel = folder().join(format!("second-try-{}", std::process::id()));
    let mut host = host(written("second-try", with_sentinel(fixture(10), &sentinel)));
    let error = PluginError::Failed {
        status: Status::NotFound.code(),
        message: "not today".to_owned(),
    };
    assert_eq!(host.run_command(RUN, &mut abc()), Err(error.clone()));
    assert!(take(&sentinel));
    for _ in 0..3 {
        assert_eq!(host.run_command(RUN, &mut abc()), Err(error.clone()));
        assert!(!take(&sentinel));
    }
    let problems: Vec<_> = host.diagnostics().iter().map(|d| &d.problem).collect();
    assert_eq!(problems, [&Problem::Start(error); 4]);
    assert_eq!(host.commands().len(), 1);
    host.disable("example.upper", &mut Buffer::default());
    assert_eq!(host.commands().len(), 0);
    let unknown = PluginError::UnknownCommand(RUN.to_owned());
    assert_eq!(host.run_command(RUN, &mut abc()), Err(unknown));
}

#[test]
fn a_native_plugin_is_deactivated() {
    let mut host = host(written("deactivated", fixture(11)));
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    host.stop();
    let problems: Vec<_> = host.diagnostics().iter().map(|d| &d.problem).collect();
    let error = PluginError::Failed {
        status: Status::Internal.code(),
        message: String::new(),
    };
    assert_eq!(problems, [&Problem::Stop(error)]);
}

/// Two libraries keep their own state and code.
#[test]
fn two_native_plugins_run_next_to_each_other() {
    let lower = named(&c_sample(), "example.lower");
    let files = vec![
        written("two-upper", fixture(41)),
        written("two-lower", lower),
    ];
    let digests: Vec<_> = files.iter().map(|file| Digest::of(&file.bytes)).collect();
    let mut host = PluginHost::new(files, &Policy::Digest, &Quarantine::default(), |id| {
        Settings {
            mode: Mode::Lazy,
            digest: Some(digests[usize::from(id == "example.lower")]),
            native_trusted: true,
            limits: Limits::default(),
            grants: sample_grants(),
        }
    });
    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "xbc");
    assert_eq!(host.run_command("example.lower.run", &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "XBC");
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "xBC");
}

/// The fixture in `mode`, whose manifest declares `capability` in place of
/// those on documents. The length stays, so the manifest stays whole.
fn with_capability(mode: u32, capability: &str) -> Vec<u8> {
    let old = r#""document.read", "document.edit","#;
    let mut file = fixture(mode);
    let at = file
        .windows(old.len())
        .position(|part| part == old.as_bytes());
    let at = at.unwrap_or_else(|| panic!("no capabilities"));
    let new = format!("{:<1$}", format!("{capability:?},"), old.len());
    file[at..at + old.len()].copy_from_slice(new.as_bytes());
    file
}

/// A host whose plugins, native ones too, are trusted and have started. `name`
/// must be the test's own.
fn started(name: &str, files: &[Vec<u8>]) -> PluginHost {
    let settings = trusted(files, |_| Mode::Eager);
    let files = files.iter().enumerate();
    let files = files.map(|(index, file)| written(&format!("{name}-{index}"), file.clone()));
    let mut host = PluginHost::new(
        files.collect(),
        &Policy::Digest,
        &Quarantine::default(),
        |id| Settings {
            native_trusted: true,
            grants: events::grants(),
            ..settings(id)
        },
    );
    host.start(&mut abc());
    assert_eq!(host.diagnostics(), []);
    host
}

/// An event goes from native code to a WASM plugin, and its own one from
/// there to other native code (AC-018).
#[test]
fn native_and_wasm_plugins_exchange_events() {
    let files = [
        named(&with_capability(43, "events.subscribe"), "example.lower"),
        events::relay("example.aaaaa", "example.upper.said", "example.aaaaa.said"),
        with_capability(42, "events.publish"),
    ];
    let mut host = started("event", &files);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let error = PluginError::Failed {
        status: 1,
        message: r#"{"event":"example.aaaaa.said","payload":{},"source":"example.aaaaa"}"#
            .to_owned(),
    };
    let problem = Problem::Event("example.aaaaa.said".to_owned(), error);
    let problems: Vec<_> = host.diagnostics().iter().map(|d| &d.problem).collect();
    assert_eq!(problems, [&problem]);
    assert_eq!(host.diagnostics()[0].plugin, "example.lower");
}

/// Native code calls a WASM plugin, which calls other native code (AC-018).
#[test]
fn native_and_wasm_plugins_call_each_other() {
    let files = [
        named(&with_capability(45, "services.call"), "example.lower"),
        services::relay("example.aaaaa", "example.upper.echo"),
        with_capability(44, "services.provide"),
    ];
    let mut host = started("service", &files);
    let result = host.run_command("example.lower.run", &mut abc());
    let message =
        r#"{"service":"example.upper.echo","method":"run","params":{},"caller":"example.aaaaa"}"#;
    let error = PluginError::Failed {
        status: 1,
        message: message.to_owned(),
    };
    assert_eq!(result, Err(error));
    assert_eq!(host.diagnostics(), []);
}

/// The fixture with load-time code that creates `sentinel`.
fn with_sentinel(fixture: Vec<u8>, sentinel: &Path) -> Vec<u8> {
    let Some(path) = sentinel.to_str() else {
        panic!("the folder's name is not UTF-8");
    };
    assert!(path.len() < 512);
    marked(fixture, "PLEAT-TEST-FILE=", path.as_bytes())
}

/// Whether the file is there. Removes it.
fn take(sentinel: &Path) -> bool {
    std::fs::remove_file(sentinel).is_ok()
}

/// AC-015 and AC-025: no code of the library runs before the user's trust.
#[test]
fn a_library_loads_only_when_it_is_trusted_as_native_code() {
    let sentinel = folder().join(format!("trust-{}", std::process::id()));
    let file = || written("trust", with_sentinel(fixture(0), &sentinel));
    let digest = Some(Digest::of(&file().bytes));
    let other = Some(Digest::of(b"another file"));
    for (digest, native_trusted, distrust) in [
        (digest, false, Distrust::Native),
        (None, true, Distrust::NoDigest),
        (other, true, Distrust::Modified),
    ] {
        let mut host = PluginHost::new(
            vec![file()],
            &Policy::Digest,
            &Quarantine::default(),
            |_| Settings {
                mode: Mode::Eager,
                digest,
                native_trusted,
                limits: Limits::default(),
                grants: sample_grants(),
            },
        );
        host.start(&mut Buffer::default());
        let unknown = PluginError::UnknownCommand(RUN.to_owned());
        assert_eq!(host.run_command(RUN, &mut abc()), Err(unknown));
        let problems: Vec<_> = host.diagnostics().iter().map(|d| &d.problem).collect();
        assert_eq!(problems, [&Problem::Untrusted(distrust)]);
        assert!(!take(&sentinel), "{distrust}");
    }
    // The control: the same library, trusted, creates the file, but only
    // when it starts.
    let mut host = host(file());
    assert_eq!(host.diagnostics(), []);
    assert_eq!(host.commands().len(), 1);
    assert!(!take(&sentinel));
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert!(take(&sentinel));
}

/// The file changes after the check and before the plugin starts. Linux
/// loads the checked bytes, and Windows refuses the file.
#[test]
fn a_library_that_changes_after_the_check_does_not_load() {
    let sentinel = folder().join(format!("changed-{}", std::process::id()));
    let mut host = host(written("changed", c_sample()));
    written("changed", with_sentinel(fixture(41), &sentinel));
    let mut buffer = abc();
    let result = host.run_command(RUN, &mut buffer);
    assert!(!take(&sentinel));
    if cfg!(windows) {
        let message = "the library changed on disk after Pleat checked it: restart Pleat";
        assert_eq!(result, Err(PluginError::Load(message.to_owned())));
        assert_eq!(buffer.text(), "abc");
    } else {
        assert_eq!(result, Ok(()));
        assert_eq!(buffer.text(), "ABC");
    }
}

/// A file that passes every check of the manifest and is no whole library.
#[test]
fn a_library_that_the_system_refuses_gives_its_reason() {
    let mut library = c_sample();
    // ELF: the program headers' count. PE: the size of the image.
    if cfg!(windows) {
        let header = u32::from_le_bytes([library[60], library[61], library[62], library[63]]);
        let size = header as usize + 24 + 56;
        library[size..size + 4].fill(0);
    } else {
        library[56..58].fill(0);
    }
    let result = host(written("broken", library)).run_command(RUN, &mut abc());
    let Err(PluginError::Load(reason)) = result else {
        panic!("{result:?}");
    };
    assert!(reason.starts_with("the library cannot load: "), "{reason}");
    assert!(reason.len() > "the library cannot load: ".len());
}

#[test]
fn the_golden_manifest_is_the_samples() {
    let json = MANIFEST.replace("\"wasm\"", "\"native\"");
    let length = json.len();
    let library = c_sample();
    assert!(library.windows(length).any(|part| part == json.as_bytes()));
}
