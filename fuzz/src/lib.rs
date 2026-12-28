//! What the fuzz targets `host_wasm` and `host_native` share: a plugin that
//! calls the host as the input says (`plugin.c`), and a host that runs it.

use std::alloc::{Layout, alloc, dealloc};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};

use pleat_files::folder::Folder;
use pleat_kernel::Buffer;
use pleat_plugins::{
    Digest, Grants, Limits, Mode, PluginError, PluginFile, PluginHost, Policy, Quarantine, Root,
    Settings, Storages, Values,
};

const TEXT: &str = "a line\nand \u{e9} \u{1f600}\r\nthe end";
const ID: &str = "own.fuzz";
const RUN: &str = "own.fuzz.run";
/// The status of a command that could not read its steps
/// (`PLEAT_ERR_UNSUPPORTED`).
const NO_STEPS: i32 = -16;
/// The most jobs that run for one input.
const JOBS: usize = 4;
/// The most bytes that the plugin takes.
const MOST: usize = 8_192;

/// How much memory the plugin has that it took and did not give back.
static TAKEN: AtomicIsize = AtomicIsize::new(0);

/// Not empty, so that each one is a place that `AddressSanitizer` knows. One
/// byte more than none is no fault that a host could make.
fn layout(size: u32) -> Layout {
    Layout::from_size_align(size.max(1) as usize, 1).unwrap_or(Layout::new::<u8>())
}

extern "C" fn take(size: u32) -> *mut u8 {
    TAKEN.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the layout is not empty.
    unsafe { alloc(layout(size)) }
}

extern "C" fn give(place: *mut u8, size: u32) {
    TAKEN.fetch_sub(1, Ordering::Relaxed);
    // SAFETY: the plugin gives back what it took, with the same size.
    unsafe { dealloc(place, layout(size)) };
}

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
        Self {
            digest: Digest::of(&file),
            file,
            is_native,
            function: u8::try_from(function).unwrap_or(0),
            root: root(),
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
            mode: Mode::Lazy,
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
    /// The host changed the document in a call that failed, or the plugin did
    /// not get to its steps.
    pub fn run(&self, host: &mut PluginHost, input: &[u8]) {
        let input = &input[..input.len().min(MOST - 1)];
        let mut steps = format!("{:02x}", self.function);
        for byte in input {
            write!(steps, "{byte:02x}").unwrap_or_default();
        }
        let memory = format!(
            "{:016x}{:016x}",
            take as *const () as usize, give as *const () as usize
        );
        let values = Values::from([
            ("memory".to_owned(), format!("\"{memory}\"")),
            ("steps".to_owned(), format!("\"{steps}\"")),
        ]);
        let values = Arc::new(values);
        host.set_values(|id| {
            assert_eq!(id, ID);
            Arc::clone(&values)
        });
        host.set_storages(Storages::default());
        let mut buffer = Buffer::from_text(TEXT);
        let result = host.run_command(RUN, &mut buffer);
        let mode = input.first().copied().unwrap_or(0);
        assert!(result.is_err() || !self.is_native || mode & 2 == 0);
        // The plugin says so if it could not read its steps. In `activate`, a
        // module can let the host write over its own memory.
        if self.is_native || mode & 1 == 0 {
            let status = result.as_ref().err().and_then(PluginError::status);
            assert_ne!(status, Some(NO_STEPS), "{result:?}");
        }
        if result.is_err() {
            assert_eq!(buffer.text(), TEXT);
            assert_eq!(buffer.revision(), 0);
        }
        // The jobs can spawn others.
        for _ in 0..JOBS {
            let Some(job) = host.start_job(&buffer) else {
                break;
            };
            job.run();
            host.finish_jobs(&mut buffer);
        }
        host.stop_jobs(ID, &mut buffer);
        drop(host.take_showing());
        assert_eq!(TAKEN.load(Ordering::Relaxed), 0);
    }
}
