//! What the fuzz targets `host_wasm` and `host_native` share: a plugin that
//! calls the host as the input says (`plugin.c`), and a host that runs it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use pleat_files::folder::Folder;
use pleat_kernel::{Buffer, Selection};
use pleat_plugins::{
    Did, Digest, Grants, Limits, Mode, NodeKind, Outline, PartAnswer, PartPlace, PartRender,
    PluginError, PluginFile, PluginHost, Policy, Quarantine, RenderReason, Root, Settings, Status,
    Storages, Values, ViewMode,
};

const TEXT: &str = "a line\nand \u{e9} \u{1f600}\r\nthe end";
const ID: &str = "own.fuzz";
const PANEL: &str = "own.fuzz.panel";
const WORKSPACES: &str = "own.fuzz.workspaces";
/// The most jobs that run for one input.
const JOBS: usize = 4;
/// The most bytes that the plugin takes.
const MOST: usize = 8_192;
/// The bits of the first byte of an input, as in `plugin.c`.
const IN_ACTIVATE: u8 = 1;
const FAILS: u8 = 2;
const IN_DEACTIVATE: u8 = 8;
const IN_EVENTS: u8 = 128;
/// How many calls of the host the bits between those choose from.
const CALLS: u8 = 8;

/// Compiles the plugin, with what `docs/plugin-guide.md` says.
fn compile(is_native: bool) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = format!("pleat-fuzz-{}-{is_native}", std::process::id());
    let out = std::env::temp_dir().join(out);
    let mut clang = Command::new("clang");
    clang.args(["-std=c11", "-Wall", "-Wextra", "-Wshadow", "-Werror"]);
    clang.args(["-pedantic", "-O1", "-I"]);
    clang.arg(folder.join("../include"));
    if is_native {
        clang.args(["-shared", "-fPIC", "-fvisibility=hidden"]);
    } else {
        clang.args(["--target=wasm32", "-mcpu=mvp", "-mbulk-memory"]);
        clang.args(["-ffreestanding", "-nostdlib", "-Wl,--no-entry"]);
        let rustc = Command::new("rustc")
            .args(["--print", "target-libdir"])
            .output();
        let rustc = rustc.unwrap_or_else(|error| panic!("rustc: {error}"));
        let libraries = String::from_utf8_lossy(&rustc.stdout).trim().to_owned();
        let linker = Path::new(&libraries).with_file_name("bin/gcc-ld/wasm-ld");
        clang.arg(format!("-fuse-ld={}", linker.display()));
    }
    let status = clang
        .arg(folder.join("plugin.c"))
        .arg("-o")
        .arg(&out)
        .status();
    assert!(status.is_ok_and(|status| status.success()), "{clang:?}");
    let file = std::fs::read(&out).unwrap_or_else(|error| panic!("{error}"));
    drop(std::fs::remove_file(&out));
    file
}

/// The plugin, and which function of the host the run is about.
pub struct Fuzzed {
    file: Vec<u8>,
    digest: Digest,
    is_native: bool,
    function: u8,
    root: Root,
}

/// A folder of the window, with a file and another folder in it.
fn root() -> Root {
    let path = std::env::temp_dir().join(format!("pleat-fuzz-root-{}", std::process::id()));
    let made = std::fs::create_dir_all(path.join("folder"));
    let made = made.and_then(|()| std::fs::write(path.join("a.txt"), TEXT));
    let folder = made.and_then(|()| Folder::open(&path));
    let folder = folder.unwrap_or_else(|error| panic!("{error}"));
    let folder = Some(Arc::new(folder));
    Root { path, folder }
}

impl Fuzzed {
    /// # Panics
    ///
    /// The plugin does not compile, or `PLEAT_FUZZ_FUNCTION` is no function.
    #[must_use]
    pub fn new(is_native: bool) -> Self {
        let function = std::env::var("PLEAT_FUZZ_FUNCTION").unwrap_or("request".to_owned());
        let functions = [
            "input_read",
            "output_write",
            "error_set",
            "error_get",
            "is_cancelled",
            "log",
            "request",
            "result_read",
        ];
        let function = functions.iter().position(|name| *name == function);
        let function = function.unwrap_or_else(|| panic!("one of {functions:?}"));
        let file = compile(is_native);
        let fuzzed = Self {
            digest: Digest::of(&file),
            file,
            is_native,
            function: u8::try_from(function).unwrap_or(0),
            root: root(),
        };
        fuzzed.check();
        fuzzed
    }

    /// Checks that the plugin gets each call and that an edit of it holds, so
    /// no run passes because nothing happens.
    fn check(&self) {
        let mut host = self.host();
        for call in 0..CALLS {
            let (result, _) = self.call(&mut host, &[call << 4 | FAILS]);
            let status = result.as_ref().err().and_then(PluginError::status);
            assert_eq!(status, Some(Status::Internal.code()), "{call}: {result:?}");
        }
        // A request to edit, with the document and a header that fits.
        let mut edit = vec![0, 6, 3, 1, 0, 0, 0, 0, 0, 65, 0, 0, 0];
        edit.extend(b"PEDT");
        edit.resize(edit.len() + 28, 0);
        for number in [1_u64, 0, 1, 1 << 32 | 64] {
            edit.extend(number.to_le_bytes());
        }
        edit.push(b'x');
        let (result, buffer) = self.call(&mut host, &edit);
        assert_eq!(result, Ok(()));
        assert_eq!(buffer.text(), TEXT.replacen('a', "x", 1));
        // The host refuses it in a view and a panel, which is no fault. After
        // it comes the tree that they answer with.
        let tree = include_str!("../../docs/abi/golden/render-text.hex").lines();
        let tree = tree.filter_map(|line| line.split('#').next());
        let tree = tree.flat_map(str::split_whitespace);
        let tree: Vec<_> = tree.flat_map(|byte| u8::from_str_radix(byte, 16)).collect();
        let size = u8::try_from(tree.len()).unwrap_or(0);
        let answer = [&[1, 0x12, 0, 0, 0, 0, 0, 0, size, 0, 0, 0], &*tree].concat();
        edit.extend(&answer);
        for call in [3, 4] {
            edit[0] = call << 4;
            let (result, _) = self.call(&mut host, &edit);
            assert!(matches!(result, Err(PluginError::Commit(_))), "{result:?}");
            self.run(&mut host, &edit);
        }
        // The answers for a view in parts: where they are, and the tree of one.
        let parts = br#"{"parts":[{"length":3,"seen":4,"state":"s","defines":{},"uses":["a"]}]}"#;
        let size = u8::try_from(parts.len()).unwrap_or(0);
        let parts = [&[0x30, 1, 0, 0, 0, 0, 0, 0, 0, size, 0, 0, 0], &parts[..]].concat();
        let tree = [&[0x30], &answer[..]].concat();
        for (steps, is_outline) in [(parts, true), (tree, false)] {
            let (_, mut buffer) = self.call(&mut host, &steps);
            let answers = ask_in_parts(&mut host, &mut buffer);
            let [outline, part] = &answers[..] else {
                panic!("{answers:?}");
            };
            let has_parts = matches!(outline, Some(Ok(PartAnswer::Outline(_))));
            let has_tree = matches!(part, Some(Ok(PartAnswer::Tree(_))));
            assert_eq!(
                (has_parts, has_tree),
                (is_outline, !is_outline),
                "{answers:?}"
            );
        }
    }

    /// A host with the plugin, which has not started.
    ///
    /// # Panics
    ///
    /// The host refuses the plugin.
    #[must_use]
    pub fn host(&self) -> PluginHost {
        let grants = [
            "document.read",
            "document.edit",
            "workspace.read",
            "workspace.write",
            "ui.render",
            "commands.register",
            "events.subscribe",
            "events.publish",
            "services.provide",
            "services.call",
            "jobs.spawn",
            "storage.private",
        ];
        let grants = Grants::new(grants).unwrap_or_else(|error| panic!("{error}"));
        let file = PluginFile {
            name: "plugin".to_owned(),
            path: PathBuf::new(),
            bytes: self.file.clone(),
            signature: None,
        };
        let settings = |_: &str| Settings {
            mode: Mode::Eager,
            digest: Some(self.digest),
            native_trusted: self.is_native,
            limits: Limits::default(),
            grants: grants.clone(),
        };
        let quarantine = Quarantine::default();
        let mut host = PluginHost::new(vec![file], &Policy::Digest, &quarantine, settings);
        assert!(host.diagnostics().is_empty(), "{:?}", host.diagnostics());
        host.set_roots(vec![self.root.clone()], &mut Buffer::from_text(""));
        host
    }

    /// Runs the steps of `input`.
    ///
    /// # Panics
    ///
    /// The host changed the document in a call that failed, or the plugin could
    /// not read its steps.
    pub fn run(&self, host: &mut PluginHost, input: &[u8]) {
        let (result, mut buffer) = self.call(host, input);
        let mode = input.first().copied().unwrap_or(0);
        // An event of a call that failed is not delivered, but one of the start is.
        if result.is_err() && mode & IN_EVENTS == 0 {
            assert_eq!(buffer.text(), TEXT);
            assert_eq!(buffer.revision(), 0);
        }
        // A module can let the host write over its own memory, which holds the
        // bit and, after other steps before these, what it reads.
        if self.is_native {
            assert!(result.is_err() || mode & FAILS == 0);
        }
        let is_first = mode & (IN_ACTIVATE | IN_EVENTS) == 0 && mode >> 4 != 4;
        if self.is_native || is_first {
            let is_unread = matches!(
                &result,
                Err(PluginError::Failed { status, .. }) if *status == Status::Unsupported.code()
            );
            assert!(!is_unread, "{result:?}");
        }
        if mode >> 4 & 7 == 3 {
            drop(ask_in_parts(host, &mut buffer));
        }
        // The jobs can spawn others.
        for _ in 0..JOBS {
            let Some(job) = host.start_job(&buffer) else {
                break;
            };
            job.run();
            host.finish_jobs(&mut buffer);
        }
        host.stop_jobs(PANEL, &mut buffer);
        drop(host.take_showing());
        if !self.is_native && mode & IN_DEACTIVATE != 0 {
            host.disable(ID, &mut buffer);
        }
    }

    /// Makes the call that `input` chooses, for a new document.
    fn call(&self, host: &mut PluginHost, input: &[u8]) -> (Result<(), PluginError>, Buffer) {
        let input = &input[..input.len().min(MOST - 1)];
        let mut steps = format!("{:02x}", self.function);
        for byte in input {
            write!(steps, "{byte:02x}").unwrap_or_default();
        }
        let values = Values::from([("steps".to_owned(), format!("\"{steps}\""))]);
        let values = Arc::new(values);
        host.set_values(|_| Arc::clone(&values));
        host.set_storages(Storages::default());
        let mut buffer = Buffer::from_text(TEXT);
        // For the transform.
        let selected = buffer.set_selection(Selection::new(0, 6));
        assert!(selected.is_ok());
        host.start(&mut buffer);
        let result = ask(host, input.first().unwrap_or(&0) >> 4, &mut buffer);
        (result, buffer)
    }
}

/// Asks the plugin for one of the things that it registers.
fn ask(host: &mut PluginHost, call: u8, buffer: &mut Buffer) -> Result<(), PluginError> {
    let (open, size) = (RenderReason::Open, (400, 300));
    match call % CALLS {
        1 => host.run_transform("own.fuzz.transform", buffer),
        2 => {
            let range = 0..buffer.len();
            let highlights = host.highlight("own.fuzz.highlighter", "fuzz", range, buffer);
            highlights.map(drop)
        }
        3 => {
            let view = host.open_view("fuzz", ViewMode::Preview, buffer)?;
            let result = host.render_view(view, open, size, buffer);
            host.close_view(view);
            result
        }
        4 => {
            host.render_surface(PANEL, open, size, buffer)?;
            act(host, buffer)
        }
        5 => host.list_workspaces(WORKSPACES, buffer).map(drop),
        6 => host.open_workspace(WORKSPACES, "home", buffer).map(drop),
        7 => {
            let roots = [std::env::temp_dir()];
            let saved = host.save_workspace(WORKSPACES, Some("home"), "Home", &roots, buffer);
            saved.map(drop)
        }
        _ => host.run_command("own.fuzz.run", buffer),
    }
}

/// Asks for the parts of a view that is drawn in parts, and then for the tree of
/// one, and gives both answers.
fn ask_in_parts(
    host: &mut PluginHost,
    buffer: &mut Buffer,
) -> Vec<Option<Result<PartAnswer, PluginError>>> {
    let Ok(view) = host.open_view("parts", ViewMode::Preview, buffer) else {
        return Vec::new();
    };
    let place = |offset, state: Option<&str>| PartPlace {
        offset,
        state: state.map(str::to_owned),
    };
    let outline = Outline {
        start: place(0, None),
        bytes: 1_024,
        lines: 16,
        ends: vec![place(3, Some("s")), place(7, None)],
    };
    if let Ok(call) = host.start_outline(view, &outline, buffer) {
        call.run();
        host.finish_jobs(buffer);
    }
    let part = PartRender {
        start: place(3, Some("s")),
        length: 4,
        names: vec![("a".to_owned(), "\u{e9}\"".to_owned())],
    };
    let reason = RenderReason::Update;
    if let Ok(call) = host.start_part(view, reason, (400, 300), &part, buffer) {
        call.run();
        host.finish_jobs(buffer);
    }
    host.close_view(view);
    let answers = host.take_answered().into_iter();
    answers.map(|answer| answer.result).collect()
}

/// Presses the first button of the panel, or enters a text in its first line.
fn act(host: &mut PluginHost, buffer: &mut Buffer) -> Result<(), PluginError> {
    let surfaces = host.surfaces();
    let panel = surfaces.iter().find(|surface| surface.id == PANEL);
    let Some(tree) = panel.and_then(|panel| panel.tree.clone()) else {
        return Ok(());
    };
    let did = tree.nodes.iter().find_map(|node| match node.kind {
        NodeKind::Button(action) => Some((action, Did::Press(action))),
        NodeKind::Input(action) => Some((action, Did::Submit(action))),
        _ => None,
    });
    let Some((action, did)) = did else {
        return Ok(());
    };
    let texts = BTreeMap::from([(action, "a \u{e9}".to_owned())]);
    host.act_in_panel(PANEL, &tree, (did, &texts), true, buffer)
}
