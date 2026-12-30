use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::OnceLock;

use pleat_kernel::{Buffer, Selection};

use crate::section::{Target, manifest_json};
use crate::tests::folders::Place;
use crate::tests::{MANIFEST, RUN, abc, events, named, sample, sample_grants, services, trusted};
use crate::{
    Did, Digest, Distrust, Grants, JobCall, Kind, Limit, Limits, Manifest, Mode, NodeKind,
    PartAnswer, Parts, PluginError, PluginFile, PluginHost, Policy, Problem, Quarantine,
    RenderReason, Settings, Status, Trigger, ViewMode,
};

#[path = "../../samples/compile.rs"]
mod compile;
mod points;
mod search;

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
        compile::c_library(&source(C_EXAMPLE), out)
    })
}

/// The same source as a WASM module.
fn c_wasm_sample() -> Vec<u8> {
    static MODULE: OnceLock<Vec<u8>> = OnceLock::new();
    built(&MODULE, "uppercase-c-wasm", |out| {
        compile::c_module(&source(C_EXAMPLE), out)
    })
}

/// The example in C11.
const C_EXAMPLE: &str = "../../examples/c-plugin/uppercase.c";
/// The WASM target of the Rust plugins.
const WASM_TARGET: &str = "wasm32-unknown-unknown";
/// The example of the SDK, outside the workspace: its folder and its name.
const SDK_EXAMPLE: (&str, &str) = ("../../examples/rust-plugin", "uppercase");
/// Its test plugin, whose commands go wrong.
const SDK_FIXTURE: (&str, &str) = ("../pleat-plugin-sdk/tests/fixture", "fixture");

/// Builds a plugin crate in release mode, for `target` or as a native
/// library, and copies its file to `out`.
fn cargo_plugin(
    (folder, name): (&str, &str),
    target: Option<&str>,
    out: &Path,
) -> Result<(), String> {
    // One folder for each, so no two builds wait for each other.
    let target_folder = out.with_extension("build");
    let mut cargo = Process::new(env!("CARGO"));
    cargo
        .current_dir(source(folder))
        .args(["build", "--release", "--locked", "--offline", "--quiet"])
        .arg("--target-dir")
        .arg(&target_folder);
    if let Some(target) = target {
        cargo.args(["--target", target]);
    }
    let output = cargo.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let file = match target {
        Some(target) => target_folder
            .join(target)
            .join(format!("release/{name}.wasm")),
        None => target_folder.join("release").join(format!(
            "{}{name}{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        )),
    };
    std::fs::copy(&file, out)
        .map(drop)
        .map_err(|error| format!("{}: {error}", file.display()))
}

/// The example of the SDK as a native library.
fn rust_sample() -> Vec<u8> {
    static LIBRARY: OnceLock<Vec<u8>> = OnceLock::new();
    built(&LIBRARY, "uppercase-rust", |out| {
        cargo_plugin(SDK_EXAMPLE, None, out)
    })
}

/// The same plugin as a WASM module.
fn rust_wasm_sample() -> Vec<u8> {
    static MODULE: OnceLock<Vec<u8>> = OnceLock::new();
    built(&MODULE, "uppercase-rust-wasm", |out| {
        cargo_plugin(SDK_EXAMPLE, Some(WASM_TARGET), out)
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

/// What stands before the ABI version in a manifest.
const ABI: &str = r#""abi": "#;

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
    host_with(file, &sample_grants())
}

fn host_with(file: PluginFile, grants: &Grants) -> PluginHost {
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
            grants: grants.clone(),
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
    // The longest one of the fixture registers its command.
    assert_eq!(run(101), (Ok(()), "xbc".to_owned()));
    let limit = PluginError::Limit(Limit::Message(64));
    assert_eq!(run(64), (Err(limit), "abc".to_owned()));
}

/// What the command of the fixture in `mode` ends with, and the text of
/// "abc" after it.
pub(super) fn run_fixture(mode: u32) -> (Result<(), PluginError>, String) {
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
    let wasm = Manifest::from_file(&sample());
    assert_eq!(Manifest::from_file(&rust_wasm_sample()), wasm);
    assert_eq!(Manifest::from_file(&c_wasm_sample()), wasm);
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

/// AC-012: the same command, with identical observable results. The Rust
/// ones use the SDK.
#[test]
fn the_samples_in_wasm_c_and_rust_do_the_same() {
    let long = "añb".repeat(600_000);
    let end = long.len();
    // A plugin that may not edit fails with the host's own message.
    let denied = |mut file: Vec<u8>| {
        let (old, new) = (b"\"document.edit\", ", b"\"services.call\", ");
        // A WASM module of `rustc` also has the manifest in its data.
        let mut found = 0;
        for at in 0..file.len() - old.len() {
            if file[at..].starts_with(old) {
                file[at..at + new.len()].copy_from_slice(new);
                found += 1;
            }
        }
        assert_ne!(found, 0);
        file
    };
    let cases = [
        ("long", long.as_str(), Selection::new(0, end), false),
        ("backwards", "abc مرحبا def", Selection::new(18, 1), false),
        ("nothing", "abc", Selection::new(1, 1), false),
        ("denied", "abc", Selection::new(0, 3), true),
    ];
    let samples = [
        ("wasm", sample()),
        ("c", c_sample()),
        ("c-wasm", c_wasm_sample()),
        ("rust", rust_sample()),
        ("rust-wasm", rust_wasm_sample()),
    ];
    // At the same time: the long case takes seconds in an unoptimized Wasmi.
    let seen: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = samples
            .iter()
            .map(|(language, file)| {
                scope.spawn(move || {
                    cases.map(|(name, text, selection, deny)| {
                        let file = if deny {
                            denied(file.clone())
                        } else {
                            file.clone()
                        };
                        let file = written(&format!("same-{name}-{language}"), file);
                        see(file, text, selection)
                    })
                })
            })
            .collect();
        let seen = threads.into_iter().map(std::thread::ScopedJoinHandle::join);
        seen.map(|seen| seen.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    for (index, (name, text, _, deny)) in cases.into_iter().enumerate() {
        let wasm = &seen[0][index];
        assert_eq!(wasm[0].1.is_err(), deny, "{name}");
        if deny {
            let error = format!("{:?}", wasm[0].1);
            assert!(error.contains("document.edit"), "{error}");
        }
        assert_eq!(
            wasm[0].2 != text,
            matches!(name, "long" | "backwards"),
            "{name}"
        );
        for ((language, _), seen) in samples.iter().zip(&seen) {
            assert!(*wasm == seen[index], "{name}: {language} differs");
        }
    }
}

/// R-046: the bundled highlighter colors the longest part that it takes, with
/// all the text that it reads before it, within the fuel of a call. Three
/// failures would disable it.
#[test]
fn the_bundled_highlighter_has_enough_fuel() {
    let path = library_path("syntax-highlight");
    let plugin = ("../../plugins/syntax-highlight", "pleat_syntax_highlight");
    cargo_plugin(plugin, Some(WASM_TARGET), &path).unwrap_or_else(|error| panic!("{error}"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"));
    let mut host = host(written("syntax-highlight-run", bytes));
    // Some to spare: the next release of the compiler can need more.
    let most = Limits::default().fuel / 5 * 4;
    let fuel = |host: &PluginHost| {
        host.metrics()
            .filter_map(|(_, used)| used.fuel)
            .sum::<u64>()
    };
    let mut over = Vec::new();
    // Many short parts, and lines that never end.
    let backticks: String = (1..80).map(|count| "`".repeat(count) + " ").collect();
    for (extension, language, piece) in [
        ("rs", "rust", "a.b(1,'c',\"d\")/**/;\n"),
        ("rs", "rust", "1'"),
        ("rs", "rust", "+"),
        ("rs", "rust", "\"\""),
        ("rs", "rust", "/*"),
        ("rs", "rust", "br#\""),
        ("md", "markdown", "- `a` [b](c) <d>\n"),
        ("md", "markdown", "[a](b)<"),
        ("md", "markdown", "](b)"),
        ("md", "markdown", &backticks),
        ("md", "markdown", "`<!---->"),
        ("md", "markdown", "> > a\n"),
        ("toml", "toml", "a.b = [1.5, \"c\", 'd'] # e\n"),
        ("toml", "toml", "1.5, "),
        ("toml", "toml", "1.1=''"),
        ("toml", "toml", "a\""),
        ("json", "json", "{\"a\": [1, true, \"b\"]},\n"),
        ("json", "json", "[1,"),
        ("json", "json", "1,"),
    ] {
        let mut buffer = Buffer::from_text(&piece.repeat(500_000 / piece.len()));
        host.trigger(Trigger::Extension(extension), &mut buffer);
        // All that a call can have to color, and as much without colors.
        for (part, again) in [(8_192..24_576, false), (300_000..316_384, true)] {
            let id = "pleat.syntax-highlight.colors";
            let before = fuel(&host);
            let found = host.highlight(id, language, part, &mut buffer);
            let found = found.unwrap_or_else(|error| panic!("{language} {piece:?}: {error}"));
            let used = fuel(&host) - before;
            if used > most {
                over.push((language, piece, again, used));
            }
            assert_eq!(found.again, again, "{language} {piece:?}");
            assert!(found.spans.is_empty() || !again, "{language} {piece:?}");
            assert!(!found.marks.is_empty(), "{language} {piece:?}");
        }
    }
    assert!(over.is_empty(), "over {most}: {over:#?}");
}

/// R-033: the bundled renderer finds the parts of each text and draws them, each call
/// within the fuel of a background job.
#[test]
fn the_bundled_renderer_has_enough_fuel() {
    let path = library_path("markdown");
    let plugin = ("../../plugins/markdown", "pleat_markdown");
    cargo_plugin(plugin, Some(WASM_TARGET), &path).unwrap_or_else(|error| panic!("{error}"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"));
    let grants = Grants::new(["document.read", "ui.render"]);
    let grants = grants.unwrap_or_else(|error| panic!("{error}"));
    let mut host = host_with(written("markdown-run", bytes), &grants);
    // Some to spare: the next release of the compiler can need more.
    let most = Limits::default().background_fuel / 5 * 4;
    let fuel = |host: &PluginHost| {
        host.metrics()
            .filter_map(|(_, used)| used.fuel)
            .sum::<u64>()
    };
    let plan = include_str!("../../../../docs/plan.md").to_owned();
    let names: Vec<_> = (0..20_000).map(|n| format!("[a{n}]: b\n")).collect();
    let mut over = Vec::new();
    for (name, text) in [
        ("plan", plan.repeat(12)),
        ("words", "some words ".repeat(20_000)),
        ("paragraphs", "a\n\n".repeat(40_000)),
        ("lists", "- a\n  - b\n".repeat(20_000)),
        (
            "tables",
            "| a | b |\n| - | - |\n| c | d |\n\n".repeat(5_000),
        ),
        ("marks", "*a* **b** `c` [d](e) ".repeat(8_000)),
        ("open marks", "*a _b [c ".repeat(20_000)),
        ("addresses", "www.a.b c@d.e ".repeat(10_000)),
        ("quotes", "> ".repeat(100_000)),
        ("code", "    a\n".repeat(30_000)),
        ("names", "[a] [b][c]\n\n[d]: e\n\n".repeat(10_000)),
        ("many names", names.concat()),
    ] {
        let mut buffer = Buffer::from_text(&text);
        host.trigger(Trigger::Extension("md"), &mut buffer);
        let id = host.open_view("markdown", ViewMode::Preview, &mut buffer);
        let id = id.unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut ask = |start: &mut dyn FnMut(&mut PluginHost, &Buffer) -> JobCall| {
            let before = fuel(&host);
            start(&mut host, &buffer).run();
            host.finish_jobs(&mut buffer);
            let used = fuel(&host) - before;
            if used > most {
                over.push((name, used));
            }
            let answer = host.take_answered().pop().and_then(|end| end.result);
            let answer = answer.unwrap_or_else(|| panic!("{name}: no answer"));
            answer.unwrap_or_else(|error| panic!("{name}: {error}"))
        };
        let failed = |error: PluginError| -> JobCall { panic!("{name}: {error}") };
        let mut parts = Parts::new(text.len());
        while let Some(outline) = parts.question(1_024, 16) {
            let answer = ask(&mut |host, buffer| {
                host.start_outline(id, &outline, buffer)
                    .unwrap_or_else(failed)
            });
            let PartAnswer::Outline(answer) = answer else {
                panic!("{name}: a tree");
            };
            parts.answer(answer);
        }
        for place in [0, text.len() / 2, text.len()] {
            let part = parts.render(parts.at(place));
            let answer = ask(&mut |host, buffer| {
                let reason = RenderReason::Update;
                host.start_part(id, reason, (640, 800), &part, buffer)
                    .unwrap_or_else(failed)
            });
            assert!(matches!(answer, PartAnswer::Tree(_)), "{name}");
        }
        host.close_view(id);
    }
    assert!(over.is_empty(), "over {most}: {over:#?}");
}

/// A host with the bundled file explorer, written to the folder `name`.
fn host_with_explorer(name: &str) -> PluginHost {
    let path = library_path(name);
    let plugin = ("../../plugins/file-explorer", "pleat_file_explorer");
    cargo_plugin(plugin, Some(WASM_TARGET), &path).unwrap_or_else(|error| panic!("{error}"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"));
    let grants = Grants::new([
        "workspace.read",
        "ui.render",
        "jobs.spawn",
        "events.subscribe",
    ]);
    let grants = grants.unwrap_or_else(|error| panic!("{error}"));
    let mut host = host_with(written(&format!("{name}-run"), bytes), &grants);
    assert_eq!(host.start_where(|_| true).len(), 0);
    host
}

/// The folders can change while the job of the explorer runs, which does not know
/// the new ones: another job shows them.
#[test]
fn the_bundled_explorer_shows_a_folder_that_came_while_it_drew() {
    let mut host = host_with_explorer("explorer-late");
    let buffer = &mut Buffer::new();
    let (first, second) = (Place::new("explorer-first"), Place::new("explorer-second"));
    host.set_roots(vec![first.root()], buffer);
    let call = host.start_job(buffer);
    let call = call.unwrap_or_else(|| panic!("no job"));
    host.set_roots(vec![first.root(), second.root()], buffer);
    let run = |call: JobCall, host: &mut PluginHost, buffer: &mut Buffer| {
        assert!(std::thread::spawn(|| call.run()).join().is_ok());
        host.finish_jobs(buffer);
        assert_eq!(host.diagnostics(), []);
    };
    run(call, &mut host, buffer);
    let call = host.start_job(buffer);
    let call = call.unwrap_or_else(|| panic!("no job for the second folder"));
    run(call, &mut host, buffer);
    let surfaces = host.surfaces();
    let shown = surfaces
        .into_iter()
        .find_map(|surface| surface.tree.clone());
    let shown = format!("{shown:?}");
    assert!(shown.contains(&second.name()), "{shown}");
    // Nothing changed since.
    assert!(host.start_job(buffer).is_none());
    // One job draws all that changed before it began.
    host.set_roots(vec![first.root()], buffer);
    host.set_roots(vec![second.root()], buffer);
    let call = host.start_job(buffer);
    run(call.unwrap_or_else(|| panic!("no job")), &mut host, buffer);
    assert!(host.start_job(buffer).is_none());
}

/// The bundled file explorer reads and draws a large folder, and closes it, with
/// the fuel that it has.
#[test]
fn the_bundled_explorer_has_enough_fuel() {
    let mut host = host_with_explorer("file-explorer");
    let buffer = &mut Buffer::new();
    let place = Place::new("explorer");
    for index in 0..5_000 {
        place.add(&format!("A file with a longer name {index}.txt"), "");
    }
    host.set_roots(vec![place.root()], buffer);
    let fuel = |host: &PluginHost| {
        host.metrics()
            .filter_map(|(_, used)| used.fuel)
            .sum::<u64>()
    };
    let show = |host: &mut PluginHost, buffer: &mut Buffer| {
        let before = fuel(host);
        let call = host.start_job(buffer);
        let call = call.unwrap_or_else(|| panic!("no job"));
        let ended = std::thread::spawn(|| call.run()).join();
        assert!(ended.is_ok());
        host.finish_jobs(buffer);
        assert_eq!(host.diagnostics(), []);
        fuel(host) - before
    };
    let limits = Limits::default();
    // The event about the folders asked for the first one.
    let mut used = vec![(show(&mut host, buffer), limits.background_fuel)];
    let panel = "pleat.file-explorer.files";
    // Opens the folder, and closes it.
    for press in ["open", "close"] {
        let surfaces = host.surfaces();
        let shown = surfaces.into_iter().find(|surface| surface.id == panel);
        let tree = shown.and_then(|surface| surface.tree.clone());
        let tree = tree.unwrap_or_else(|| panic!("no tree"));
        let button = tree.nodes.iter().find_map(|node| match node.kind {
            NodeKind::Button(number) => Some(number),
            _ => None,
        });
        let button = button.unwrap_or_else(|| panic!("no button"));
        let before = fuel(&host);
        let pressed = host.act_in_panel(
            panel,
            &tree,
            (Did::Press(button), &BTreeMap::new()),
            false,
            buffer,
        );
        assert_eq!(pressed, Ok(()), "{press}");
        used.push((fuel(&host) - before, limits.fuel));
        used.push((show(&mut host, buffer), limits.background_fuel));
    }
    // Some to spare: the next release of the compiler can need more.
    let over = used.iter().filter(|(used, limit)| *used > limit / 5 * 4);
    assert_eq!(over.count(), 0, "{used:?}");
}

/// The template in Rust, in a folder of its own as its user has it, but with
/// the SDK of this checkout.
fn rust_template() -> PathBuf {
    let from = source("../../templates/rust-plugin");
    let to = folder().join("template");
    let read = |name: &str| {
        let path = from.join(name);
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    };
    std::fs::create_dir_all(to.join("src")).unwrap_or_else(|error| panic!("{error}"));
    for name in ["Cargo.toml", "src/lib.rs", "wasm.json", "native.json"] {
        let mut text = read(name);
        if name == "Cargo.toml" {
            let git = r#"git = "https://github.com/daniel-kindl/pleat""#;
            assert!(text.contains(git), "{text}");
            let sdk = source("../pleat-plugin-sdk");
            text = text.replace(git, &format!("path = '{}'", sdk.display()));
            // This folder is inside Pleat's workspace.
            text.push_str("\n[workspace]\n");
        }
        std::fs::write(to.join(name), text).unwrap_or_else(|error| panic!("{error}"));
    }
    let mut cargo = Process::new(env!("CARGO"));
    cargo
        .current_dir(&to)
        .args(["generate-lockfile", "--offline", "--quiet"]);
    let status = cargo.status().unwrap_or_else(|error| panic!("{error}"));
    assert!(status.success());
    to
}

/// R-023: each template builds as both kinds, and its command does something
/// that its user can see.
#[test]
fn the_templates_insert_a_text() {
    let rust = rust_template();
    let rust = rust.to_str().unwrap_or_else(|| panic!("{rust:?}"));
    let c = source("../../templates/c-plugin/plugin.c");
    let build = |name: &str, build: &dyn Fn(&Path) -> Result<(), String>| {
        let path = library_path(&format!("template-{name}"));
        build(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"))
    };
    let templates = [
        ("c", build("c", &|out| compile::c_library(&c, out))),
        ("c-wasm", build("c-wasm", &|out| compile::c_module(&c, out))),
        (
            "rust",
            build("rust", &|out| cargo_plugin((rust, "hello"), None, out)),
        ),
        (
            "rust-wasm",
            build("rust-wasm", &|out| {
                cargo_plugin((rust, "hello"), Some(WASM_TARGET), out)
            }),
        ),
    ];
    let manifest =
        |file: &[u8]| Manifest::from_file(file).unwrap_or_else(|error| panic!("{error}"));
    let first = manifest(&templates[0].1);
    for (name, file) in templates {
        let kind = if name.ends_with("wasm") {
            Kind::Wasm
        } else {
            Kind::Native
        };
        let expected = Manifest {
            kind,
            ..first.clone()
        };
        assert_eq!(manifest(&file), expected, "{name}");
        let mut host = host(written(&format!("template-{name}-run"), file));
        let mut buffer = abc();
        let result = host.run_command("example.hello.run", &mut buffer);
        assert_eq!(result, Ok(()), "{name}");
        assert_eq!(buffer.text(), "abcHello", "{name}");
    }
}

/// The SDK in both kinds: what a plugin keeps, its errors, those of the
/// host, and a panic, which must not end Pleat.
#[test]
fn a_plugin_of_the_sdk_keeps_state_and_reports_errors() {
    for (kind, target) in [("native", None), ("wasm", Some(WASM_TARGET))] {
        let name = format!("sdk-fixture-{kind}");
        let path = library_path(&name);
        cargo_plugin(SDK_FIXTURE, target, &path).unwrap_or_else(|error| panic!("{error}"));
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"));
        let mut host = host(written(&name, bytes));
        let mut buffer = abc();
        let mut run = |command: &str| {
            let result = host.run_command(&format!("example.upper.{command}"), &mut buffer);
            (result, buffer.text())
        };
        let failed = |status: Status, message: &str| {
            Err(PluginError::Failed {
                status: status.code(),
                message: message.to_owned(),
            })
        };
        // It counts its runs, and only the good ones have an effect.
        assert_eq!(run("run"), (Ok(()), "1abc".to_owned()), "{kind}");
        let error = failed(Status::NotFound, "no \u{e9} here");
        assert_eq!(run("fail"), (error, "1abc".to_owned()), "{kind}");
        let (error, text) = run("pass");
        assert_eq!(text, "1abc", "{kind}");
        let Err(PluginError::Failed { status, message }) = error else {
            panic!("{kind}: {error:?}");
        };
        assert_eq!(status, Status::StaleRevision.code(), "{kind}");
        assert!(message.contains("revision"), "{kind}: {message}");
        assert_eq!(run("run"), (Ok(()), "21abc".to_owned()), "{kind}");
        let (error, text) = run("panic");
        assert_eq!(text, "21abc", "{kind}");
        if target.is_none() {
            let message = "the plugin panicked: on purpose 2";
            assert_eq!(error, failed(Status::PluginFailed, message));
        } else {
            assert!(matches!(error, Err(PluginError::Trap(_))), "{error:?}");
            // A new instance took its place, which counts from the start.
            assert_eq!(run("run"), (Ok(()), "121abc".to_owned()));
            continue;
        }
        // It may be half changed, and Pleat cannot load a library anew (R-027),
        // so it does nothing more.
        let message =
            "the plugin stopped in the middle of an earlier call: restart Pleat to use it";
        let error = failed(Status::PluginFailed, message);
        assert_eq!(run("run"), (error, "21abc".to_owned()), "{kind}");
    }
}

/// Each window has a host of its own, and each host its own plugin: the
/// state of one, a panic in it and its end do not reach the others.
#[test]
fn the_windows_of_pleat_do_not_share_a_plugin_of_the_sdk() {
    let path = library_path("sdk-windows-build");
    cargo_plugin(SDK_FIXTURE, None, &path).unwrap_or_else(|error| panic!("{error}"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"));
    let file = written("sdk-windows", bytes);
    let (mut one, mut two) = (host(file.clone()), host(file));
    let run = |host: &mut PluginHost, command: &str| {
        let mut buffer = abc();
        let result = host.run_command(&format!("example.upper.{command}"), &mut buffer);
        result.map(|()| buffer.text())
    };
    let count = |runs: &str| Ok(format!("{runs}abc"));
    assert_eq!(run(&mut one, "run"), count("1"));
    assert_eq!(run(&mut one, "run"), count("2"));
    assert_eq!(run(&mut two, "run"), count("1"));
    assert_eq!(run(&mut one, "run"), count("3"));
    assert!(run(&mut one, "panic").is_err());
    assert_eq!(run(&mut two, "run"), count("2"));
    one.stop();
    assert_eq!(run(&mut two, "run"), count("3"));
}

/// R-013: a native plugin needs no WASM engine.
#[test]
fn a_native_plugin_creates_no_engine() {
    let mut host = host(written("no-engine", c_sample()));
    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "ABC");
    assert_eq!((host.engines_created(), host.stores_created()), (0, 0));
    // It has the memory of Pleat, so there is no number for its own.
    assert!(host.metrics().all(|(_, metrics)| metrics.memory.is_none()));
}

/// AC-012: the user sees which file is refused, and why.
#[test]
fn a_file_that_is_not_for_this_pleat_is_named_with_the_reason() {
    let library = c_sample();
    let (other_system, machine_at) = if cfg!(windows) {
        let header = [0x3c, 0x3d, 0x3e, 0x3f].map(|at| library[at]);
        let header = usize::try_from(u32::from_le_bytes(header)).unwrap_or(usize::MAX);
        ((b"\x7fELF".to_vec(), "Linux"), header + 4)
    } else {
        ((b"MZ".to_vec(), "Windows"), 18)
    };
    let mut other_processor = library.clone();
    // No processor has the number 0xffff.
    other_processor[machine_at..machine_at + 2].fill(0xff);
    let abi = "it needs plugin ABI 2, but this Pleat has 1".to_owned();
    let cases = [
        (
            "text",
            b"no plugin".to_vec(),
            "the file is neither a WASM core module nor a native library".to_owned(),
        ),
        (
            "wasm-component",
            b"\0asm\x0d\0\x01\0".to_vec(),
            "the file is not a WASM core module".to_owned(),
        ),
        (
            "other-system",
            other_system.0,
            format!(
                "the file is a program or library for {}, which is not this system",
                other_system.1
            ),
        ),
        (
            "other-processor",
            other_processor,
            format!(
                "the library is not for a 64-bit {} processor",
                if cfg!(target_arch = "aarch64") {
                    "ARM64"
                } else {
                    "x86-64"
                }
            ),
        ),
        ("native-abi-2", marked(library, ABI, b"2"), abi.clone()),
        ("wasm-abi-2", marked(sample(), ABI, b"2"), abi),
    ];
    for (name, bytes, reason) in cases {
        let host = host(written(name, bytes));
        match host.diagnostics() {
            [diagnostic] => {
                assert_eq!(diagnostic.plugin, name);
                match &diagnostic.problem {
                    Problem::Refused(refusal) => {
                        assert_eq!(refusal.status(), Status::Incompatible, "{name}");
                        assert_eq!(refusal.to_string(), reason, "{name}");
                    }
                    other => panic!("{name}: {other:?}"),
                }
                let shown = diagnostic.to_string();
                assert!(shown.contains(name) && shown.contains(&reason), "{shown}");
            }
            other => panic!("{name}: {other:?}"),
        }
    }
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

/// A library cannot load anew (R-027), so its instance answers the next call.
#[test]
fn a_native_plugin_that_exhausts_a_limit_keeps_its_instance() {
    let mut host = host(written("keeps", fixture(33)));
    // What a new instance would not have: one starts without it.
    let document = |host: &PluginHost| {
        let active = host.plugins[0].active();
        active.and_then(|active| active.document)
    };
    let limit = Err(PluginError::Limit(Limit::Message(1_000_000)));
    for _ in 0..2 {
        assert_eq!(host.run_command(RUN, &mut abc()), limit);
        assert!(document(&host).is_some());
        assert_eq!(host.diagnostics(), []);
    }
    // The third one counts all the same.
    assert_eq!(host.run_command(RUN, &mut abc()), limit);
    let quarantined = host.diagnostics().iter().map(|d| &d.problem);
    assert_eq!(quarantined.collect::<Vec<_>>(), [&Problem::Quarantined]);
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

/// The file changes after the check and before the plugin starts: the checked
/// bytes load.
#[test]
fn a_library_that_changes_after_the_check_does_not_load() {
    let sentinel = folder().join(format!("changed-{}", std::process::id()));
    let mut host = host(written("changed", c_sample()));
    written("changed", with_sentinel(fixture(41), &sentinel));
    let mut buffer = abc();
    let result = host.run_command(RUN, &mut buffer);
    assert!(!take(&sentinel));
    assert_eq!(result, Ok(()));
    assert_eq!(buffer.text(), "ABC");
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
    // The preprocessor of C joins the lines of the manifest, so whitespace
    // between the parts of the JSON does not count. Inside a string it does.
    let compact = |json: &str| -> String {
        let (mut in_string, mut escaped) = (false, false);
        let kept = json.chars().filter(|&char| {
            let keep = in_string || !char.is_ascii_whitespace();
            if char == '"' && !escaped {
                in_string = !in_string;
            }
            escaped = in_string && char == '\\' && !escaped;
            keep
        });
        kept.collect()
    };
    assert_eq!(compact(r#"{ "a b": "\" c" }"#), r#"{"a b":"\" c"}"#);
    let library = c_sample();
    let (kind, json) =
        manifest_json(&library, &Target::HOST).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(kind, Kind::Native);
    let golden = MANIFEST.replace("\"wasm\"", "\"native\"");
    assert_eq!(compact(json), compact(&golden));
}
