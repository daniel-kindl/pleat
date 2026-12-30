//! The unsafe half of the native plugin adapter (`docs/abi/v1.md`, section
//! 9; plan increment 9d; spec R-012, R-021): it loads a library, reads its
//! function table and turns the C calls in both directions into calls with
//! byte slices. The rules of the calls are the host's, behind [`Host`].
//!
//! This crate may use `unsafe` (project exception in `AGENTS.md`). A native
//! plugin is not sandboxed: it can break any promise that Rust makes. So the
//! caller loads only a file that the user trusts to run as part of Pleat
//! (R-025), and every `SAFETY` comment here that names the plugin rests on
//! that trust and on the ABI document.

#[cfg(any(windows, test))]
mod image;
mod library;
mod table;

use std::cell::RefCell;
use std::fmt;
use std::path::Path;
use std::rc::Rc;

use pleat_plugin_api::{Refusal, Status};

use pleat_strings::native as strings;
pub use table::Output;
use table::{Entry, HOST_TABLE, PluginTable, read_table};

/// The one symbol that a native plugin exports.
pub const ENTRY_SYMBOL: &str = "pleat_plugin_v1_entry";

/// The host functions of the ABI (section 8.4), on checked arguments. Each
/// returns the status that the plugin gets, 0 for success.
pub trait Host {
    /// Copies input bytes from `offset` on.
    fn input_read(&self, call: u64, offset: u32, output: &mut Output<'_>) -> i32;
    /// Appends to the output of the invocation.
    fn output_write(&self, call: u64, data: &[u8]) -> i32;
    /// Sets the error message of the call.
    fn error_set(&self, call: u64, message: &[u8]) -> i32;
    /// Copies the message of the last failed request.
    fn error_get(&self, call: u64, output: &mut Output<'_>) -> i32;
    /// 1 if the call was cancelled, 0 if not, or a negative status.
    fn is_cancelled(&self, call: u64) -> i32;
    /// Writes to the local log.
    fn log(&self, call: u64, level: u32, message: &[u8]) -> i32;
    /// Runs a request and returns the length of its result, or a negative
    /// status. `input` is `None` if the plugin gave a null pointer where the
    /// ABI allows none: that is a failed request too.
    ///
    /// # Errors
    ///
    /// The status for the plugin.
    fn request(&self, call: u64, kind: u32, input: Option<&[u8]>) -> Result<u32, i32>;
    /// Copies bytes of the last result from `offset` on.
    fn result_read(&self, call: u64, offset: u32, output: &mut Output<'_>) -> i32;
}

/// Why a library is not a running plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The file or the system does not let it load. None of its code ran,
    /// unless its own load-time code failed.
    Load(String),
    /// It does not export [`ENTRY_SYMBOL`].
    NoEntry,
    /// Its entry function returned this error.
    Entry(i32),
    /// Its function table breaks the ABI.
    Table(Refusal),
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(reason) => formatter.write_str(reason),
            Self::NoEntry => formatter.write_str(&strings::no_entry(&ENTRY_SYMBOL)),
            Self::Entry(status) => {
                formatter.write_str(&strings::entry_failed(&ENTRY_SYMBOL, status))
            }
            Self::Table(refusal) => refusal.fmt(formatter),
        }
    }
}

impl std::error::Error for LoadError {}

thread_local! {
    /// The host of the plugin call that runs on this thread. The host
    /// functions get no other argument that leads to it; on a thread of the
    /// plugin's own there is none, so a call from there is refused.
    static RUNNING: RefCell<Option<Rc<dyn Host>>> = const { RefCell::new(None) };
}

/// The host of the running call. `None` also while the thread ends.
fn running() -> Option<Rc<dyn Host>> {
    RUNNING
        .try_with(|running| running.try_borrow().ok()?.clone())
        .ok()?
}

/// Runs `call` while `host` answers the host functions on this thread, and
/// puts the host that did so before back.
fn with_host<T>(host: Option<Rc<dyn Host>>, call: impl FnOnce() -> T) -> T {
    let before = RUNNING.replace(host);
    let result = call();
    RUNNING.set(before);
    result
}

/// A native plugin whose library is loaded. The library stays loaded until
/// the process ends, also when this is dropped (R-027): a thread of the
/// plugin or a handler that it installed can outlive its last call.
#[derive(Debug)]
pub struct Plugin {
    table: PluginTable,
}

impl Plugin {
    /// Loads the library `file` and calls its entry function once.
    ///
    /// This runs the library's code in this process. `checked` is what the
    /// caller read from the file and found trusted: exactly these bytes are
    /// loaded, or none.
    ///
    /// # Errors
    ///
    /// A [`LoadError`], also if the file no longer holds `checked`.
    pub fn load(file: &Path, checked: &[u8]) -> Result<Self, LoadError> {
        let library = library::load(file, checked)?;
        let entry: Entry = library.entry()?;
        // Before any of its code runs but that of its loading.
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        pleat_os::fault::add_module(&name, entry as usize);
        // No call exists yet, so the plugin must not use the host functions.
        let mut plugin = std::ptr::null();
        #[allow(unsafe_code)]
        // SAFETY: `entry` is the plugin's entry function, whose type the ABI
        // names. The host table is a constant that is never freed, `plugin`
        // is writable during the call, and the library is never unloaded.
        let status = with_host(None, || unsafe {
            entry(&raw const HOST_TABLE, &raw mut plugin)
        });
        if status != 0 {
            return Err(LoadError::Entry(status));
        }
        let table = read_table(plugin).map_err(LoadError::Table)?;
        Ok(Self { table })
    }

    /// Calls `activate` while `host` answers the host functions.
    pub fn activate(&mut self, host: Rc<dyn Host>, call: u64) -> i32 {
        let activate = self.table.activate;
        #[allow(unsafe_code)]
        // SAFETY: the function comes from the plugin's checked table and has
        // the type that the ABI names; the library is still loaded, and
        // `&mut self` keeps the calls into the plugin apart.
        with_host(Some(host), || unsafe { activate(call) })
    }

    /// Calls `deactivate` while `host` answers the host functions.
    pub fn deactivate(&mut self, host: Rc<dyn Host>, call: u64) -> i32 {
        let deactivate = self.table.deactivate;
        #[allow(unsafe_code)]
        // SAFETY: as in `activate`.
        with_host(Some(host), || unsafe { deactivate(call) })
    }

    /// Calls `invoke` while `host` answers the host functions.
    pub fn invoke(&mut self, host: Rc<dyn Host>, call: u64, kind: u32, length: u32) -> i32 {
        let invoke = self.table.invoke;
        #[allow(unsafe_code)]
        // SAFETY: as in `activate`.
        with_host(Some(host), || unsafe { invoke(call, kind, length) })
    }
}

/// The status of a host function that no running call may use.
const fn no_call() -> i32 {
    Status::StaleHandle.code()
}
